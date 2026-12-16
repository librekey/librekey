//! ESP32-C3 chip support for LibreKey.
//!
//! The ESP32-C3 is a single-core RV32IMC MCU with 400 KiB SRAM, 4 MiB flash,
//! Wi-Fi 4 + Bluetooth LE 5.0 and a fixed-function USB Serial/JTAG controller
//! (no USB-OTG, so no USB HID). The host transport is therefore **BLE**: the
//! FIDO CTAP2 GATT service is served by the native backend in [`ble`]
//! (`esp-radio`'s BLE controller + `trouble-host`), and the same ESP32-C
//! family wording is shared with ESP32-C2/C6/C61 (only the chip feature and
//! pin map change).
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

/// Human-readable chip name (reported on the USB/BLE device info page).
pub const CHIP_NAME: &str = "ESP32-C3";
