//! Raspberry Pi RP2350 (ARM Cortex-M33) chip support layer for LibreKey.
//!
//! * [`store`] — the shared two-bank [`librekey_store::FlashStore`] placed at
//!   the end of the 4 MiB QSPI flash (external NOR flash on the Pico 2): five
//!   contiguous 4 KiB sectors (2 snapshot banks + hot log + 2 large-blob
//!   banks), each region matching one erase sector;
//! * `hw` (ARM builds only) — binds the store to `embassy-rp`'s flash driver
//!   (XIP-safe RAM helpers), exposes the hardware TRNG (`Entropy`) and the
//!   USB identity/HID descriptors.
//!
//! RP2350 has a hardware TRNG: [`hw::Entropy`] reads it directly instead of
//! seeding a DRBG from flash IDs and jitter (as RP2040 does).

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "RP2350";

pub mod store;

#[cfg(target_arch = "arm")]
pub mod hw;

pub use store::{FLASH_BYTES, FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};

#[cfg(target_arch = "arm")]
pub use hw::{Entropy, HwFlash};
