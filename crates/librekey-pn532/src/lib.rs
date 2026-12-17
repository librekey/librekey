//! PN532 NFC controller protocol support for LibreKey.
//!
//! `no_std`, no allocator, zero dependencies:
//!
//! * [`frame`] — host-information frame encoding, ACK/NACK handling and an
//!   incremental frame assembler for the byte streams of HSU / I2C / SPI.
//! * [`commands`] — the PN532 commands needed to emulate an ISO14443-4
//!   (ISO-DEP) PICC and forward ISO7816-4 APDUs to the host MCU
//!   (`TgInitAsTarget`, `TgGetData`, `TgSetData`, ...).
//! * [`target`] — a non-blocking target-mode state machine (`Pn532Target`)
//!   that initialises the PN532, waits for a phone tap, exchanges C-/R-APDUs
//!   with an [`target::ApduHandler`] and restarts after field release.
//!
//! The crate only speaks the PN532 wire protocol; the actual NFC/CTAP2
//! APDU state machine lives in `librekey-nfc`, and the board-specific UART /
//! SPI / I2C byte transport lives in the board crate.

#![no_std]

pub mod commands;
pub mod frame;
pub mod target;

pub use commands::*;
pub use frame::{ACK_FRAME, FrameAssembler, FrameEvent, Pn532Error, encode_frame};
pub use target::{ApduHandler, ByteIo, Pn532Target};
