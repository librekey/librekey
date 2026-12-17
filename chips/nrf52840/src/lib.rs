//! Nordic nRF52840 chip support layer for LibreKey.
//!
//! * [`store`] — power-loss-safe flash snapshot store using the shared
//!   20 KiB geometry placed in the last 20 KiB of the 1 MiB internal flash
//!   (nRF52840 NVMC: 4 KiB erase pages, 4-byte write granularity).
//! * `hw` (ARM builds only) — binds the store to `embassy-nrf`'s NVMC
//!   driver, exposes the nRF52840 hardware RNG as [`hw::Entropy`] and the
//!   USB identity.
//!
//! USB: the nRF52840 has a full-speed USB 2.0 device controller (dedicated
//! D+/D- pins) driven here through `embassy-nrf`'s USB driver. The 2.4 GHz
//! BLE radio is not wired yet: BLE transport would need the SoftDevice
//! Controller (`nrf-sdc`) + `trouble-host`, which is a follow-up.

#![no_std]

/// Human-readable chip family name.
pub const CHIP_NAME: &str = "nRF52840";

pub mod store;

#[cfg(target_arch = "arm")]
pub mod hw;

pub use store::{FLASH_BYTES, FlashStore, PageFlash, STORE_BYTES, STORE_CAPACITY, STORE_OFFSET};

#[cfg(target_arch = "arm")]
pub use hw::{Entropy, HwFlash, chip_name};
