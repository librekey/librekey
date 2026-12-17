//! RP2350 hardware bindings (ARM builds only).
//!
//! * [`HwFlash`] connects the generic [`crate::store::FlashStore`] to
//!   `embassy-rp`'s QSPI flash driver. Each 4 KiB bank is one erase sector.
//! * [`Entropy`] reads the RP2350 hardware TRNG (no DRBG seeding needed).
//! * [`usb`] holds the USB identifiers and the FIDO HID report descriptor.

use embassy_rp::peripherals::TRNG;
use embassy_rp::trng::Trng;

use crate::store::{FLASH_BYTES, SECTOR_SIZE, STORE_OFFSET};

/// Hardware flash access backed by `embassy-rp`'s QSPI flash driver.
pub type HwFlash<'d> = librekey_rp_common::HwFlash<'d, FLASH_BYTES, STORE_OFFSET, SECTOR_SIZE>;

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
