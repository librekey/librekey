//! CH32V203 chip support layer for LibreKey.
//!
//! * [`store`] — power-loss-safe flash snapshot store implementing the core's
//!   [`librekey_core::storage::Storage`] trait. The logic is generic over a
//!   tiny [`store::PageFlash`] trait so it can be unit tested on the host.
//! * `hw` (riscv32 only) — binds the store to `ch32-hal`'s flash driver,
//!   entropy source and board constants.
//!
//! The portable protocol logic lives in `librekey-core`; this crate only
//! contains what is specific to the WCH CH32V203 (QingKe V4B, RV32IMAC).

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "CH32V203";

pub mod store;

#[cfg(target_arch = "riscv32")]
pub mod hw;

pub use store::{FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};
pub use store::HOT_BYTES;

#[cfg(target_arch = "riscv32")]
pub use hw::{Entropy, HwFlash, chip_name};
