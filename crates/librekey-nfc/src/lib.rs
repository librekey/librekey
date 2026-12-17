//! Backend-agnostic CTAP2-over-NFC transport logic for LibreKey.
//!
//! Mirrors the role of `librekey-ble`: pure protocol logic, `no_std`, no
//! allocation, no external crates, and no dependency on a particular NFC
//! controller. A concrete reader/emu backend only has to move raw APDUs
//! between the phone reader and [`server::NfcServer`].
//!
//! The wire format follows CTAP 2.2 §11.3 (ISO 7816-4 over ISO 14443-A):
//!
//! * The client first selects the FIDO applet with the AID
//!   `A0 00 00 06 47 2F 00 01` (`SELECT 00 A4 04 00`), which answers with
//!   `"FIDO_2_0"` (this crate targets CTAP2-only authenticators).
//! * CTAP2 commands travel in `NFCCTAP_MSG` (`80 10 P1 00 Data [Le]`). The
//!   payload is the raw CTAP command byte + CBOR (there is no CTAPHID framing
//!   over NFC).
//! * Successful replies carry `CTAP status || response data` with `SW=9000`.
//!   Status updates use `SW=9100` and are polled with `NFCCTAP_GETRESPONSE`
//!   (`80 11 00 00 [Le]`).
//! * Long requests use either extended-length APDUs or ISO 7816-4 command
//!   chaining (`CLA=0x90` chunks followed by the final `CLA=0x80` APDU).
//!   Long short-APDU replies use ISO 7816-4 response chaining (`SW=61XX` +
//!   `GET RESPONSE 00 C0 00 00 Le`).
//! * `NFCCTAP_CONTROL END CTAP_MSG` (`80 12 01 00`) deselects the applet.
//!
//! [`server::NfcServer`] is the device-side state machine (APDU in -> [`server::ApduAction`]),
//! and [`client::NfcClient`] is the host-side state machine used by tests and
//! host tooling.
//!
//! [`service::NfcService`] glues [`server::NfcServer`] to a CTAP2 backend
//! (implemented by `librekey-core`'s `Router` through [`service::CtapBackend`])
//! and handles the tap-as-user-presence (`nfcUserPresent`) flag and `9100`
//! async completion. Concrete NFC controllers (e.g. the PN532 target driver)
//! only move APDUs and call the service.

#![no_std]

pub mod apdu;
pub mod client;
pub mod server;
pub mod service;

pub use apdu::{
    AID, ApduError, CHAIN_CHUNK, CLA_CHAINING, CLA_ISO, CLA_PROPRIETARY, CommandApdu,
    EXTENDED_MAX_DATA, EXTENDED_MAX_RESPONSE, INS_GET_RESPONSE, INS_NFCCTAP_CONTROL,
    INS_NFCCTAP_GETRESPONSE, INS_NFCCTAP_MSG, INS_SELECT, P1_CTAP_MSG_MASK, P1_END_CTAP_MSG,
    P1_GETRESPONSE_SUPPORTED, P1_SELECT_BY_DF_NAME, SHORT_MAX_DATA, SHORT_MAX_RESPONSE,
    SW_CLA_NOT_SUPPORTED, SW_CONDITIONS_NOT_SATISFIED, SW_FILE_NOT_FOUND, SW_INS_NOT_SUPPORTED,
    SW_INTERNAL_ERROR, SW_OK, SW_STATUS_UPDATE, SW_WRONG_DATA, SW_WRONG_LENGTH, SW_WRONG_P1P2,
    SW1_MORE_DATA, VERSION_FIDO_2_0, VERSION_U2F_V2, encode_chain_chunk, encode_deselect,
    encode_get_response, encode_msg_extended, encode_msg_short, encode_nfc_getresponse,
    encode_response, encode_select, encode_select_aid, parse_command, sw_more_data,
};
pub use client::{ClientStep, NfcClient, RESPONSE_TIMEOUT_MS};
pub use server::{
    ApduAction, CHAIN_TIMEOUT_MS, MAX_MSG, NfcServer, PENDING_TIMEOUT_MS, STATUS_MAX,
    STATUS_PROCESSING, STATUS_UP_NEEDED,
};
pub use service::{CtapBackend, NfcService, NfcStep};

/// Errors surfaced by the NFC transport state machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NfcError {
    /// Caller-provided output buffer cannot hold the encoded APDU.
    BufferTooSmall,
    /// Message or response exceeds the fixed buffer limits.
    TooLong,
    /// Malformed APDU header/length.
    Truncated,
    /// Lc does not match the available bytes or the command layout is invalid.
    WrongLength,
    /// The state machine is not expecting the call in its current state.
    InvalidState,
    /// The client did not set `P1 & 0x80` on `NFCCTAP_MSG`, so `9100` status
    /// updates cannot be sent.
    GetResponseUnsupported,
    /// No FIDO applet is selected.
    NotSelected,
    /// A response APDU did not match the protocol state (bad version string,
    /// unexpected status word, ...).
    UnexpectedResponse,
    /// The authenticator answered with an ISO 7816-4 error status word.
    Status(u16),
    /// The chaining / pending / response deadline elapsed.
    Timeout,
}

impl From<ApduError> for NfcError {
    fn from(e: ApduError) -> Self {
        match e {
            ApduError::BufferTooSmall => NfcError::BufferTooSmall,
            ApduError::TooLong => NfcError::TooLong,
            ApduError::Truncated => NfcError::Truncated,
            ApduError::WrongLength => NfcError::WrongLength,
        }
    }
}
