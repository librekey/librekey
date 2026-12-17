//! STM32F4 (ARM Cortex-M4F) chip support layer for LibreKey.
//!
//! Mirrors [`librekey-ch32v203`] for the ST STM32F4 family:
//!
//! * [`store`] — the shared two-bank [`librekey_store::FlashStore`] placed in
//!   three dedicated 128 KiB flash sectors (sectors 5–7): two banks + hot region
//!   sector, so erasing the inactive bank never touches the active snapshot;
//! * `hw` (ARM builds only) — binds the store to `embassy-stm32`'s flash
//!   driver, exposes the hardware TRNG (`Entropy`) and USB identity/HID
//!   descriptors.
//!
//! The portable protocol logic lives in `librekey-core`; this crate only
//! contains what is specific to STM32F4 (Cortex-M4F, 512 KiB flash layout).

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "STM32F411";

pub mod store;

#[cfg(target_arch = "arm")]
pub mod hw;

pub use store::{
    FLASH_BYTES, FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET,
};

#[cfg(target_arch = "arm")]
pub use hw::{Entropy, HwFlash};