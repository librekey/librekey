//! CH32V208 chip support layer for LibreKey.
//!
//! * [`store`] — power-loss-safe flash snapshot store placed at the top of
//!   the chip's 128 KiB internal flash using the compact 7.5 KiB CH32
//!   geometry (14-page banks + 2-page hot log, large blob embedded in the
//!   v6 snapshot).
//! * `hw` (riscv32 only) — binds the store to `ch32-hal`'s flash driver,
//!   the UID + jitter seeded DRBG entropy source and the USB identity.
//!
//! The CH32V208 is a CH32V203-class core (QingKe V4C, RV32IMAC) with a
//! 2.4 GHz BLE radio. LibreKey currently drives only its USB FS device
//! (`USBD`, PA11/PA12); the WCH BLE stack has no Rust support yet, so BLE
//! transport is not wired on this chip.

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "CH32V208";

pub mod store;

#[cfg(target_arch = "riscv32")]
pub mod hw;

pub use store::HOT_BYTES;
pub use store::{FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};

#[cfg(target_arch = "riscv32")]
pub use hw::{Entropy, HwFlash, chip_name};
