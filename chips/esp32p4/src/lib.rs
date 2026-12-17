//! Espressif ESP32-P4 chip support layer for LibreKey.
//!
//! The ESP32-P4 has no integrated BLE/Wi-Fi radio (boards pair it with an
//! external companion chip when wireless is needed) but does carry a USB 2.0
//! OTG controller, so LibreKey uses the USB HID CTAPHID transport here.
//!
//! * [`store`] — the shared two-bank [`librekey_store::FlashStore`] placed in
//!   a dedicated 24 KiB `storage` flash partition (five 4 KiB sectors for the
//!   20 KiB credential store incl. large-blob banks, one spare sector);
//! * [`hw`] — binds the store to the partition table ([`HwFlash`]), exposes the
//!   hardware RNG (`Entropy`) and the USB identity/HID descriptors.

#![no_std]

/// Human-readable chip family name (reported in `BoardInfo`).
pub const CHIP_NAME: &str = "ESP32-P4";

pub mod store;

#[cfg(target_arch = "riscv32")]
pub mod hw;

pub use store::{FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};

#[cfg(target_arch = "riscv32")]
pub use hw::{Entropy, HwFlash};
