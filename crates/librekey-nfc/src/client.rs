//! Host-side CTAP2-over-NFC client state machine.
//!
//! Used by the host tests and available for host tooling / HIL harnesses. The
//! client drives one APDU exchange step at a time: every call returns either
//! [`ClientStep::Send`] (transmit the APDU written to `out`) or
//! [`ClientStep::Done`] (final CTAP response available from [`NfcClient::response`]).

use crate::NfcError;
use crate::apdu::*;
use crate::server::MAX_MSG;

/// Default deadline for a complete request/response exchange (including
/// `9100` polling and `61XX` GET RESPONSE loops), in milliseconds.
pub const RESPONSE_TIMEOUT_MS: u64 = 30_000;

const STATUS_MAX: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Selecting,
    AwaitCmdAck,
    AwaitIsoGet,
    AwaitNfcGet,
    Done,
    Failed,
}

/// Next action for the caller after feeding a response APDU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientStep {
    /// Transmit the APDU that was written to the caller's `out` buffer.
    Send(usize),
    /// The exchange is complete; read [`NfcClient::response`].
    Done,
}

/// Host-side CTAP2-over-NFC state machine.
pub struct NfcClient {
    selected: bool,
    req_buf: [u8; MAX_MSG],
    req_len: usize,
    req_off: usize,
    extended: bool,
    getresp: bool,
    resp_buf: [u8; MAX_MSG],
    resp_len: usize,
    version_buf: [u8; 8],
    version_len: usize,
    status_buf: [u8; STATUS_MAX],
    status_len: usize,
    phase: Phase,
    deadline_ms: u64,
}

impl Default for NfcClient {
    fn default() -> Self {
        Self::new()
    }
}

impl NfcClient {
    pub const fn new() -> Self {
        Self {
            selected: false,
            req_buf: [0; MAX_MSG],
            req_len: 0,
            req_off: 0,
            extended: false,
            getresp: false,
            resp_buf: [0; MAX_MSG],
            resp_len: 0,
            version_buf: [0; 8],
            version_len: 0,
            status_buf: [0; STATUS_MAX],
            status_len: 0,
            phase: Phase::Idle,
            deadline_ms: 0,
        }
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// True while an exchange is waiting for a response APDU.
    pub fn in_flight(&self) -> bool {
        matches!(
            self.phase,
            Phase::Selecting | Phase::AwaitCmdAck | Phase::AwaitIsoGet | Phase::AwaitNfcGet
        )
    }

    /// Version string returned by the last successful `SELECT`.
    pub fn selected_version(&self) -> &[u8] {
        &self.version_buf[..self.version_len]
    }

    /// Final CTAP response (`CTAP status || response data`) of the last
    /// completed message.
    pub fn response(&self) -> &[u8] {
        &self.resp_buf[..self.resp_len]
    }

    /// First byte of the final CTAP response (the CTAP status code).
    pub fn ctap_status(&self) -> Option<u8> {
        self.response().first().copied()
    }

    /// Most recent `9100` status data payload.
    pub fn last_status(&self) -> &[u8] {
        &self.status_buf[..self.status_len]
    }

    /// Deadline of the in-flight exchange, in milliseconds on the caller's
    /// clock.
    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }

    /// Begin applet selection: writes `SELECT <AID>` into `out` and returns
    /// the number of bytes to transmit.
    pub fn select(&mut self, now_ms: u64, out: &mut [u8]) -> Result<usize, NfcError> {
        self.selected = false;
        self.req_len = 0;
        self.req_off = 0;
        self.resp_len = 0;
        self.version_len = 0;
        self.status_len = 0;
        let n = encode_select(out)?;
        self.phase = Phase::Selecting;
        self.deadline_ms = now_ms.saturating_add(RESPONSE_TIMEOUT_MS);
        Ok(n)
    }

    /// Begin a CTAP message. Picks a single short APDU, an extended APDU, or
    /// short-APDU command chaining depending on `extended` and payload size.
    /// Writes the first APDU into `out` and returns its length.
    pub fn begin_message(
        &mut self,
        payload: &[u8],
        extended: bool,
        getresponse: bool,
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<usize, NfcError> {
        if !self.selected {
            return Err(NfcError::NotSelected);
        }
        if !matches!(self.phase, Phase::Idle | Phase::Done | Phase::Failed) {
            return Err(NfcError::InvalidState);
        }
        if payload.is_empty() || payload.len() > MAX_MSG {
            return Err(NfcError::TooLong);
        }
        let p1 = if getresponse {
            P1_GETRESPONSE_SUPPORTED
        } else {
            0
        };
        // Encode before mutating the phase so a too-small output buffer leaves
        // the client ready to retry.
        let n = if extended {
            encode_msg_extended(payload, p1, out)?
        } else if payload.len() <= SHORT_MAX_DATA {
            encode_msg_short(payload, p1, out)?
        } else {
            let chunk = CHAIN_CHUNK.min(payload.len());
            encode_chain_chunk(&payload[..chunk], out)?
        };
        self.req_buf[..payload.len()].copy_from_slice(payload);
        self.req_len = payload.len();
        self.req_off = if extended || payload.len() <= SHORT_MAX_DATA {
            payload.len()
        } else {
            CHAIN_CHUNK.min(payload.len())
        };
        self.extended = extended;
        self.getresp = getresponse;
        self.resp_len = 0;
        self.status_len = 0;
        self.phase = Phase::AwaitCmdAck;
        self.deadline_ms = now_ms.saturating_add(RESPONSE_TIMEOUT_MS);
        Ok(n)
    }

    /// Feed one response APDU received from the authenticator. Returns the
    /// next step (`Send` with the next APDU in `out`, or `Done`).
    pub fn feed(
        &mut self,
        apdu_resp: &[u8],
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<ClientStep, NfcError> {
        if self.in_flight() && now_ms > self.deadline_ms {
            self.phase = Phase::Failed;
            return Err(NfcError::Timeout);
        }
        if apdu_resp.len() < 2 {
            self.phase = Phase::Failed;
            return Err(NfcError::UnexpectedResponse);
        }
        let sw = u16::from_be_bytes([
            apdu_resp[apdu_resp.len() - 2],
            apdu_resp[apdu_resp.len() - 1],
        ]);
        let data = &apdu_resp[..apdu_resp.len() - 2];

        let phase = self.phase;
        match phase {
            Phase::Selecting => {
                if sw != SW_OK {
                    self.phase = Phase::Failed;
                    return Err(NfcError::Status(sw));
                }
                if data != VERSION_FIDO_2_0 && data != VERSION_U2F_V2 {
                    self.phase = Phase::Failed;
                    return Err(NfcError::UnexpectedResponse);
                }
                self.version_buf[..data.len()].copy_from_slice(data);
                self.version_len = data.len();
                self.selected = true;
                self.phase = Phase::Idle;
                Ok(ClientStep::Done)
            }
            Phase::AwaitCmdAck => {
                if sw == SW_STATUS_UPDATE {
                    if !self.getresp || self.req_off < self.req_len {
                        self.phase = Phase::Failed;
                        return Err(NfcError::UnexpectedResponse);
                    }
                    self.store_status(data)?;
                    let n = encode_nfc_getresponse(out)?;
                    self.phase = Phase::AwaitNfcGet;
                    Ok(ClientStep::Send(n))
                } else if sw == SW_OK {
                    self.append(data)?;
                    if self.req_off < self.req_len {
                        let n = self.encode_next_command(out)?;
                        Ok(ClientStep::Send(n))
                    } else {
                        self.phase = Phase::Done;
                        Ok(ClientStep::Done)
                    }
                } else if sw & 0xFF00 == 0x6100 {
                    if self.req_off < self.req_len {
                        self.phase = Phase::Failed;
                        return Err(NfcError::UnexpectedResponse);
                    }
                    self.append(data)?;
                    let n = encode_get_response(sw as u8, out)?;
                    self.phase = Phase::AwaitIsoGet;
                    Ok(ClientStep::Send(n))
                } else {
                    self.phase = Phase::Failed;
                    Err(NfcError::Status(sw))
                }
            }
            Phase::AwaitIsoGet => {
                if sw == SW_OK {
                    self.append(data)?;
                    self.phase = Phase::Done;
                    Ok(ClientStep::Done)
                } else if sw & 0xFF00 == 0x6100 {
                    self.append(data)?;
                    let n = encode_get_response(sw as u8, out)?;
                    Ok(ClientStep::Send(n))
                } else {
                    self.phase = Phase::Failed;
                    Err(NfcError::Status(sw))
                }
            }
            Phase::AwaitNfcGet => {
                if sw == SW_OK {
                    self.append(data)?;
                    self.phase = Phase::Done;
                    Ok(ClientStep::Done)
                } else if sw == SW_STATUS_UPDATE {
                    self.store_status(data)?;
                    let n = encode_nfc_getresponse(out)?;
                    Ok(ClientStep::Send(n))
                } else if sw & 0xFF00 == 0x6100 {
                    self.append(data)?;
                    let n = encode_get_response(sw as u8, out)?;
                    self.phase = Phase::AwaitIsoGet;
                    Ok(ClientStep::Send(n))
                } else {
                    self.phase = Phase::Failed;
                    Err(NfcError::Status(sw))
                }
            }
            Phase::Idle | Phase::Done | Phase::Failed => Err(NfcError::InvalidState),
        }
    }

    fn append(&mut self, data: &[u8]) -> Result<(), NfcError> {
        if self.resp_len + data.len() > MAX_MSG {
            self.phase = Phase::Failed;
            return Err(NfcError::TooLong);
        }
        self.resp_buf[self.resp_len..self.resp_len + data.len()].copy_from_slice(data);
        self.resp_len += data.len();
        Ok(())
    }

    fn store_status(&mut self, data: &[u8]) -> Result<(), NfcError> {
        if data.len() > STATUS_MAX {
            self.phase = Phase::Failed;
            return Err(NfcError::TooLong);
        }
        self.status_buf[..data.len()].copy_from_slice(data);
        self.status_len = data.len();
        Ok(())
    }

    fn encode_next_command(&mut self, out: &mut [u8]) -> Result<usize, NfcError> {
        let remaining = self.req_len - self.req_off;
        let start = self.req_off;
        let n = if remaining > SHORT_MAX_DATA {
            let chunk = CHAIN_CHUNK.min(remaining);
            let n = encode_chain_chunk(&self.req_buf[start..start + chunk], out)?;
            self.req_off += chunk;
            n
        } else {
            let p1 = if self.getresp {
                P1_GETRESPONSE_SUPPORTED
            } else {
                0
            };
            let n = encode_msg_short(&self.req_buf[start..start + remaining], p1, out)?;
            self.req_off = self.req_len;
            n
        };
        Ok(n)
    }
}

#[cfg(test)]
mod tests;
