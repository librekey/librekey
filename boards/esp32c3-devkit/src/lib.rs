//! **LibreKey ESP32-C3 devkit board** — the board abstraction for the
//! ESP32-C3 devkit reference design.
//!
//! Composition (see `librekey_board`):
//!
//! * **chip** — `librekey-esp32c3` (hardware RNG, native BLE controller +
//!   `trouble-host` backend);
//! * **storage** — `FlashStore<HwFlash>` in a dedicated 16 KiB `storage`
//!   partition (`PartitionType::Custom { raw_type: 0x40, raw_subtype: 0x00 }`);
//! * **peripherals** — BOOT button on GPIO9 (active low, pull-up) mapped to
//!   the single confirm button; USB Serial/JTAG console on GPIO19/GPIO18 for
//!   logs and Passkey Entry input; no display/keypad/LED/fingerprint.
//!
//! [`Esp32c3DevkitBoard::new`] reads the partition table, locates the storage
//! partition and builds a [`ButtonPlatform`] (BOOT = confirm, idle press =
//! open discovery window). The firmware keeps the native BLE backend and the
//! `BleSecurityPolicy` loop on top of the returned storage/platform/console.

#![no_std]

use librekey_board::{
    BoardInfo, ChipInfo, DisplayKind, PeripheralsInfo, StorageInfo, StorageKind, Transports,
};
use librekey_esp32c3::CHIP_NAME;
use librekey_esp32c3::store::STORE_BYTES;

/// Human-readable board name reported by [`Board::info`].
pub const BOARD_NAME: &str = "LibreKey ESP32-C3 devkit";

/// Static description of the ESP32-C3 devkit board.
pub const BOARD_INFO: BoardInfo = BoardInfo {
    name: BOARD_NAME,
    chip: ChipInfo { name: CHIP_NAME, hardware_rng: true, flash_bytes: 4 * 1024 * 1024 },
    transports: Transports { usb_hid: false, ble: true },
    peripherals: PeripheralsInfo {
        display: DisplayKind::None,
        keypad: false,
        buttons: true,
        led: false,
        fingerprint: false,
        console: true,
    },
    storage: StorageInfo { kind: StorageKind::InternalFlash, capacity: STORE_BYTES },
};

/// Errors from [`Esp32c3DevkitBoard::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardInitError {
    /// The partition table could not be read from flash.
    PartitionTable,
    /// No `storage` partition (type 0x40, subtype 0x00) in the partition table.
    MissingStorage,
    /// The `storage` partition is smaller than [`STORE_BYTES`].
    StorageTooSmall,
    /// The `storage` partition could not be mapped as a flash region.
    StorageRegion,
    /// The USB Serial/JTAG console could not be initialised.
    Console,
}

#[cfg(target_arch = "riscv32")]
mod board {
    use esp_hal::Blocking;
    use esp_hal::Async;
    use esp_hal::flash::Flash;
    use esp_hal::gpio::{Input, InputConfig, Pull};
    use esp_hal::peripherals::{GPIO9, GPIO18, GPIO19, USB_DEVICE};
    use esp_hal::usb::usb_serial_jtag::{Config as SerialConfig, UsbSerialJtag};
    use embassy_futures::select::{select, Either};
    use embassy_time::{Duration, Instant, Timer};
    use static_cell::StaticCell;

    use esp_bootloader_esp_idf::partitions::{PartitionType, read_partition_table};

    use librekey_board::{
        Board, BoardInfo, ButtonPlatform, Buttons, NoFingerprint, RandomSource,
    };
    use librekey_esp32c3::hw::{Entropy, HwFlash};
    use librekey_esp32c3::store::{FlashStore, STORE_BYTES};

    use crate::{BOARD_INFO, BoardInitError};

    /// Scratch buffer for reading the ESP-IDF partition table at boot.
    static PARTITION_TABLE_BUF: StaticCell<[u8; 0xC00]> = StaticCell::new();
    /// Flash driver kept in static storage so the store's `FlashRegion` can be
    /// `'static` (the credential store lives for the whole program).
    static FLASH: StaticCell<Flash<'static, Blocking>> = StaticCell::new();

    /// Board entropy source: newtype wrapper around the chip's hardware RNG
    /// so the board crate can implement [`RandomSource`] for it.
    pub struct BoardEntropy(Entropy);

    impl BoardEntropy {
        pub fn new() -> Self {
            Self(Entropy::new())
        }

        pub fn fill(&mut self, out: &mut [u8]) {
            self.0.fill(out);
        }
    }

    impl Default for BoardEntropy {
        fn default() -> Self {
            Self::new()
        }
    }

    impl RandomSource for BoardEntropy {
        fn fill_random(&mut self, out: &mut [u8]) {
            self.fill(out);
        }
    }

    /// BOOT button on GPIO9 (active low, internal pull-up).
    pub struct BootButton<'d> {
        pin: Input<'d>,
    }

    impl<'d> BootButton<'d> {
        pub fn new(pin: esp_hal::peripherals::GPIO9<'d>) -> Self {
            Self { pin: Input::new(pin, InputConfig::default().with_pull(Pull::Up)) }
        }
    }

    impl Buttons for BootButton<'_> {
        fn confirm(&mut self) -> bool {
            self.pin.is_low()
        }

        fn cancel(&mut self) -> bool {
            false
        }
    }

    /// USB Serial/JTAG console: async log output and 6-digit Passkey Entry
    /// input for BLE pairing (`KeyboardOnly` I/O capability).
    pub struct Console<'d> {
        serial: UsbSerialJtag<'d, Async>,
    }

    impl<'d> Console<'d> {
        pub fn new(
            usb: USB_DEVICE<'d>,
            dp: GPIO19<'d>,
            dm: GPIO18<'d>,
        ) -> Result<Self, BoardInitError> {
            let serial = UsbSerialJtag::new(usb, dp, dm, SerialConfig::default())
                .map_err(|_| BoardInitError::Console)?
                .into_async();
            Ok(Self { serial })
        }

        /// Write raw bytes to the console (ignores a disconnected host).
        pub async fn write(&mut self, msg: &[u8]) {
            let _ = self.serial.write_async(msg).await;
        }

        /// Ask the user to type the 6-digit Passkey Entry code on the USB
        /// serial console. Returns `None` on timeout (30 s) or if the console
        /// input stops.
        pub async fn prompt_passkey(&mut self) -> Option<u32> {
            let serial = &mut self.serial;
            let _ = serial.write_async(b"\r\nLibreKey: enter 6-digit pairing passkey: ").await;
            let mut digits: u32 = 0;
            let mut count = 0u8;
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut byte = [0u8; 1];
            loop {
                let now = Instant::now();
                if now >= deadline {
                    let _ = serial
                        .write_async(b"\r\nLibreKey: passkey entry timed out\r\n")
                        .await;
                    return None;
                }
                match select(Timer::after(deadline - now), serial.read_async(&mut byte)).await {
                    Either::Second(Ok(1)) => match byte[0] {
                        b'0'..=b'9' if count < 6 => {
                            digits = digits * 10 + (byte[0] - b'0') as u32;
                            count += 1;
                            let _ = serial.write_async(&[byte[0]]).await;
                        }
                        b'\r' | b'\n' => {
                            if count == 6 {
                                let _ = serial.write_async(b"\r\n").await;
                                return Some(digits);
                            }
                            // Incomplete entry: restart on the next digit.
                            digits = 0;
                            count = 0;
                            let _ = serial.write_async(b"\r\nLibreKey: enter 6 digits: ").await;
                        }
                        0x7f | 0x08 => {
                            // Backspace
                            digits /= 10;
                            count = count.saturating_sub(1);
                            let _ = serial.write_async(b"\x08 \x08").await;
                        }
                        _ => {}
                    },
                    Either::Second(Ok(_)) => {}
                    _ => {
                        let _ = serial
                            .write_async(b"\r\nLibreKey: passkey entry cancelled\r\n")
                            .await;
                        return None;
                    }
                }
            }
        }
    }

    /// Concrete board: credential store, BOOT-button platform and console.
    pub struct Esp32c3DevkitBoard<'d> {
        storage: FlashStore<HwFlash<'static, 'static>>,
        platform: ButtonPlatform<BoardEntropy, BootButton<'d>, NoFingerprint>,
        console: Console<'d>,
    }

    /// What the firmware loop needs after board bring-up.
    pub struct BoardParts<'d> {
        pub storage: FlashStore<HwFlash<'static, 'static>>,
        pub platform: ButtonPlatform<BoardEntropy, BootButton<'d>, NoFingerprint>,
        pub console: Console<'d>,
    }

    impl<'d> Esp32c3DevkitBoard<'d> {
        /// Bring up the board: locate the `storage` partition, build the flash
        /// store, BOOT button platform and the USB Serial/JTAG console.
        pub fn new(
            flash: Flash<'static, Blocking>,
            usb: USB_DEVICE<'d>,
            dp: GPIO19<'d>,
            dm: GPIO18<'d>,
            boot: GPIO9<'d>,
        ) -> Result<Self, BoardInitError> {
            let flash: &'static mut Flash<'static, Blocking> = FLASH.init(flash);
            let pt_buf: &'static mut [u8] = PARTITION_TABLE_BUF.init([0u8; 0xC00]);
            let entry = {
                let table =
                    read_partition_table(flash, pt_buf).map_err(|_| BoardInitError::PartitionTable)?;
                table
                    .find_partition(PartitionType::Custom { raw_type: 0x40, raw_subtype: 0x00 })
                    .map_err(|_| BoardInitError::PartitionTable)?
                    .ok_or(BoardInitError::MissingStorage)?
            };
            let region = entry.as_flash_region(flash).map_err(|_| BoardInitError::StorageRegion)?;
            if region.capacity() < STORE_BYTES {
                return Err(BoardInitError::StorageTooSmall);
            }
            let storage = FlashStore::new(HwFlash::new(region));

            let platform = ButtonPlatform::new(BoardEntropy::new(), BootButton::new(boot), NoFingerprint);
            let console = Console::new(usb, dp, dm)?;
            Ok(Self { storage, platform, console })
        }
    }

    impl<'d> Board for Esp32c3DevkitBoard<'d> {
        type Storage = FlashStore<HwFlash<'static, 'static>>;
        type Platform = ButtonPlatform<BoardEntropy, BootButton<'d>, NoFingerprint>;

        fn info(&self) -> &'static BoardInfo {
            &BOARD_INFO
        }

        fn into_router(self) -> (Self::Storage, Self::Platform) {
            (self.storage, self.platform)
        }
    }

    impl<'d> Esp32c3DevkitBoard<'d> {
        /// Consume the board into the store, platform and console that the
        /// firmware loop drives.
        pub fn into_parts(self) -> BoardParts<'d> {
            BoardParts { storage: self.storage, platform: self.platform, console: self.console }
        }
    }
}

#[cfg(target_arch = "riscv32")]
pub use board::{BootButton, BoardParts, Console, Esp32c3DevkitBoard};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_info_describes_esp32c3_devkit() {
        assert_eq!(BOARD_INFO.chip.name, "ESP32-C3");
        assert!(BOARD_INFO.chip.hardware_rng);
        assert!(!BOARD_INFO.transports.usb_hid);
        assert!(BOARD_INFO.transports.ble);
        assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::None);
        assert!(!BOARD_INFO.peripherals.keypad);
        assert!(BOARD_INFO.peripherals.buttons);
        assert!(!BOARD_INFO.peripherals.led);
        assert!(BOARD_INFO.peripherals.console);
        assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
        assert_eq!(BOARD_INFO.storage.capacity, 16 * 1024);
    }
}
