//! RP2040 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-rp`'s QSPI flash driver. Each 4 KiB bank is one erase sector.
//! * [`Entropy`] seeds a SHA-256 DRBG from the external flash unique ID,
//!   JEDEC ID and boot jitter (RP2040 has no hardware TRNG).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use librekey_core::crypto::{Drbg, fold_drbg_seed};

use crate::store::{FLASH_BYTES, SECTOR_SIZE, STORE_OFFSET};

/// Hardware flash access backed by `embassy-rp`'s QSPI flash driver.
pub type HwFlash<'d> = librekey_rp_common::HwFlash<'d, FLASH_BYTES, STORE_OFFSET, SECTOR_SIZE>;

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
