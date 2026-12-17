//! Backend-agnostic BLE transport building blocks for librekey.
//!
//! One BLE transport, two pluggable backends (see
//! `docs/design-input-pin-ble.md` §5):
//!
//! * **companion** — the MCU has no BLE radio; a companion BLE MCU runs the
//!   BLE stack + FIDO BLE GATT service and talks to the main MCU over
//!   UART/SPI with the frame protocol in [`frame`].
//! * **native** — the MCU has its own BLE stack (e.g. CH32V208); the chip
//!   crate implements [`BleBackend`] directly on top of it.
//!
//! Everything in this crate is `no_std`, allocation-free and host-testable:
//! GATT report fragmentation ([`packet`]), the [`BleBackend`] seam
//! ([`backend`]), discovery/pairing/access-control policy ([`policy`]) and
//! the companion frame protocol ([`frame`]).

#![no_std]

pub mod backend;
pub mod bond_log;
pub mod fido;
pub mod frame;
pub mod packet;
pub mod policy;

pub use backend::{BleBackend, BleControl, BleError, PairingIo};
pub use fido::{CtapBleBridge, FidoFrameAssembler, FidoFrameSplitter, HostOutcome};
pub use packet::{BleReportAssembler, BleReportSplitter};
pub use policy::{BleSecurityPolicy, PolicyAction};

/// CTAPHID report size carried over BLE (identical to USB HID).
pub const REPORT_SIZE: usize = 64;

/// Maximum message size advertised by the core (`maxMsgSize`).
pub const MAX_MSG_SIZE: usize = 1024;
