//! CH32V203 hardware bindings (riscv32 builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `ch32-hal`'s flash driver; the store lives in the last 8 KiB of flash.
//! * [`Entropy`] seeds a SHA-256 DRBG from the chip's 96-bit unique ID plus
//!   caller-supplied jitter (the CH32V203 has no hardware TRNG).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use ch32_hal as hal;
use hal::flash::{Blocking, Flash};
use librekey_core::crypto::{Drbg, sha256};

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
        let mut seed_input = [0u8; 64];
        let mut n = 0;
        let tag = b"librekey-ch32v203-entropy-v1";
        seed_input[..tag.len()].copy_from_slice(tag);
        n += tag.len();
        seed_input[n..n + uid.len()].copy_from_slice(&uid);
        n += uid.len();
        seed_input[n..n + 4].copy_from_slice(&(crate::store::FLASH_BYTES as u32).to_le_bytes());
        n += 4;
        // Fold boot jitter with SHA-256 if it is longer than the seed buffer.
        let digest = {
            let mut buf = [0u8; 96];
            let mut len = 0;
            buf[..n].copy_from_slice(&seed_input[..n]);
            len += n;
            let take = core::cmp::min(boot_jitter.len(), buf.len() - len);
            buf[len..len + take].copy_from_slice(&boot_jitter[..take]);
            len += take;
            let mut folded = sha256(&buf[..len]);
            let mut off = take;
            while off < boot_jitter.len() {
                let chunk = core::cmp::min(32, boot_jitter.len() - off);
                let mut h_in = [0u8; 64];
                h_in[..32].copy_from_slice(&folded);
                h_in[32..32 + chunk].copy_from_slice(&boot_jitter[off..off + chunk]);
                folded = sha256(&h_in[..32 + chunk]);
                off += chunk;
            }
            folded
        };
        Self {
            drbg: Drbg::from_seed(&digest),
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
    /// pid.codes open-source VID. The PID below is a development placeholder
    /// and must be registered before distributing hardware.
    pub const VID: u16 = 0x1209;
    pub const PID: u16 = 0x0002;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (CH32V203)";
    pub const MAX_POWER_MA: u16 = 100;

    /// HID report descriptor for CTAPHID: FIDO usage page 0xF1D0, application
    /// usage 0x01, 64-byte input and 64-byte output reports, no report IDs.
    pub const HID_REPORT_DESCRIPTOR: &[u8] = &[
        0x06, 0xD0, 0xF1, // Usage Page (FIDO Alliance 0xF1D0)
        0x09, 0x01, // Usage (CTAPHID 0x01)
        0xA1, 0x01, // Collection (Application)
        0x09, 0x20, //   Usage (Input Report Data 0x20)
        0x15, 0x00, //   Logical Minimum (0)
        0x26, 0xFF, 0x00, //   Logical Maximum (255)
        0x75, 0x08, //   Report Size (8 bits)
        0x95, 0x40, //   Report Count (64)
        0x81, 0x02, //   Input (Data, Var, Abs)
        0x09, 0x21, //   Usage (Output Report Data 0x21)
        0x15, 0x00, //   Logical Minimum (0)
        0x26, 0xFF, 0x00, //   Logical Maximum (255)
        0x75, 0x08, //   Report Size (8 bits)
        0x95, 0x40, //   Report Count (64)
        0x91, 0x02, //   Output (Data, Var, Abs)
        0xC0, // End Collection
    ];
}
