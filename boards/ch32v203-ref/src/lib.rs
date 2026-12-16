//! **LibreKey CH32V203 reference board** — the board abstraction for the
//! WCH CH32V203RBT6 reference design.
//!
//! Composition (see `librekey_board`):
//!
//! * **chip** — `librekey-ch32v203` (SHA-256 DRBG entropy seeded from UID +
//!   ADC noise/timing jitter; 128 KiB internal flash, store at the top);
//! * **storage** — `FlashStore<HwFlash>` in the top 16 KiB of flash;
//! * **peripherals** — 4x3 keypad (PC0..PC3 × PC4..PC6), SSD1306 128x64 OLED
//!   over I2C1 remap (PB8/PB9), confirm/cancel buttons (PA0/PA2), status LED
//!   (PC13), no fingerprint sensor (`NoFingerprint`).
//!
//! [`Ch32v203RefBoard::new`] consumes the board pins, samples boot jitter on
//! the floating ADC pin PA1, and returns a board whose [`Board::into_router`]
//! split yields the credential store and the [`KeypadOledPlatform`] (with
//! `set_time`/`present` driven by the firmware loop). The firmware main only
//! adds the USB HID transport.

#![no_std]

use librekey_board::{
    BoardInfo, ChipInfo, DisplayKind, PeripheralsInfo, StorageInfo, StorageKind, Transports,
};
use librekey_ch32v203::{CHIP_NAME, STORE_BYTES};

/// Human-readable board name reported by [`Board::info`].
pub const BOARD_NAME: &str = "LibreKey CH32V203 reference board";

/// Static description of the CH32V203 reference board.
pub const BOARD_INFO: BoardInfo = BoardInfo {
    name: BOARD_NAME,
    chip: ChipInfo {
        name: CHIP_NAME,
        hardware_rng: false,
        flash_bytes: librekey_ch32v203::store::FLASH_BYTES,
    },
    transports: Transports { usb_hid: true, ble: false },
    peripherals: PeripheralsInfo {
        display: DisplayKind::Mono128x64,
        keypad: true,
        buttons: true,
        led: true,
        fingerprint: false,
        console: false,
    },
    storage: StorageInfo { kind: StorageKind::InternalFlash, capacity: STORE_BYTES },
};

/// Monotonic millisecond timebase from `embassy-time`.
#[cfg(target_arch = "riscv32")]
pub fn now_ms() -> u64 {
    embassy_time::Instant::now().as_millis()
}

#[cfg(target_arch = "riscv32")]
mod peripherals;
#[cfg(target_arch = "riscv32")]
pub use peripherals::{ButtonsHw, KeypadHw, Ssd1306, StatusLed};

#[cfg(target_arch = "riscv32")]
mod board {
    use ch32_hal as hal;
    use hal::adc::{Adc, Pga, SampleTime};
    use hal::flash::Flash;
    use hal::peripherals::{
        ADC1, FLASH, I2C1, PA0, PA1, PA2, PB8, PB9, PC0, PC1, PC2, PC3, PC4, PC5, PC6, PC13,
    };
    use hal::Peri;
    use embassy_time::Instant;

    use librekey_board::{
        Board, BoardInfo, KeypadOledPlatform, NoFingerprint, RandomSource,
    };
    use librekey_ch32v203::{Entropy, FlashStore, HwFlash};

    use crate::peripherals::{ButtonsHw, KeypadHw, Ssd1306, StatusLed};
    use crate::BOARD_INFO;

    /// Every chip peripheral consumed by the CH32V203 reference board.
    ///
    /// The firmware moves these out of `hal::init()`'s `Peripherals`; USB
    /// (USBD, PA11/PA12) stays with the firmware's transport layer.
    pub struct Ch32v203RefPins<'d> {
        pub flash: Peri<'d, FLASH>,
        /// ADC1 + floating PA1 used for boot-time entropy noise.
        pub adc: Peri<'d, ADC1>,
        pub noise: Peri<'d, PA1>,
        /// Keypad rows PC0..PC3, columns PC4..PC6.
        pub keypad: (
            Peri<'d, PC0>,
            Peri<'d, PC1>,
            Peri<'d, PC2>,
            Peri<'d, PC3>,
            Peri<'d, PC4>,
            Peri<'d, PC5>,
            Peri<'d, PC6>,
        ),
        pub confirm: Peri<'d, PA0>,
        pub cancel: Peri<'d, PA2>,
        /// I2C1, SCL (PB8), SDA (PB9) for the SSD1306 OLED.
        pub oled: (Peri<'d, I2C1>, Peri<'d, PB8>, Peri<'d, PB9>),
        pub led: Peri<'d, PC13>,
    }

    /// Board entropy source: newtype wrapper around the chip's `Entropy`
    /// DRBG so the board crate can implement [`RandomSource`] for it.
    pub struct BoardEntropy(Entropy);

    impl BoardEntropy {
        pub fn new(seed: &[u8]) -> Self {
            Self(Entropy::new(seed))
        }

        pub fn fill(&mut self, out: &mut [u8]) {
            self.0.fill(out);
        }
    }

    impl RandomSource for BoardEntropy {
        fn fill_random(&mut self, out: &mut [u8]) {
            self.fill(out);
        }
    }

    /// Gather boot-time entropy from ADC noise on a floating pin (PA1) and
    /// timer/loop timing jitter. The CH32V203 has no hardware TRNG, so the
    /// UID plus this jitter seed the SHA-256 DRBG in `Entropy`.
    fn gather_boot_jitter(
        adc1: Peri<'_, ADC1>,
        mut noise_pin: Peri<'_, PA1>,
        out: &mut [u8],
    ) {
        let mut adc = Adc::new(adc1, Default::default());
        let mut acc: u64 = 0x9E37_79B9_7F4A_7C15;
        for (i, slot) in out.iter_mut().enumerate() {
            let mut mix: u64 = 0;
            for k in 0..8u64 {
                let v = adc.convert(&mut noise_pin, SampleTime::CYCLES239_5, Pga::X1) as u64;
                let t = Instant::now().as_ticks();
                // Vary the amount of work so the timer sampling point drifts.
                let mut z = k.wrapping_mul(31).wrapping_add(i as u64 * 17 + 3);
                let iters = (i as u64 * 7 + k * 3 + 1) % 61;
                for _ in 0..iters {
                    z = z.wrapping_mul(6364136223846793005).wrapping_add(v);
                    core::hint::black_box(z);
                }
                mix ^= v.rotate_left((k * 7) as u32 % 64)
                    ^ t.rotate_left((k * 13 + 5) as u32 % 64)
                    ^ z;
            }
            acc = acc.wrapping_mul(6364136223846793005).wrapping_add(mix);
            *slot = (acc >> 32) as u8;
        }
    }

    /// Concrete board: credential store + full keypad/OLED/LED platform.
    pub struct Ch32v203RefBoard<'d> {
        storage: FlashStore<HwFlash<'d>>,
        platform: KeypadOledPlatform<
            BoardEntropy,
            ButtonsHw<'d>,
            KeypadHw<'d>,
            Ssd1306<'d>,
            StatusLed<'d>,
            NoFingerprint,
        >,
    }

    impl<'d> Ch32v203RefBoard<'d> {
        /// Wire the board from its chip pins: sample boot jitter, open the
        /// flash store at the top of flash, build keypad/buttons/OLED/LED and
        /// the board platform.
        pub fn new(pins: Ch32v203RefPins<'d>) -> Self {
            let mut jitter = [0u8; 32];
            gather_boot_jitter(pins.adc, pins.noise, &mut jitter);

            let storage = FlashStore::new(HwFlash::new(Flash::new_blocking(pins.flash)));

            let (row0, row1, row2, row3, col0, col1, col2) = pins.keypad;
            let keypad = KeypadHw::new(row0, row1, row2, row3, col0, col1, col2);
            let buttons = ButtonsHw::new(pins.confirm, pins.cancel);
            let (i2c, scl, sda) = pins.oled;
            let display = Ssd1306::new(i2c, scl, sda);
            let led = StatusLed::new(pins.led);

            let platform = KeypadOledPlatform::new(
                BoardEntropy::new(&jitter),
                buttons,
                keypad,
                display,
                led,
                NoFingerprint,
            );

            Self { storage, platform }
        }
    }

    impl<'d> Board for Ch32v203RefBoard<'d> {
        type Storage = FlashStore<HwFlash<'d>>;
        type Platform = KeypadOledPlatform<
            BoardEntropy,
            ButtonsHw<'d>,
            KeypadHw<'d>,
            Ssd1306<'d>,
            StatusLed<'d>,
            NoFingerprint,
        >;

        fn info(&self) -> &'static BoardInfo {
            &BOARD_INFO
        }

        fn into_router(self) -> (Self::Storage, Self::Platform) {
            (self.storage, self.platform)
        }
    }
}

#[cfg(target_arch = "riscv32")]
pub use board::{Ch32v203RefBoard, Ch32v203RefPins};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_info_describes_ch32v203_reference_board() {
        assert_eq!(BOARD_INFO.chip.name, "CH32V203");
        assert!(!BOARD_INFO.chip.hardware_rng);
        assert!(BOARD_INFO.chip.flash_bytes >= 128 * 1024);
        assert!(BOARD_INFO.transports.usb_hid);
        assert!(!BOARD_INFO.transports.ble);
        assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::Mono128x64);
        assert!(BOARD_INFO.peripherals.keypad);
        assert!(BOARD_INFO.peripherals.buttons);
        assert!(BOARD_INFO.peripherals.led);
        assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
        assert_eq!(BOARD_INFO.storage.capacity, 16 * 1024);
    }
}
