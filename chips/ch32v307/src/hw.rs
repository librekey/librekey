//! CH32V307 hardware bindings (riscv32 builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `ch32-hal`'s flash driver; the store lives in the last 20 KiB of the
//!   zero-wait `USR_1` block.
//! * [`Entropy`] reads the CH32V307 hardware TRNG (with a UID-seeded DRBG
//!   fallback if the TRNG reports a persistent fault).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use ch32_hal as hal;
use hal::flash::{Blocking, Flash};
use hal::peripherals::RNG;
use hal::rng::Rng;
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

/// Random byte source for the authenticator, backed by the CH32V307 hardware
/// TRNG.
///
/// Each 32-bit TRNG word is expanded to 4 output bytes. If the TRNG reports
/// a seed or clock fault even after its built-in retry/reset path, the
/// remaining bytes come from a SHA-256 DRBG seeded from the factory UID and
/// flash size so the authenticator never hangs waiting on a broken noise
/// source.
pub struct Entropy<'d> {
    rng: Rng<'d, RNG>,
    fallback: Drbg,
}

impl<'d> Entropy<'d> {
    pub fn new(rng: Rng<'d, RNG>) -> Self {
        let uid = hal::signature::unique_id();
        let flash = (crate::store::FLASH_BYTES as u32).to_le_bytes();
        let seed = fold_drbg_seed(
            &[b"librekey-ch32v307-entropy-fallback-v1", &uid, &flash],
            &[],
        );
        Self {
            rng,
            fallback: Drbg::from_seed(&seed),
        }
    }

    fn next_word(&mut self) -> Option<u32> {
        for _ in 0..32 {
            match self.rng.blocking_next_u32() {
                Ok(word) => return Some(word),
                Err(_) => self.rng.recover_seed_error(),
            }
        }
        None
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        let mut offset = 0;
        while offset < out.len() {
            match self.next_word() {
                Some(word) => {
                    let bytes = word.to_le_bytes();
                    let n = core::cmp::min(4, out.len() - offset);
                    out[offset..offset + n].copy_from_slice(&bytes[..n]);
                    offset += n;
                }
                None => {
                    // Persistent hardware fault: fall back to the DRBG.
                    self.fallback.fill(&mut out[offset..]);
                    return;
                }
            }
        }
    }
}

/// Name of the detected chip, e.g. `"CH32V307VCT6"`.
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

    pub const PID: u16 = 0x0007;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (CH32V307)";
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &librekey_core::usb::HID_REPORT_DESCRIPTOR;
}
