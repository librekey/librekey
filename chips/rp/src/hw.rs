//! RP2040 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-rp`'s QSPI flash driver. Each 4 KiB bank is one erase sector.
//! * [`Entropy`] seeds a SHA-256 DRBG from the external flash unique ID,
//!   JEDEC ID and boot jitter (RP2040 has no hardware TRNG).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use embassy_rp::flash::{Blocking, Flash};
use embassy_rp::peripherals::FLASH;

use librekey_core::crypto::{Drbg, fold_drbg_seed};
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

/// Random byte source for the authenticator.
///
/// RP2040 has no hardware TRNG. We seed a SHA-256 DRBG from the external
/// flash's 64-bit unique ID, its JEDEC ID and boot-time timing jitter
/// supplied by the board, adding fresh jitter through [`Entropy::reseed`].
/// For production, pair with an external TRNG or noise source.
pub struct Entropy {
    drbg: Drbg,
}

impl Entropy {
    pub fn new(uid: &[u8], jedec_id: u32, boot_jitter: &[u8]) -> Self {
        let uid = &uid[..core::cmp::min(uid.len(), 16)];
        let jedec = jedec_id.to_le_bytes();
        let seed = fold_drbg_seed(&[b"librekey-rp2040-entropy-v1", uid, &jedec], boot_jitter);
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

    pub const PID: u16 = 0x0003;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (RP2040)";
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &librekey_core::usb::HID_REPORT_DESCRIPTOR;
}
