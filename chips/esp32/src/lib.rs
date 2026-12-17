//! Espressif ESP32 RISC-V family support for LibreKey.
//!
//! Covers the BLE-capable 32-bit RISC-V ESP32 chips with one chip layer:
//!
//! | Feature | Chip | Core | SRAM | Console | Boot | BLE |
//! | --- | --- | --- | --- | --- | --- | --- |
//! | `esp32c2` | ESP32-C2 (ESP8684) | RV32IMC | 272 KiB | UART0 | GPIO9 | 5.0 |
//! | `esp32c3` | ESP32-C3 | RV32IMC | 400 KiB | USB Serial/JTAG | GPIO9 | 5.0 |
//! | `esp32c5` | ESP32-C5 | RV32IMAC | 400 KiB | USB Serial/JTAG | GPIO28 | 5.0 |
//! | `esp32c6` | ESP32-C6 | RV32IMAC | 512 KiB | USB Serial/JTAG | GPIO9 | 5.3 |
//! | `esp32c61` | ESP32-C61 | RV32IMAC | 400 KiB | USB Serial/JTAG | GPIO9 | 5.0 |
//! | `esp32h2` | ESP32-H2 | RV32IMAC | 320 KiB | USB Serial/JTAG | GPIO9 | 5.0 |
//!
//! Enable exactly one chip feature (default: `esp32c3`). The host transport is
//! **BLE** on every variant: the FIDO CTAP2 GATT service is served by the
//! native backend in [`ble`] (`esp-radio`'s BLE controller + `trouble-host`).
//! None of the RISC-V parts has USB-OTG, so USB is only a Serial/JTAG or UART
//! console for logs and pairing codes.
//!
//! Layout mirrors `librekey-ch32v203`:
//! * [`store`] — credentials snapshot in a dedicated 16 KiB `storage` partition
//!   (same two-bank `librekey-store` format as CH32V203);
//! * [`hw`] — flash/RNG glue (`HwFlash`, `Entropy`);
//! * [`ble`] — FIDO BLE GATT server + `NativeBle: BleBackend` bridging the
//!   async `trouble-host` stack to the synchronous `Router` loop.

#![no_std]

pub mod store;

#[cfg(target_arch = "riscv32")]
pub mod ble;
#[cfg(target_arch = "riscv32")]
pub mod hw;

/// Human-readable chip name (reported in `BoardInfo`).
#[cfg(feature = "esp32c2")]
pub const CHIP_NAME: &str = "ESP32-C2";
#[cfg(feature = "esp32c3")]
pub const CHIP_NAME: &str = "ESP32-C3";
#[cfg(feature = "esp32c5")]
pub const CHIP_NAME: &str = "ESP32-C5";
#[cfg(feature = "esp32c6")]
pub const CHIP_NAME: &str = "ESP32-C6";
#[cfg(feature = "esp32c61")]
pub const CHIP_NAME: &str = "ESP32-C61";
#[cfg(feature = "esp32h2")]
pub const CHIP_NAME: &str = "ESP32-H2";

/// Compile-time guard: exactly one ESP32 chip feature must be enabled.
const _: () = {
    let enabled = 0
        + cfg!(feature = "esp32c2") as u8
        + cfg!(feature = "esp32c3") as u8
        + cfg!(feature = "esp32c5") as u8
        + cfg!(feature = "esp32c6") as u8
        + cfg!(feature = "esp32c61") as u8
        + cfg!(feature = "esp32h2") as u8;
    assert!(
        enabled == 1,
        "enable exactly one ESP32 chip feature (esp32c2/esp32c3/esp32c5/esp32c6/esp32c61/esp32h2)"
    );
};
