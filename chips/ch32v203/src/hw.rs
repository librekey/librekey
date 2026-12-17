//! CH32V203 hardware bindings (riscv32 builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `ch32-hal`'s flash driver; the store lives in the last 8 KiB of flash.
//! * [`Entropy`] seeds a SHA-256 DRBG from the chip's 96-bit unique ID plus
//!   caller-supplied jitter (the CH32V203 has no hardware TRNG).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use ch32_hal as hal;
use hal::flash::{Blocking, Flash};
use librekey_core::crypto::{Drbg, fold_drbg_seed};

use crate::store::{FLASH_PAGE_SIZE, PageFlash, STORE_OFFSET};

/// Hardware flash access backed by `ch32-hal`.
pub struct HwFlash<'d> {
    flash: Flash<'d, Blocking>,
}

impl<'d> HwFlash<'d> {
    pub fn new(flash: Flash<'d, Blocking>) -> Self {
        Self { flash }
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
        let _ = self.flash.blocking_read(store_offset(offset), out);
    }

    fn program(
        &mut self,
        offset: usize,
        data: &[u8; FLASH_PAGE_SIZE],
    ) -> Result<(), librekey_core::error::StorageError> {
        self.flash
            .blocking_write(store_offset(offset), data)
            .map_err(|_| librekey_core::error::StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), librekey_core::error::StorageError> {
        let off = store_offset(offset);
        self.flash
            .blocking_erase(off, off + FLASH_PAGE_SIZE as u32)
            .map_err(|_| librekey_core::error::StorageError::Io)
    }
}

/// Random byte source for the authenticator.
///
/// The CH32V203 has no hardware TRNG. We seed a SHA-256 DRBG with the chip's
/// factory-programmed 96-bit UID plus boot-time jitter supplied by the
/// firmware (ADC noise on a floating pin + cycle-counter samples) and the
/// `extra` bytes. Every call to [`Entropy::fill`] can mix in fresh jitter.
pub struct Entropy {
    drbg: Drbg,
}

impl Entropy {
    pub fn new(boot_jitter: &[u8]) -> Self {
        let uid = hal::signature::unique_id();
        let flash = (crate::store::FLASH_BYTES as u32).to_le_bytes();
        let seed = fold_drbg_seed(
            &[b"librekey-ch32v203-entropy-v1", &uid, &flash],
            boot_jitter,
        );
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

/// Name of the detected chip, e.g. `"CH32V203C8T6"`.
pub fn chip_name() -> &'static str {
    hal::signature::chip_id().name()
}

/// Reported flash size in KiB (from the e-signature area).
pub fn flash_size_kb() -> u16 {
    hal::signature::flash_size_kb()
}

/// USB device identity and HID descriptors for the passkey authenticator.
pub mod usb {
    pub use librekey_core::usb::{MAX_POWER_MA, VID};

    pub const PID: u16 = 0x0002;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (CH32V203)";
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &librekey_core::usb::HID_REPORT_DESCRIPTOR;
}
