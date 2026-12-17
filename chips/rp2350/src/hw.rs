//! RP2350 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-rp`'s QSPI flash driver. Each 4 KiB bank is one erase sector.
//! * [`Entropy`] reads the RP2350 hardware TRNG (no DRBG seeding needed).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use embassy_rp::flash::{Blocking, Flash};
use embassy_rp::peripherals::{FLASH, TRNG};
use embassy_rp::trng::Trng;

use librekey_core::error::StorageError;
use librekey_store::{FLASH_PAGE_SIZE, PageFlash};

use crate::store::{FLASH_BYTES, SECTOR_SIZE, STORE_OFFSET};

/// Hardware flash access backed by `embassy-rp`'s QSPI flash driver.
pub struct HwFlash<'d> {
    flash: Flash<'d, FLASH, Blocking, FLASH_BYTES>,
}

impl<'d> HwFlash<'d> {
    pub fn new(flash: Flash<'d, FLASH, Blocking, FLASH_BYTES>) -> Self {
        Self { flash }
    }
}

fn flash_offset(offset: usize) -> u32 {
    (STORE_OFFSET + offset) as u32
}

impl PageFlash for HwFlash<'_> {
    fn read(&mut self, offset: usize, out: &mut [u8]) {
        // Memory-mapped XIP read; only fails on an out-of-bounds request.
        let _ = self.flash.blocking_read(flash_offset(offset), out);
    }

    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
        self.flash
            .blocking_write(flash_offset(offset), data)
            .map_err(|_| StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
        // Erase the whole 4 KiB sector containing the offset.
        let abs = flash_offset(offset) & !(SECTOR_SIZE as u32 - 1);
        self.flash
            .blocking_erase(abs, abs + SECTOR_SIZE as u32)
            .map_err(|_| StorageError::Io)
    }

    fn erase_size(&self) -> usize {
        SECTOR_SIZE
    }
}

/// Random byte source for the authenticator, backed by the RP2350 TRNG.
pub struct Entropy<'d> {
    trng: Trng<'d, TRNG>,
}

impl<'d> Entropy<'d> {
    pub fn new(trng: Trng<'d, TRNG>) -> Self {
        Self { trng }
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        self.trng.blocking_fill_bytes(out);
    }
}

/// USB device identity and HID descriptors for the passkey authenticator.
pub mod usb {
    pub use librekey_core::usb::{MAX_POWER_MA, VID};

    pub const PID: u16 = 0x0004;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (RP2350)";
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &librekey_core::usb::HID_REPORT_DESCRIPTOR;
}
