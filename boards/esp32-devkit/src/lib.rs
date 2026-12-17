//! **LibreKey ESP32 RISC-V devkit board** — one board abstraction for the
//! Espressif ESP32-C2 / C3 / C5 / C6 / C61 / H2 devkits (selected by chip
//! feature, default `esp32c3`).
//!
//! Composition (see `librekey_board`):
//!
//! * **chip** — `librekey-esp32` (hardware RNG, native BLE controller +
//!   `trouble-host` backend, chip name per feature);
//! * **storage** — `FlashStore<HwFlash>` in a dedicated 16 KiB `storage`
//!   partition (`PartitionType::Custom { raw_type: 0x40, raw_subtype: 0x00 }`);
//! * **peripherals** — BOOT button per chip mapped to the single confirm
//!   button; a serial console for logs and Passkey Entry input: USB
//!   Serial/JTAG on C3/C5/C6/C61/H2, UART0 on C2 (which has no USB
//!   Serial/JTAG); no display/keypad/LED/fingerprint.
//!
//! | Feature | Chip | Console (TX/RX or D+/D−) | BOOT | Flash (reference devkit) |
//! | --- | --- | --- | --- | --- |
//! | `esp32c2` | ESP32-C2 | UART0 TX GPIO20 / RX GPIO19 | GPIO9 | 4 MiB |
//! | `esp32c3` | ESP32-C3 | USB Serial/JTAG D+ GPIO19 / D− GPIO18 | GPIO9 | 4 MiB |
//! | `esp32c5` | ESP32-C5 | USB Serial/JTAG D+ GPIO14 / D− GPIO13 | GPIO28 | 4 MiB |
//! | `esp32c6` | ESP32-C6 | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | 8 MiB |
//! | `esp32c61` | ESP32-C61 | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | 4 MiB |
//! | `esp32h2` | ESP32-H2 | USB Serial/JTAG D+ GPIO27 / D− GPIO26 | GPIO9 | 4 MiB |
//!
//! [`Esp32DevkitBoard::new`] takes the `esp_hal::peripherals::Peripherals`
//! struct, creates the flash driver, reads the partition table, locates the
//! storage partition and builds the [`ButtonPlatform`] (BOOT = confirm, idle
//! press = open discovery window) and console. It returns the remaining
//! `BT` and `TIMG0` peripherals the firmware needs for the BLE controller and
//! the RTOS timer, so the firmware is completely chip-independent.

#![no_std]

use librekey_board::{
    BoardInfo, ChipInfo, DisplayKind, PeripheralsInfo, StorageInfo, StorageKind, Transports,
};
use librekey_esp32::CHIP_NAME;
use librekey_esp32::store::STORE_BYTES;

/// Human-readable board name reported by [`Board::info`].
#[cfg(feature = "esp32c2")]
pub const BOARD_NAME: &str = "LibreKey ESP32-C2 devkit";
#[cfg(feature = "esp32c3")]
pub const BOARD_NAME: &str = "LibreKey ESP32-C3 devkit";
#[cfg(feature = "esp32c5")]
pub const BOARD_NAME: &str = "LibreKey ESP32-C5 devkit";
#[cfg(feature = "esp32c6")]
pub const BOARD_NAME: &str = "LibreKey ESP32-C6 devkit";
#[cfg(feature = "esp32c61")]
pub const BOARD_NAME: &str = "LibreKey ESP32-C61 devkit";
#[cfg(feature = "esp32h2")]
pub const BOARD_NAME: &str = "LibreKey ESP32-H2 devkit";

/// Reference devkit flash size (bytes) for the selected chip.
#[cfg(feature = "esp32c2")]
pub const FLASH_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "esp32c3")]
pub const FLASH_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "esp32c5")]
pub const FLASH_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "esp32c6")]
pub const FLASH_BYTES: usize = 8 * 1024 * 1024;
#[cfg(feature = "esp32c61")]
pub const FLASH_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "esp32h2")]
pub const FLASH_BYTES: usize = 4 * 1024 * 1024;

/// Boot/confirm button GPIO name for the selected chip (for banners/docs).
#[cfg(feature = "esp32c5")]
pub const BOOT_GPIO_NAME: &str = "GPIO28";
#[cfg(not(feature = "esp32c5"))]
pub const BOOT_GPIO_NAME: &str = "GPIO9";

/// Boot banner written to the console once the device loop starts.
#[cfg(feature = "esp32c2")]
pub const READY_BANNER: &[u8] =
    b"\r\nLibreKey ESP32-C2 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.\r\n";
#[cfg(feature = "esp32c3")]
pub const READY_BANNER: &[u8] =
    b"\r\nLibreKey ESP32-C3 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.\r\n";
#[cfg(feature = "esp32c5")]
pub const READY_BANNER: &[u8] =
    b"\r\nLibreKey ESP32-C5 ready. Press BOOT (GPIO28) to open the 60 s BLE discovery window.\r\n";
#[cfg(feature = "esp32c6")]
pub const READY_BANNER: &[u8] =
    b"\r\nLibreKey ESP32-C6 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.\r\n";
#[cfg(feature = "esp32c61")]
pub const READY_BANNER: &[u8] =
    b"\r\nLibreKey ESP32-C61 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.\r\n";
#[cfg(feature = "esp32h2")]
pub const READY_BANNER: &[u8] =
    b"\r\nLibreKey ESP32-H2 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.\r\n";

/// Static description of the selected ESP32 devkit board.
pub const BOARD_INFO: BoardInfo = BoardInfo {
    name: BOARD_NAME,
    chip: ChipInfo { name: CHIP_NAME, hardware_rng: true, flash_bytes: FLASH_BYTES },
    transports: Transports { usb_hid: false, ble: true },
    peripherals: PeripheralsInfo {
        display: DisplayKind::None,
        keypad: false,
        buttons: true,
        led: cfg!(feature = "esp32c3"),
        fingerprint: false,
        console: true,
    },
    storage: StorageInfo { kind: StorageKind::InternalFlash, capacity: STORE_BYTES },
};

/// Errors from [`Esp32DevkitBoard::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardInitError {
    /// The flash driver could not be initialised.
    Flash,
    /// The partition table could not be read from flash.
    PartitionTable,
    /// No `storage` partition (type 0x40, subtype 0x00) in the partition table.
    MissingStorage,
    /// The `storage` partition is smaller than [`STORE_BYTES`].
    StorageTooSmall,
    /// The `storage` partition could not be mapped as a flash region.
    StorageRegion,
    /// The serial console could not be initialised.
    Console,
}

#[cfg(target_arch = "riscv32")]
mod board {
    use core::cell::RefCell;
    use esp_hal::Async;
    use esp_hal::Blocking;
    use esp_hal::flash::Flash;
    use esp_hal::gpio::{Input, InputConfig, InputPin, Pull};
    #[cfg(feature = "esp32c3")]
    use esp_hal::gpio::{Level, Output, OutputConfig, OutputPin};
    use esp_hal::peripherals::Peripherals;
    use embassy_futures::select::{select, Either};
    use embassy_time::{Duration, Instant, Timer};
    use static_cell::StaticCell;

    use esp_bootloader_esp_idf::partitions::{
        FlashRegion, PartitionType, read_partition_table,
    };

    use librekey_board::{
        Board, BoardInfo, ButtonPlatform, Buttons, NoFingerprint, RandomSource,
    };
    use librekey_esp32::hw::{Entropy, HwFlash};
    use librekey_esp32::store::{
        BOND_OFFSET, FlashStore, SECTOR_SIZE, STORE_BYTES,
    };

    use crate::{BOARD_INFO, BoardInitError};

    /// Scratch buffer for reading the ESP-IDF partition table at boot.
    static PARTITION_TABLE_BUF: StaticCell<[u8; 0xC00]> = StaticCell::new();
    /// Flash driver kept in static storage so the store's `FlashRegion` can be
    /// `'static` (the credential store lives for the whole program).
    static FLASH: StaticCell<Flash<'static, Blocking>> = StaticCell::new();
    /// One `FlashRegion` for the `storage` partition, shared by the credential
    /// store (first 12 KiB) and the BLE bond log (last 4 KiB) through
    /// separate [`HwFlash`] base-offset views.
    static SHARED_REGION: StaticCell<RefCell<FlashRegion<'static, 'static>>> =
        StaticCell::new();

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

    /// BOOT button (active low, internal pull-up); pin depends on the chip.
    pub struct BootButton<'d> {
        pin: Input<'d>,
    }

    impl<'d> BootButton<'d> {
        pub fn new(pin: impl InputPin + 'd) -> Self {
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

    /// How long a single console write may wait for the USB Serial/JTAG host.
    /// The board may have no USB host at all (e.g. LuatOS CORE-ESP32-C3 uses
    /// an external CH343 bridge on UART0), so USB output is best-effort.
    #[cfg(not(feature = "esp32c2"))]
    const USB_WRITE_TIMEOUT: Duration = Duration::from_millis(50);

    /// Result of waiting for one byte on the console.
    enum ConsoleRead {
        Byte(u8),
        Timeout,
        Closed,
    }

    /// Serial console: async log output and 6-digit Passkey Entry input for
    /// BLE pairing (`KeyboardOnly` I/O capability).
    ///
    /// ESP32-C2 has no USB Serial/JTAG and uses UART0 (GPIO20/19). ESP32-C3
    /// drives **both** USB Serial/JTAG (D+ GPIO19 / D- GPIO18) and UART0
    /// (TX GPIO21 / RX GPIO20): the stock devkit uses USB, while the LuatOS
    /// CORE-ESP32-C3 classic board routes a CH343 bridge to GPIO21/20.
    /// C5/C6/C61/H2 use USB Serial/JTAG only.
    pub struct Console<'d> {
        #[cfg(not(feature = "esp32c2"))]
        usb: esp_hal::usb::usb_serial_jtag::UsbSerialJtag<'d, Async>,
        #[cfg(any(feature = "esp32c2", feature = "esp32c3"))]
        uart: esp_hal::uart::Uart<'d, Async>,
    }

    impl<'d> Console<'d> {
        #[cfg(not(feature = "esp32c2"))]
        fn new_usb(
            usb: esp_hal::peripherals::USB_DEVICE<'d>,
            dp: impl esp_hal::usb::usb_serial_jtag::UsbSerialJtagPin + 'd,
            dm: impl esp_hal::usb::usb_serial_jtag::UsbSerialJtagPin + 'd,
        ) -> Result<esp_hal::usb::usb_serial_jtag::UsbSerialJtag<'d, Async>, BoardInitError> {
            use esp_hal::usb::usb_serial_jtag::Config as SerialConfig;
            let usb = esp_hal::usb::usb_serial_jtag::UsbSerialJtag::new(
                usb,
                dp,
                dm,
                SerialConfig::default(),
            )
            .map_err(|_| BoardInitError::Console)?
            .into_async();
            Ok(usb)
        }

        #[cfg(any(feature = "esp32c2", feature = "esp32c3"))]
        fn new_uart(
            uart: esp_hal::peripherals::UART0<'d>,
            tx: impl esp_hal::gpio::OutputPin + 'd,
            rx: impl esp_hal::gpio::InputPin + 'd,
        ) -> Result<esp_hal::uart::Uart<'d, Async>, BoardInitError> {
            use esp_hal::uart::{Config as UartConfig, Uart};
            let uart = Uart::new(uart, UartConfig::default())
                .map_err(|_| BoardInitError::Console)?
                .with_tx(tx)
                .with_rx(rx)
                .into_async();
            Ok(uart)
        }

        #[cfg(feature = "esp32c2")]
        fn new(
            uart: esp_hal::peripherals::UART0<'d>,
            tx: esp_hal::peripherals::GPIO20<'d>,
            rx: esp_hal::peripherals::GPIO19<'d>,
        ) -> Result<Self, BoardInitError> {
            Ok(Self { uart: Self::new_uart(uart, tx, rx)? })
        }

        #[cfg(feature = "esp32c3")]
        fn new(
            usb: esp_hal::peripherals::USB_DEVICE<'d>,
            dp: esp_hal::peripherals::GPIO19<'d>,
            dm: esp_hal::peripherals::GPIO18<'d>,
            uart: esp_hal::peripherals::UART0<'d>,
            tx: esp_hal::peripherals::GPIO21<'d>,
            rx: esp_hal::peripherals::GPIO20<'d>,
        ) -> Result<Self, BoardInitError> {
            Ok(Self {
                usb: Self::new_usb(usb, dp, dm)?,
                uart: Self::new_uart(uart, tx, rx)?,
            })
        }

        #[cfg(not(any(feature = "esp32c2", feature = "esp32c3")))]
        fn new(
            usb: esp_hal::peripherals::USB_DEVICE<'d>,
            dp: impl esp_hal::usb::usb_serial_jtag::UsbSerialJtagPin + 'd,
            dm: impl esp_hal::usb::usb_serial_jtag::UsbSerialJtagPin + 'd,
        ) -> Result<Self, BoardInitError> {
            Ok(Self { usb: Self::new_usb(usb, dp, dm)? })
        }

        /// Best-effort write to a USB Serial/JTAG console: sends every byte
        /// and flushes (short lines stay in the 64-byte FIFO otherwise), but
        /// never blocks the device loop for more than [`USB_WRITE_TIMEOUT`]
        /// when no USB host is attached.
        #[cfg(not(feature = "esp32c2"))]
        async fn write_usb(usb: &mut esp_hal::usb::usb_serial_jtag::UsbSerialJtag<'d, Async>, msg: &[u8]) {
            let send = async {
                let mut offset = 0;
                while offset < msg.len() {
                    match usb.write_async(&msg[offset..]).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => offset += n,
                    }
                }
                let _ = usb.flush_async().await;
            };
            let _ = select(Timer::after(USB_WRITE_TIMEOUT), send).await;
        }

        /// Write raw bytes to every console transport on this board. UART0
        /// goes first so a board without a USB host (LuatOS) logs immediately.
        pub async fn write(&mut self, msg: &[u8]) {
            #[cfg(any(feature = "esp32c2", feature = "esp32c3"))]
            let _ = self.uart.write_async(msg).await;
            #[cfg(not(feature = "esp32c2"))]
            Self::write_usb(&mut self.usb, msg).await;
        }

        /// Wait for one input byte from any console transport until `deadline`.
        async fn read_byte(&mut self, deadline: Instant) -> ConsoleRead {
            let now = Instant::now();
            if now >= deadline {
                return ConsoleRead::Timeout;
            }
            let timeout = Timer::after(deadline - now);

            #[cfg(feature = "esp32c3")]
            {
                let mut usb_byte = [0u8; 1];
                let mut uart_byte = [0u8; 1];
                let usb = &mut self.usb;
                let uart = &mut self.uart;
                match select(
                    select(
                        usb.read_async(&mut usb_byte),
                        uart.read_async(&mut uart_byte),
                    ),
                    timeout,
                )
                .await
                {
                    Either::First(Either::First(Ok(1))) => ConsoleRead::Byte(usb_byte[0]),
                    Either::First(Either::Second(Ok(1))) => ConsoleRead::Byte(uart_byte[0]),
                    Either::First(_) => ConsoleRead::Closed,
                    Either::Second(_) => ConsoleRead::Timeout,
                }
            }
            #[cfg(feature = "esp32c2")]
            {
                let mut byte = [0u8; 1];
                match select(timeout, self.uart.read_async(&mut byte)).await {
                    Either::Second(Ok(1)) => ConsoleRead::Byte(byte[0]),
                    Either::Second(_) => ConsoleRead::Closed,
                    Either::First(_) => ConsoleRead::Timeout,
                }
            }
            #[cfg(not(any(feature = "esp32c2", feature = "esp32c3")))]
            {
                let mut byte = [0u8; 1];
                match select(timeout, self.usb.read_async(&mut byte)).await {
                    Either::Second(Ok(1)) => ConsoleRead::Byte(byte[0]),
                    Either::Second(_) => ConsoleRead::Closed,
                    Either::First(_) => ConsoleRead::Timeout,
                }
            }
        }

        /// Ask the user to type the 6-digit Passkey Entry code on the serial
        /// console. Returns `None` on timeout (30 s) or if the console input
        /// stops.
        pub async fn prompt_passkey(&mut self) -> Option<u32> {
            self.write(b"\r\nLibreKey: enter 6-digit pairing passkey: ").await;
            let mut digits: u32 = 0;
            let mut count = 0u8;
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                match self.read_byte(deadline).await {
                    ConsoleRead::Byte(byte) => match byte {
                        b'0'..=b'9' if count < 6 => {
                            digits = digits * 10 + (byte - b'0') as u32;
                            count += 1;
                            self.write(&[byte]).await;
                        }
                        b'\r' | b'\n' => {
                            if count == 6 {
                                self.write(b"\r\n").await;
                                return Some(digits);
                            }
                            // Incomplete entry: restart on the next digit.
                            digits = 0;
                            count = 0;
                            self.write(b"\r\nLibreKey: enter 6 digits: ").await;
                        }
                        0x7f | 0x08 => {
                            // Backspace
                            digits /= 10;
                            count = count.saturating_sub(1);
                            self.write(b"\x08 \x08").await;
                        }
                        _ => {}
                    },
                    ConsoleRead::Timeout => {
                        self.write(b"\r\nLibreKey: passkey entry timed out\r\n").await;
                        return None;
                    }
                    ConsoleRead::Closed => {
                        self.write(b"\r\nLibreKey: passkey entry cancelled\r\n").await;
                        return None;
                    }
                }
            }
        }
    }

    /// Status LEDs of the LuatOS CORE-ESP32-C3 board: D4 = GPIO12 and
    /// D5 = GPIO13, both active high (lit when driven high). Other chip
    /// variants have no board LED and compile to no-ops.
    pub struct StatusLeds<'d> {
        #[cfg(feature = "esp32c3")]
        d4: Output<'d>,
        #[cfg(feature = "esp32c3")]
        d5: Output<'d>,
        #[cfg(not(feature = "esp32c3"))]
        _marker: core::marker::PhantomData<&'d ()>,
    }

    impl<'d> StatusLeds<'d> {
        #[cfg(feature = "esp32c3")]
        pub fn new(d4: impl OutputPin + 'd, d5: impl OutputPin + 'd) -> Self {
            Self {
                d4: Output::new(d4, Level::Low, OutputConfig::default()),
                d5: Output::new(d5, Level::Low, OutputConfig::default()),
            }
        }

        #[cfg(not(feature = "esp32c3"))]
        pub fn new() -> Self {
            Self { _marker: core::marker::PhantomData }
        }

        /// Set D4 (heartbeat) and D5 (BLE status) on/off.
        pub fn set(&mut self, d4: bool, d5: bool) {
            #[cfg(feature = "esp32c3")]
            {
                self.d4.set_level(if d4 { Level::High } else { Level::Low });
                self.d5.set_level(if d5 { Level::High } else { Level::Low });
            }
            #[cfg(not(feature = "esp32c3"))]
            {
                let _ = (d4, d5);
            }
        }
    }

    /// Peripherals the firmware still needs after board bring-up.
    pub struct BoardHandles {
        pub bt: esp_hal::peripherals::BT<'static>,
        pub timg0: esp_hal::peripherals::TIMG0<'static>,
    }

    /// Credential store type used by the ESP32 devkit board.
    pub type Esp32Storage = FlashStore<HwFlash>;
    /// Platform type used by the ESP32 devkit board.
    pub type Esp32Platform<'d> = ButtonPlatform<BoardEntropy, BootButton<'d>, NoFingerprint>;
    /// Console type used by the ESP32 devkit board.
    pub type Esp32Console<'d> = Console<'d>;
    /// Status LED type (D4/D5 on C3 LuatOS boards, no-op elsewhere).
    pub type Esp32Leds<'d> = StatusLeds<'d>;

    /// Concrete board: credential store, BOOT-button platform and console.
    pub struct Esp32DevkitBoard<'d> {
        storage: Esp32Storage,
        platform: Esp32Platform<'d>,
        console: Console<'d>,
        leds: StatusLeds<'d>,
        bond_flash: HwFlash,
    }

    /// What the firmware loop needs after board bring-up.
    pub struct BoardParts<'d> {
        pub storage: Esp32Storage,
        pub platform: Esp32Platform<'d>,
        pub console: Console<'d>,
        /// D4/D5 status LEDs (C3 LuatOS board; no-op on other chips).
        pub leds: StatusLeds<'d>,
        /// Flash view of the 4 KiB BLE bond sector (spare tail of `storage`).
        pub bond_flash: HwFlash,
    }

    impl<'d> Esp32DevkitBoard<'d> {
        /// Bring up the board from the HAL peripherals: initialise flash, locate
        /// the `storage` partition, build the flash store, BOOT button platform
        /// and serial console. Returns the remaining BLE/timer peripherals.
        pub fn new(peripherals: Peripherals) -> Result<(Self, BoardHandles), BoardInitError> {
            let flash = Flash::new(peripherals.FLASH, Default::default())
                .map_err(|_| BoardInitError::Flash)?;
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
            if region.capacity() < STORE_BYTES + SECTOR_SIZE {
                return Err(BoardInitError::StorageTooSmall);
            }
            let shared: &'static RefCell<FlashRegion<'static, 'static>> =
                SHARED_REGION.init(RefCell::new(region));
            let storage = FlashStore::new(HwFlash::new(shared, 0));
            let bond_flash = HwFlash::new(shared, BOND_OFFSET);

            // --- per-chip console + BOOT pin ---------------------------------
            #[cfg(feature = "esp32c2")]
            let (console, boot_pin) = {
                let console = Console::new(peripherals.UART0, peripherals.GPIO20, peripherals.GPIO19)?;
                (console, peripherals.GPIO9)
            };
            #[cfg(feature = "esp32c3")]
            let (console, boot_pin) = {
                let console = Console::new(
                    peripherals.USB_DEVICE,
                    peripherals.GPIO19,
                    peripherals.GPIO18,
                    peripherals.UART0,
                    peripherals.GPIO21,
                    peripherals.GPIO20,
                )?;
                (console, peripherals.GPIO9)
            };
            #[cfg(feature = "esp32c5")]
            let (console, boot_pin) = {
                let console = Console::new(peripherals.USB_DEVICE, peripherals.GPIO14, peripherals.GPIO13)?;
                (console, peripherals.GPIO28)
            };
            #[cfg(feature = "esp32c6")]
            let (console, boot_pin) = {
                let console = Console::new(peripherals.USB_DEVICE, peripherals.GPIO13, peripherals.GPIO12)?;
                (console, peripherals.GPIO9)
            };
            #[cfg(feature = "esp32c61")]
            let (console, boot_pin) = {
                let console = Console::new(peripherals.USB_DEVICE, peripherals.GPIO13, peripherals.GPIO12)?;
                (console, peripherals.GPIO9)
            };
            #[cfg(feature = "esp32h2")]
            let (console, boot_pin) = {
                let console = Console::new(peripherals.USB_DEVICE, peripherals.GPIO27, peripherals.GPIO26)?;
                (console, peripherals.GPIO9)
            };

            #[cfg(feature = "esp32c3")]
            let leds = StatusLeds::new(peripherals.GPIO12, peripherals.GPIO13);
            #[cfg(not(feature = "esp32c3"))]
            let leds = StatusLeds::new();

            let platform = ButtonPlatform::new(BoardEntropy::new(), BootButton::new(boot_pin), NoFingerprint)
                .with_transports(librekey_core::platform::TRANSPORT_BLE);
            let handles = BoardHandles { bt: peripherals.BT, timg0: peripherals.TIMG0 };
            Ok((Self { storage, platform, console, leds, bond_flash }, handles))
        }
    }

    impl<'d> Board for Esp32DevkitBoard<'d> {
        type Storage = Esp32Storage;
        type Platform = Esp32Platform<'d>;

        fn info(&self) -> &'static BoardInfo {
            &BOARD_INFO
        }

        fn into_router(self) -> (Self::Storage, Self::Platform) {
            (self.storage, self.platform)
        }
    }

    impl<'d> Esp32DevkitBoard<'d> {
        /// Consume the board into the store, platform and console that the
        /// firmware loop drives.
        pub fn into_parts(self) -> BoardParts<'d> {
            BoardParts {
                storage: self.storage,
                platform: self.platform,
                console: self.console,
                leds: self.leds,
                bond_flash: self.bond_flash,
            }
        }
    }
}

#[cfg(target_arch = "riscv32")]
pub use board::{
    BoardHandles, BoardParts, BootButton, Console, Esp32Console, Esp32DevkitBoard, Esp32Leds,
    Esp32Platform, Esp32Storage, StatusLeds,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_info_describes_esp32_devkit() {
        assert_eq!(BOARD_INFO.chip.name, CHIP_NAME);
        assert!(BOARD_INFO.chip.hardware_rng);
        assert!(!BOARD_INFO.transports.usb_hid);
        assert!(BOARD_INFO.transports.ble);
        assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::None);
        assert!(!BOARD_INFO.peripherals.keypad);
        assert!(BOARD_INFO.peripherals.buttons);
        assert_eq!(BOARD_INFO.peripherals.led, cfg!(feature = "esp32c3"));
        assert!(BOARD_INFO.peripherals.console);
        assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
        assert_eq!(BOARD_INFO.storage.capacity, 12 * 1024);
    }
}
