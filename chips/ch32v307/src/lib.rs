//! CH32V307 chip support layer for LibreKey.
//!
//! * [`store`] — power-loss-safe flash snapshot store using the shared
//!   20 KiB geometry (two 16-page snapshot banks, 16-page hot log, two
//!   16-page large-blob banks) placed in the last 20 KiB of the zero-wait
//!   `USR_1` flash block.
//! * `hw` (riscv32 only) — binds the store to `ch32-hal`'s flash driver,
//!   exposes the CH32V307 hardware TRNG (`Entropy`) and the USB identity.
//!
//! The CH32V307 (QingKe V4F, RV32IMAFC) has a hardware true random number
//! generator: [`hw::Entropy`] reads it directly. A TRNG that keeps failing
//! halts the device; there is no software fallback to a predictable source.
//! Its USB FS interface on PA11/PA12 is an OTG
//! controller (`ch32-hal::otg_fs`), unlike the USBD device block on
//! CH32V203/CH32V208.

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "CH32V307";

pub mod store;

#[cfg(target_arch = "riscv32")]
pub mod hw;

pub use store::{FLASH_BYTES, FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};

#[cfg(target_arch = "riscv32")]
pub use hw::{Entropy, HwFlash, chip_name};
