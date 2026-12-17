//! Raspberry Pi RP2040 (ARM Cortex-M0+) chip support layer for LibreKey.
//!
//! * [`store`] — the shared two-bank [`librekey_store::FlashStore`] placed at
//!   the end of the 2 MiB QSPI flash (external NOR flash on the Pico): five
//!   contiguous 4 KiB sectors (two snapshot banks, hot log and two large-blob
//!   banks), each region matching one erase sector;
//! * `hw` (ARM builds only) — binds the store to `embassy-rp`'s flash driver
//!   (XIP-safe RAM helpers), exposes the UID-seeded DRBG (`Entropy`) and the
//!   USB identity/HID descriptors.
//!
//! RP2040 has no hardware TRNG; entropy comes from the external flash's
//! 64-bit unique ID + JEDEC ID + boot-time timing jitter mixed into a SHA-256
//! DRBG (same design as the CH32V203 port).

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "RP2040";

pub mod store;

#[cfg(target_arch = "arm")]
pub mod hw;

pub use store::{FLASH_BYTES, FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};

#[cfg(target_arch = "arm")]
pub use hw::{Entropy, HwFlash};
