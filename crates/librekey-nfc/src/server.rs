//! Device-side CTAP2-over-NFC APDU state machine.
//!
//! Feed each raw command APDU received from the reader into
//! [`NfcServer::handle_apdu`]. It handles applet selection, command chaining,
//! response chaining, `NFCCTAP_GETRESPONSE` polling and timeouts, and hands a
//! completed CTAP message to the caller as [`ApduAction::ProcessCtap`]. The
//! caller then answers with [`NfcServer::respond`] (synchronous) or
//! [`NfcServer::respond_status`] + [`NfcServer::finish`] (asynchronous).

use crate::NfcError;
use crate::apdu::*;

/// Maximum CTAP message size accepted/replied (matches `librekey-core`
/// `MAX_MSG` / `MAX_TX`).
pub const MAX_MSG: usize = 1024;

/// A chained (`CLA=0x90`) request is dropped if the next APDU does not arrive
/// within this many milliseconds.
pub const CHAIN_TIMEOUT_MS: u64 = 1_000;

/// An unanswered CTAP request / undelivered response is dropped after this
/// many milliseconds without APDU activity.
pub const PENDING_TIMEOUT_MS: u64 = 30_000;

/// Maximum bytes of `9100` status data.
pub const STATUS_MAX: usize = 4;

/// Conventional `9100` status data: processing.
pub const STATUS_PROCESSING: &[u8] = &[0x01];
/// Conventional `9100` status data: waiting for user presence.
pub const STATUS_UP_NEEDED: &[u8] = &[0x02];

/// Outcome of [`NfcServer::handle_apdu`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApduAction {
    /// An APDU response of this length has been written to the caller's `out`
    /// buffer and should be transmitted to the reader.
    Respond(usize),
    /// A complete CTAP request (CTAP command byte + CBOR) is available from
    /// [`NfcServer::request`]. The caller must answer with [`NfcServer::respond`]
    /// or [`NfcServer::respond_status`].
    ProcessCtap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TxState {
    None,
    Processing,
    Ready,
}

/// Device-side CTAP2-over-NFC state machine.
pub struct NfcServer {
    selected: bool,
    rx_buf: [u8; MAX_MSG],
    chain: bool,
    chain_len: usize,
    chain_last_ms: u64,
    req_len: usize,
    req_extended: bool,
    req_getresp: bool,
    req_le: u32,
    tx_buf: [u8; MAX_MSG],
    tx_len: usize,
    tx_off: usize,
    tx_state: TxState,
    tx_extended: bool,
    tx_last_ms: u64,
    status_buf: [u8; STATUS_MAX],
    status_len: usize,
    status_sent: bool,
}

impl Default for NfcServer {
    fn default() -> Self {
        Self::new()
    }
}

fn reply_sw(out: &mut [u8], sw: u16) -> Result<ApduAction, NfcError> {
    let n = encode_response(&[], sw, out)?;
    Ok(ApduAction::Respond(n))
}

impl NfcServer {
    pub const fn new() -> Self {
        Self {
            selected: false,
            rx_buf: [0; MAX_MSG],
            chain: false,
            chain_len: 0,
            chain_last_ms: 0,
            req_len: 0,
            req_extended: false,
            req_getresp: false,
            req_le: 0,
            tx_buf: [0; MAX_MSG],
            tx_len: 0,
            tx_off: 0,
            tx_state: TxState::None,
            tx_extended: false,
            tx_last_ms: 0,
            status_buf: [0; STATUS_MAX],
            status_len: 0,
            status_sent: false,
        }
    }

    /// Drop all protocol state (call when the RF field is lost or on boot).
    pub fn reset(&mut self) {
        self.selected = false;
        self.abort_chain();
        self.req_len = 0;
        self.req_extended = false;
        self.req_getresp = false;
        self.req_le = 0;
        self.clear_pending();
    }

    /// Expire stale chaining/pending state. Call periodically or rely on the
    /// implicit expiry at the start of every [`Self::handle_apdu`].
    pub fn tick(&mut self, now_ms: u64) {
        self.expire(now_ms);
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// The CTAP request assembled from the latest completed APDU/chaining
    /// sequence (valid after [`ApduAction::ProcessCtap`]).
    pub fn request(&self) -> &[u8] {
        &self.rx_buf[..self.req_len]
    }

    /// Whether the request arrived in extended-length encoding.
    pub fn request_extended(&self) -> bool {
        self.req_extended
    }

    /// Whether the client allowed `9100` status updates (`P1 & 0x80`).
    pub fn getresponse_supported(&self) -> bool {
        self.req_getresp
    }

    /// True while a CTAP request is being processed or its response is still
    /// waiting to be delivered.
    pub fn has_pending(&self) -> bool {
        self.tx_state != TxState::None
    }

    /// Handle one raw command APDU.
    ///
    /// Protocol errors are answered with an ISO 7816-4 status word via
    /// [`ApduAction::Respond`]; `Err` is returned only when `out` is too
    /// small to encode even a bare status word.
    pub fn handle_apdu(
        &mut self,
        apdu: &[u8],
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        self.expire(now_ms);

        let cmd = match parse_command(apdu) {
            Ok(c) => c,
            Err(ApduError::Truncated | ApduError::WrongLength) => {
                return reply_sw(out, SW_WRONG_LENGTH);
            }
            Err(_) => return Err(NfcError::BufferTooSmall),
        };

        // ISO 7816-4 command chaining: only NFCCTAP_MSG may be chained.
        if cmd.cla == CLA_CHAINING {
            return self.handle_chain_chunk(&cmd, now_ms, out);
        }

        // The final NFCCTAP_MSG (CLA=0x80) continues an active chain; every
        // other command aborts an unfinished chained request.
        if !(cmd.cla == CLA_PROPRIETARY && cmd.ins == INS_NFCCTAP_MSG) {
            self.abort_chain();
        }

        match (cmd.cla, cmd.ins) {
            (CLA_ISO, INS_SELECT) => self.handle_select(&cmd, out),
            (CLA_PROPRIETARY, INS_NFCCTAP_CONTROL) => self.handle_control(&cmd, out),
            (CLA_PROPRIETARY, INS_NFCCTAP_MSG) => self.handle_msg(&cmd, now_ms, out),
            (CLA_PROPRIETARY, INS_NFCCTAP_GETRESPONSE) => {
                self.handle_getresponse(&cmd, now_ms, out)
            }
            (CLA_ISO | CLA_PROPRIETARY, INS_GET_RESPONSE) => {
                self.handle_iso_get_response(&cmd, out)
            }
            (CLA_ISO | CLA_PROPRIETARY, _) => reply_sw(out, SW_INS_NOT_SUPPORTED),
            _ => reply_sw(out, SW_CLA_NOT_SUPPORTED),
        }
    }

    /// Complete a synchronous CTAP request: store `ctap_response`
    /// (`CTAP status || response data`) and encode the immediate APDU reply
    /// for the pending `NFCCTAP_MSG` (first chunk if short response chaining
    /// is needed; the remainder is fetched with `GET RESPONSE`).
    pub fn respond(
        &mut self,
        ctap_response: &[u8],
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<usize, NfcError> {
        self.store_response(ctap_response, now_ms)?;
        if self.tx_extended {
            self.drain_extended(out)
        } else {
            let le = (self.req_le as usize).min(SHORT_MAX_RESPONSE);
            self.drain_short(le, out)
        }
    }

    /// Answer the pending `NFCCTAP_MSG` with a `9100` status update carrying
    /// `status`. Fails with [`NfcError::GetResponseUnsupported`] when the
    /// client did not set `P1 & 0x80`.
    pub fn respond_status(
        &mut self,
        status: &[u8],
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<usize, NfcError> {
        if self.tx_state != TxState::Processing {
            return Err(NfcError::InvalidState);
        }
        if !self.req_getresp {
            return Err(NfcError::GetResponseUnsupported);
        }
        if status.len() > STATUS_MAX {
            return Err(NfcError::TooLong);
        }
        self.status_buf[..status.len()].copy_from_slice(status);
        self.status_len = status.len();
        self.status_sent = true;
        self.tx_last_ms = now_ms;
        let n = encode_response(&self.status_buf[..self.status_len], SW_STATUS_UPDATE, out)?;
        Ok(n)
    }

    /// Complete an asynchronous request after one or more [`Self::respond_status`]
    /// calls. The response is delivered on the next `NFCCTAP_GETRESPONSE`.
    pub fn finish(&mut self, ctap_response: &[u8], now_ms: u64) -> Result<(), NfcError> {
        if !self.status_sent {
            return Err(NfcError::InvalidState);
        }
        self.store_response(ctap_response, now_ms)
    }

    fn handle_chain_chunk(
        &mut self,
        cmd: &CommandApdu<'_>,
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        if cmd.ins != INS_NFCCTAP_MSG {
            self.abort_chain();
            return reply_sw(out, SW_INS_NOT_SUPPORTED);
        }
        if cmd.p1 != 0 || cmd.p2 != 0 || cmd.extended {
            self.abort_chain();
            return reply_sw(out, SW_WRONG_P1P2);
        }
        if !self.selected {
            self.abort_chain();
            return reply_sw(out, SW_CONDITIONS_NOT_SATISFIED);
        }
        if cmd.data.is_empty() {
            self.abort_chain();
            return reply_sw(out, SW_WRONG_LENGTH);
        }
        if !self.chain {
            // Starting a fresh chained request supersedes any pending reply.
            self.clear_pending();
            self.req_len = 0;
        }
        if self.chain_len + cmd.data.len() > MAX_MSG {
            self.abort_chain();
            return reply_sw(out, SW_WRONG_LENGTH);
        }
        self.rx_buf[self.chain_len..self.chain_len + cmd.data.len()].copy_from_slice(cmd.data);
        self.chain_len += cmd.data.len();
        self.chain = true;
        self.chain_last_ms = now_ms;
        reply_sw(out, SW_OK)
    }

    fn handle_select(
        &mut self,
        cmd: &CommandApdu<'_>,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        if cmd.p1 != P1_SELECT_BY_DF_NAME || cmd.p2 != 0 {
            return reply_sw(out, SW_WRONG_P1P2);
        }
        if cmd.data != AID {
            self.selected = false;
            self.clear_pending();
            self.req_len = 0;
            return reply_sw(out, SW_FILE_NOT_FOUND);
        }
        self.selected = true;
        self.abort_chain();
        self.req_len = 0;
        self.clear_pending();
        let n = encode_response(VERSION_FIDO_2_0, SW_OK, out)?;
        Ok(ApduAction::Respond(n))
    }

    fn handle_control(
        &mut self,
        cmd: &CommandApdu<'_>,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        if cmd.p1 != P1_END_CTAP_MSG || cmd.p2 != 0 {
            return reply_sw(out, SW_WRONG_P1P2);
        }
        if !cmd.data.is_empty() {
            return reply_sw(out, SW_WRONG_LENGTH);
        }
        // END CTAP_MSG deselects the applet; later CTAP commands are ignored
        // (answered with CONDITIONS_NOT_SATISFIED) until the next SELECT.
        self.selected = false;
        self.abort_chain();
        self.req_len = 0;
        self.clear_pending();
        reply_sw(out, SW_OK)
    }

    fn handle_msg(
        &mut self,
        cmd: &CommandApdu<'_>,
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        if cmd.p1 & P1_CTAP_MSG_MASK != 0 || cmd.p2 != 0 {
            self.abort_chain();
            return reply_sw(out, SW_WRONG_P1P2);
        }
        if !self.selected {
            self.abort_chain();
            return reply_sw(out, SW_CONDITIONS_NOT_SATISFIED);
        }
        let prefix = if self.chain { self.chain_len } else { 0 };
        let total = prefix + cmd.data.len();
        if (prefix == 0 && total == 0) || total > MAX_MSG {
            self.abort_chain();
            return reply_sw(out, SW_WRONG_LENGTH);
        }
        self.rx_buf[prefix..total].copy_from_slice(cmd.data);
        self.chain = false;
        self.chain_len = 0;
        self.req_len = total;
        self.req_extended = cmd.extended;
        self.req_getresp = cmd.p1 & P1_GETRESPONSE_SUPPORTED != 0;
        let default_le = if cmd.extended {
            EXTENDED_MAX_RESPONSE as u32
        } else {
            SHORT_MAX_RESPONSE as u32
        };
        self.req_le = cmd.le.unwrap_or(default_le).max(1);

        // Start a new pending response in the processing state.
        self.tx_state = TxState::Processing;
        self.tx_len = 0;
        self.tx_off = 0;
        self.tx_extended = cmd.extended;
        self.tx_last_ms = now_ms;
        self.status_buf = [0; STATUS_MAX];
        self.status_buf[0] = STATUS_PROCESSING[0];
        self.status_len = 1;
        self.status_sent = false;
        Ok(ApduAction::ProcessCtap)
    }

    fn handle_getresponse(
        &mut self,
        cmd: &CommandApdu<'_>,
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        if cmd.p1 != 0 || cmd.p2 != 0 {
            return reply_sw(out, SW_WRONG_P1P2);
        }
        if !cmd.data.is_empty() {
            return reply_sw(out, SW_WRONG_LENGTH);
        }
        if !self.selected {
            return reply_sw(out, SW_CONDITIONS_NOT_SATISFIED);
        }
        match self.tx_state {
            TxState::Processing => {
                if !self.req_getresp {
                    return reply_sw(out, SW_CONDITIONS_NOT_SATISFIED);
                }
                let _ = now_ms;
                let n =
                    encode_response(&self.status_buf[..self.status_len], SW_STATUS_UPDATE, out)?;
                Ok(ApduAction::Respond(n))
            }
            TxState::Ready => {
                self.tx_last_ms = now_ms;
                let n = if self.tx_extended {
                    self.drain_extended(out)?
                } else {
                    let le = cmd.le.unwrap_or(SHORT_MAX_RESPONSE as u32) as usize;
                    self.drain_short(le, out)?
                };
                Ok(ApduAction::Respond(n))
            }
            TxState::None => reply_sw(out, SW_CONDITIONS_NOT_SATISFIED),
        }
    }

    fn handle_iso_get_response(
        &mut self,
        cmd: &CommandApdu<'_>,
        out: &mut [u8],
    ) -> Result<ApduAction, NfcError> {
        if cmd.p1 != 0 || cmd.p2 != 0 {
            return reply_sw(out, SW_WRONG_P1P2);
        }
        if !cmd.data.is_empty() {
            return reply_sw(out, SW_WRONG_LENGTH);
        }
        if self.tx_state != TxState::Ready || self.tx_extended || self.tx_off >= self.tx_len {
            return reply_sw(out, SW_CONDITIONS_NOT_SATISFIED);
        }
        let le = cmd.le.unwrap_or(SHORT_MAX_RESPONSE as u32) as usize;
        let n = self.drain_short(le, out)?;
        Ok(ApduAction::Respond(n))
    }

    fn store_response(&mut self, ctap_response: &[u8], now_ms: u64) -> Result<(), NfcError> {
        if self.tx_state != TxState::Processing {
            return Err(NfcError::InvalidState);
        }
        if ctap_response.is_empty() || ctap_response.len() > MAX_MSG {
            return Err(NfcError::TooLong);
        }
        self.tx_buf[..ctap_response.len()].copy_from_slice(ctap_response);
        self.tx_len = ctap_response.len();
        self.tx_off = 0;
        self.tx_state = TxState::Ready;
        self.tx_last_ms = now_ms;
        Ok(())
    }

    fn drain_short(&mut self, le: usize, out: &mut [u8]) -> Result<usize, NfcError> {
        let remaining = self.tx_len - self.tx_off;
        let want = le.clamp(1, SHORT_MAX_RESPONSE);
        let chunk = remaining.min(want);
        let after = remaining - chunk;
        let sw = if after == 0 {
            SW_OK
        } else {
            sw_more_data(after)
        };
        let start = self.tx_off;
        let n = {
            let data = &self.tx_buf[start..start + chunk];
            encode_response(data, sw, out)?
        };
        self.tx_off += chunk;
        if after == 0 {
            self.tx_state = TxState::None;
        }
        Ok(n)
    }

    fn drain_extended(&mut self, out: &mut [u8]) -> Result<usize, NfcError> {
        let remaining = self.tx_len - self.tx_off;
        let start = self.tx_off;
        let n = {
            let data = &self.tx_buf[start..start + remaining];
            encode_response(data, SW_OK, out)?
        };
        self.tx_off = self.tx_len;
        self.tx_state = TxState::None;
        Ok(n)
    }

    fn abort_chain(&mut self) {
        self.chain = false;
        self.chain_len = 0;
    }

    fn clear_pending(&mut self) {
        self.tx_state = TxState::None;
        self.tx_len = 0;
        self.tx_off = 0;
        self.tx_extended = false;
        self.status_len = 0;
        self.status_sent = false;
    }

    fn expire(&mut self, now_ms: u64) {
        if self.chain && now_ms.saturating_sub(self.chain_last_ms) > CHAIN_TIMEOUT_MS {
            self.abort_chain();
        }
        if self.tx_state != TxState::None
            && now_ms.saturating_sub(self.tx_last_ms) > PENDING_TIMEOUT_MS
        {
            self.clear_pending();
        }
    }
}

#[cfg(test)]
mod tests;
