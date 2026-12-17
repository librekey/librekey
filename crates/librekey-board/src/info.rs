//! Static description of what a board is made of: chip, storage, transports
//! and peripherals.
//!
//! Board crates expose one `const` [`BoardInfo`] so firmware, host tools and
//! the other board layers can reason about capabilities without depending on
//! concrete drivers.

/// MCU / SoC the board is built around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChipInfo {
    /// Human-readable chip family name, e.g. `"CH32V203"` or `"ESP32-C3"`.
    pub name: &'static str,
    /// Whether the chip has a hardware true RNG (otherwise entropy comes from
    /// a DRBG seeded from a unique ID and/or board noise).
    pub hardware_rng: bool,
    /// Internal flash size in bytes (`0` if not applicable).
    pub flash_bytes: usize,
}

/// Host-facing transports wired on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transports {
    /// USB HID CTAPHID (requires USB-OTG/USB device controller).
    pub usb_hid: bool,
    /// Bluetooth LE (FIDO CTAP2 over BLE GATT service).
    pub ble: bool,
    /// NFC (FIDO CTAP2 over ISO 14443-A / ISO 7816-4 APDUs, e.g. PN532).
    pub nfc: bool,
}

/// Panel type attached to the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayKind {
    None,
    /// 128x64 1-bit monochrome panel (SSD1306 OLED, ST7565-style LCD, ...);
    /// driven through the [`crate::peripherals::Display`] trait.
    Mono128x64,
}

/// Human-interface peripherals present on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeripheralsInfo {
    pub display: DisplayKind,
    /// 4x3 matrix keypad (`1-9 * 0 #`).
    pub keypad: bool,
    /// Physical confirm/cancel buttons.
    pub buttons: bool,
    /// Status LED.
    pub led: bool,
    /// Fingerprint sensor / biometric user-presence input.
    pub fingerprint: bool,
    /// Serial / USB-console debug + pairing input.
    pub console: bool,
}

/// Where the credential snapshot store lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    None,
    /// Two-bank snapshot store in the chip's internal flash (`librekey-store`).
    InternalFlash,
    /// Store on an external SPI/QSPI flash chip.
    ExternalFlash,
}

/// Static description of the credential store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageInfo {
    pub kind: StorageKind,
    /// Usable store capacity in bytes.
    pub capacity: usize,
}

/// Complete static description of a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardInfo {
    pub name: &'static str,
    pub chip: ChipInfo,
    pub transports: Transports,
    pub peripherals: PeripheralsInfo,
    pub storage: StorageInfo,
}
