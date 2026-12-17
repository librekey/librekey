//! STM32F4 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-stm32`'s flash driver; bank 0 lives in sector 5, bank 1 in
//!   sector 6 and the hot region in sector 7, so each erase maps to exactly
//!   one sector erase.
//! * [`Entropy`] seeds a SHA-256 DRBG from the chip's 96-bit unique ID plus
//!   boot-time timing jitter (the STM32F411 has no hardware TRNG).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use embassy_stm32::flash::{Blocking, Flash};

use librekey_core::crypto::{Drbg, fold_drbg_seed};
use librekey_core::error::StorageError;
use librekey_store::{FLASH_PAGE_SIZE, PageFlash};

use crate::store::{BANK_STRIDE, FLASH_BYTES, HOT_OFFSET, SECTOR_SIZE, STORE_OFFSET};

/// Hardware flash access backed by `embassy-stm32`'s flash driver.
pub struct HwFlash<'d> {
    flash: Flash<'d, Blocking>,
}

impl<'d> HwFlash<'d> {
    pub fn new(flash: Flash<'d, Blocking>) -> Self {
        Self { flash }
    }
}

fn flash_offset(offset: usize) -> u32 {
    (STORE_OFFSET + offset) as u32
}

impl PageFlash for HwFlash<'_> {
    // STM32F411CE has no spare 128 KiB sector: snapshot banks use sectors 5/6
    // and the hot log uses sector 7, so the large-blob array stays embedded
    // in the v6 snapshot (see docs/architecture.md).
    const LARGE_BLOB_BANK_PAGES: usize = 0;

    fn read(&mut self, offset: usize, out: &mut [u8]) {
        // Memory-mapped read; only fails on an out-of-bounds request, which
        // would be a bug in the store layout.
        let _ = self.flash.blocking_read(flash_offset(offset), out);
    }

    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
        self.flash
            .blocking_write(flash_offset(offset), data)
            .map_err(|_| StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
        // Erase the whole 128 KiB STM32F4 sector containing the offset.
        let abs = flash_offset(offset);
        let sector = abs & !(SECTOR_SIZE as u32 - 1);
        self.flash
            .blocking_erase(sector, sector + SECTOR_SIZE as u32)
            .map_err(|_| StorageError::Io)
    }

    fn bank_offset(&self, bank: usize) -> usize {
        bank * BANK_STRIDE
    }

    fn erase_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn hot_offset(&self) -> usize {
        HOT_OFFSET
    }
}

/// Random byte source for the authenticator.
///
/// The STM32F411 has no hardware TRNG (the RNG peripheral is only present on
/// higher F4 parts). We seed a SHA-256 DRBG from the factory-programmed
/// 96-bit unique ID, the flash size and boot-time timing jitter supplied by
/// the board, then mix in fresh jitter on every call via [`Entropy::reseed`].
/// Like the CH32V203 port, a production board should add an external TRNG.
pub struct Entropy {
    drbg: Drbg,
}

impl Entropy {
    pub fn new(boot_jitter: &[u8]) -> Self {
        let uid = embassy_stm32::uid::uid();
        let flash = (FLASH_BYTES as u32).to_le_bytes();
        let seed = fold_drbg_seed(&[b"librekey-stm32f4-entropy-v1", &uid, &flash], boot_jitter);
        Self {
            drbg: Drbg::from_seed(&seed),
        }
    }

    /// Mix additional jitter into the DRBG.
    pub fn reseed(&mut self, jitter: &[u8]) {
        self.drbg.reseed(jitter);
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        self.drbg.fill(out);
    }
}

/// USB device identity and HID descriptors for the passkey authenticator.
pub mod usb {
    pub use librekey_core::usb::{MAX_POWER_MA, VID};

    pub const PID: u16 = 0x0002;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (STM32F411)";
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &librekey_core::usb::HID_REPORT_DESCRIPTOR;
}
