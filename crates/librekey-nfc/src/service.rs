//! Glue between [`NfcServer`] (APDU state machine) and a CTAP2 backend
//! (typically `librekey-core`'s `Router`) on the device side.
//!
//! The caller feeds every C-APDU from the NFC front-end into
//! [`NfcService::handle_apdu`] and sends the returned R-APDU. When CTAP2
//! finishes synchronously (the common case, including the NFC tap-as-user-
//! presence path) the response is returned immediately. Otherwise the
//! client is sent a `9100` status update and the caller periodically calls
//! [`NfcService::tick`] so a late response can be stored for the next
//! `NFCCTAP_GETRESPONSE` poll.

use crate::NfcError;
use crate::apdu::{SW_CONDITIONS_NOT_SATISFIED, encode_response};
use crate::server::{ApduAction, MAX_MSG, NfcServer, STATUS_PROCESSING, STATUS_UP_NEEDED};

/// CTAP2 request/response backend used by [`NfcService`].
///
/// All buffers are caller-owned: `out` is always at least [`MAX_MSG`] bytes
/// long in practice (the service passes a fixed `[u8; MAX_MSG]` staging
/// buffer for responses on the device side; host implementations may pass
/// any sufficiently large slice).
pub trait CtapBackend {
    /// Dispatch one CTAP2 request (CTAP command byte + CBOR). Copy a complete
    /// response (`CTAP status || response data`) into `out` and return its
    /// length when the operation finished synchronously, or `None` when it
    /// is pending (async confirmation/timeout).
    fn dispatch(&mut self, request: &[u8], out: &mut [u8], now_ms: u64) -> Option<usize>;

    /// Poll a pending operation. Copy the response into `out` and return its
    /// length once it is available.
    fn poll_response(&mut self, out: &mut [u8], now_ms: u64) -> Option<usize>;

    /// An NFC field session started (tap): satisfies user presence for the
    /// next 120 s per CTAP 2.2 §11.3.
    fn nfc_tap(&mut self, now_ms: u64);

    /// The field was released or the applet was deselected; abort pending
    /// NFC work and discard its queued responses.
    fn nfc_cancel(&mut self);
}

/// What the device should send back to the NFC reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NfcStep {
    /// Send `out[..n]` as the R-APDU.
    Respond(usize),
}

/// Device-side APDU ↔ CTAP2 service.
pub struct NfcService {
    server: NfcServer,
    resp: [u8; MAX_MSG],
    awaiting: bool,
    status_sent: bool,
}

impl Default for NfcService {
    fn default() -> Self {
        Self::new()
    }
}

impl NfcService {
    pub const fn new() -> Self {
        Self {
            server: NfcServer::new(),
            resp: [0; MAX_MSG],
            awaiting: false,
            status_sent: false,
        }
    }

    /// Drop protocol state when the NFC field was lost/restarted.
    pub fn on_released<B: CtapBackend + ?Sized>(&mut self, backend: &mut B) {
        if self.awaiting {
            backend.nfc_cancel();
        }
        self.awaiting = false;
        self.status_sent = false;
        self.server.reset();
    }

    /// The NFC front-end reported a new activated target/field session.
    pub fn on_activated<B: CtapBackend + ?Sized>(&mut self, backend: &mut B, now_ms: u64) {
        backend.nfc_tap(now_ms);
    }

    /// Feed one C-APDU from the reader.
    pub fn handle_apdu<B: CtapBackend + ?Sized>(
        &mut self,
        apdu: &[u8],
        now_ms: u64,
        backend: &mut B,
        out: &mut [u8],
    ) -> Result<NfcStep, NfcError> {
        let was_selected = self.server.is_selected();
        match self.server.handle_apdu(apdu, now_ms, out)? {
            ApduAction::Respond(n) => {
                // A successful SELECT means the phone was tapped on the
                // reader: arm the NFC user-presence window.
                if !was_selected && self.server.is_selected() {
                    backend.nfc_tap(now_ms);
                }
                Ok(NfcStep::Respond(n))
            }
            ApduAction::ProcessCtap => {
                if self.awaiting {
                    backend.nfc_cancel();
                    self.awaiting = false;
                    self.status_sent = false;
                }
                let response_len = {
                    let request = self.server.request();
                    backend.dispatch(request, &mut self.resp, now_ms)
                };
                if let Some(n) = response_len {
                    let n = n.min(self.resp.len());
                    let out_len = self.server.respond(&self.resp[..n], now_ms, out)?;
                    return Ok(NfcStep::Respond(out_len));
                }
                if self.server.getresponse_supported() {
                    let out_len = self.server.respond_status(STATUS_UP_NEEDED, now_ms, out)?;
                    self.awaiting = true;
                    self.status_sent = true;
                    Ok(NfcStep::Respond(out_len))
                } else {
                    // No 9100 support: cannot defer. Cancel the CTAP op and
                    // answer with CONDITIONS OF USE NOT SATISFIED.
                    backend.nfc_cancel();
                    self.server.reset();
                    let n = encode_response(&[], SW_CONDITIONS_NOT_SATISFIED, out)?;
                    Ok(NfcStep::Respond(n))
                }
            }
        }
    }

    /// Periodic pump: expires protocol state and stores late CTAP responses
    /// for the next `NFCCTAP_GETRESPONSE` poll. Call every few milliseconds.
    pub fn tick<B: CtapBackend + ?Sized>(&mut self, now_ms: u64, backend: &mut B) {
        self.server.tick(now_ms);
        if !self.awaiting {
            return;
        }
        let Some(n) = backend.poll_response(&mut self.resp, now_ms) else {
            self.server.tick(now_ms);
            return;
        };
        let n = n.min(self.resp.len());
        if self.status_sent {
            let _ = self.server.finish(&self.resp[..n], now_ms);
        }
        self.awaiting = false;
        self.status_sent = false;
        self.server.tick(now_ms);
    }

    /// Whether a synchronous response is still pending (`9100` polled).
    pub fn is_awaiting(&self) -> bool {
        self.awaiting
    }

    /// Current `9100` status hint for pending work (`UP_NEEDED` while waiting,
    /// `PROCESSING` otherwise).
    pub fn status_hint(&self) -> &'static [u8] {
        if self.awaiting {
            STATUS_UP_NEEDED
        } else {
            STATUS_PROCESSING
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
