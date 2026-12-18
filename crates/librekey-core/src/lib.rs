//! Hardware-independent FIDO2 / CTAP2 passkey authenticator core.
//!
//! `librekey-core` contains the full protocol implementation (CTAPHID framing,
//! CTAP2 commands, clientPIN protocols 1 and 2, ES256 credentials, resident
//! credential storage logic) and talks to the hardware only through two small
//! traits:
//!
//! * [`storage::Storage`] — atomic snapshot storage (flash on MCUs, RAM/Vec on
//!   host);
//! * [`platform::Platform`] — random bytes and the prompt/user-event UI seam
//!   (`set_prompt` / `poll_user`); [`ui`] maps prompts to display views.
//!
//! Everything above those traits is portable across chips (and runs on the
//! host for simulation and tests).

#![no_std]

#[cfg(any(test, feature = "memory-storage"))]
extern crate alloc;

pub mod authenticator;
pub mod cbor;
pub mod cred_id;
pub mod crypto;
pub mod ctap2;
pub mod error;
pub mod platform;
pub mod router;
pub mod state;
pub mod storage;
pub mod time;
pub mod ui;
pub mod usb;

pub use authenticator::{
    Activity, Authenticator, BROADCAST_CID, CAPABILITY_CBOR, CTAPHID_PROTOCOL_VERSION,
    DEVICE_CAPABILITIES, HID_PACKET_SIZE, MAX_MSG, MAX_TX, hid_cmd, hid_err, keepalive_status,
};
pub use router::{CtapHidLink, Router};
