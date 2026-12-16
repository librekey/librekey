//! RP2040 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-rp`'s QSPI flash driver. Each 4 KiB bank is one erase sector.
//! * [`Entropy`] seeds a SHA-256 DRBG from the external flash unique ID,
//!   JEDEC ID and boot jitter (RP2040 has no hardware TRNG).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use embassy_rp::flash::{Blocking, Flash};
use embassy_rp::peripherals::FLASH;

use librekey_core::crypto::{Drbg, sha256};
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

    fn program(
        &mut self,
        offset: usize,
        data: &[u8; FLASH_PAGE_SIZE],
    ) -> Result<(), StorageError> {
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
        let mut buf = [0u8; 128];
        let mut len = 0;
        let tag = b"librekey-rp2040-entropy-v1";
        buf[..tag.len()].copy_from_slice(tag);
        len += tag.len();
        let take_uid = core::cmp::min(uid.len(), 16);
        buf[len..len + take_uid].copy_from_slice(&uid[..take_uid]);
        len += take_uid;
        buf[len..len + 4].copy_from_slice(&jedec_id.to_le_bytes());
        len += 4;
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
        Self { drbg: Drbg::from_seed(&folded) }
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
    /// pid.codes open-source VID. The PID below is a development placeholder
    /// and must be registered before distributing hardware.
    pub const VID: u16 = 0x1209;
    pub const PID: u16 = 0x0003;
    pub const MANUFACTURER: &str = "LibreKey";
    pub const PRODUCT: &str = "LibreKey Passkey (RP2040)";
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