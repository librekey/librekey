//! nRF52840 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-nrf`'s NVMC driver; the store lives in the last 20 KiB of the
//!   1 MiB internal flash (one 4 KiB NVMC sector per store region).
//! * [`Entropy`] reads the nRF52840 hardware RNG (`RNG` peripheral) in
//!   blocking mode.
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use embassy_nrf::mode::Blocking;
use embassy_nrf::nvmc::Nvmc;
use embassy_nrf::rng::Rng;
use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};

use crate::store::{FLASH_PAGE_SIZE, PageFlash, SECTOR_SIZE, STORE_OFFSET};

/// Hardware flash access backed by `embassy-nrf`'s NVMC driver.
pub struct HwFlash<'d> {
    nvmc: Nvmc<'d>,
}

impl<'d> HwFlash<'d> {
    pub fn new(nvmc: Nvmc<'d>) -> Self {
        Self { nvmc }
    }
}

fn store_offset(offset: usize) -> u32 {
    (STORE_OFFSET + offset) as u32
}

impl PageFlash for HwFlash<'_> {
    const BANK_PAGES: usize = crate::store::BANK_PAGES;
    const HOT_PAGES: usize = crate::store::HOT_PAGES;
    const LARGE_BLOB_BANK_PAGES: usize = crate::store::LARGE_BLOB_BANK_PAGES;

    fn read(&mut self, offset: usize, out: &mut [u8]) {
        // Memory-mapped read; only fails on an out-of-bounds request, which
        // would be a bug in the store layout.
        let _ = ReadNorFlash::read(&mut self.nvmc, store_offset(offset), out);
    }

    fn program(
        &mut self,
        offset: usize,
        data: &[u8; FLASH_PAGE_SIZE],
    ) -> Result<(), librekey_core::error::StorageError> {
        NorFlash::write(&mut self.nvmc, store_offset(offset), data)
            .map_err(|_| librekey_core::error::StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), librekey_core::error::StorageError> {
        // Erase the whole 4 KiB NVMC sector containing the offset.
        let abs = store_offset(offset) & !(SECTOR_SIZE as u32 - 1);
        NorFlash::erase(&mut self.nvmc, abs, abs + SECTOR_SIZE as u32)
            .map_err(|_| librekey_core::error::StorageError::Io)
    }

    fn erase_size(&self) -> usize {
        SECTOR_SIZE
    }
}

/// Random byte source for the authenticator, backed by the nRF52840 hardware
/// RNG peripheral (blocking mode; no interrupt binding needed).
pub struct Entropy<'d> {
    rng: Rng<'d, Blocking>,
}

impl<'d> Entropy<'d> {
    pub fn new(rng: Rng<'d, Blocking>) -> Self {
        Self { rng }
    }

    /// Read bytes from the hardware RNG.
    pub fn fill(&mut self, out: &mut [u8]) {
        self.rng.blocking_fill_bytes(out);
    }
}

/// Name of the chip (fixed string; the nRF52840 has no chip-ID register used
/// here).
pub fn chip_name() -> &'static str {
    "nRF52840"
}

/// USB device identity and HID descriptors for the passkey authenticator.
pub mod usb {
    pub use librekey_core::usb::{MAX_POWER_MA, VID};

    pub const PID: u16 = 0x0008;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (nRF52840)";
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &librekey_core::usb::HID_REPORT_DESCRIPTOR;
}
