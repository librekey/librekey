//! **LibreKey STM32F411 "Black Pill" board** — the board abstraction for the
//! common STM32F411CEU6 development module.
//!
//! Composition (see `librekey_board`):
//!
//! * **chip** — `librekey-stm32f4` (Cortex-M4F, UID + jitter seeded DRBG
//!   entropy, 512 KiB flash);
//! * **storage** — `FlashStore<HwFlash>`: bank 0 in flash sector 5
//!   (`0x0802_0000`), bank 1 in sector 6 (`0x0804_0000`) and the hot region
//!   in sector 7 (`0x0806_0000`), each 128 KiB sector holding one logical
//!   region at its start;
//! * **peripherals** — KEY button on PA0 (active high, internal pull-down)
//!   mapped to the single confirm button; status LED on PC13 (active low);
//!   no display/keypad/fingerprint, so the board uses [`ButtonPlatform`]
//!   (host-side `clientPIN`, press KEY to confirm touch prompts).
//!
//! The STM32F411 has no hardware TRNG: `Entropy` is seeded from the 96-bit
//! factory UID plus boot-time timing jitter gathered in [`board`].

#![no_std]

use librekey_board::{
    BoardInfo, ChipInfo, DisplayKind, PeripheralsInfo, StorageInfo, StorageKind, Transports,
};
use librekey_stm32f4::{CHIP_NAME, FLASH_BYTES, STORE_BYTES};

/// Human-readable board name reported by [`Board::info`].
pub const BOARD_NAME: &str = "LibreKey STM32F411 Black Pill";

/// Static description of the STM32F411 Black Pill board.
pub const BOARD_INFO: BoardInfo = BoardInfo {
    name: BOARD_NAME,
    chip: ChipInfo { name: CHIP_NAME, hardware_rng: false, flash_bytes: FLASH_BYTES },
    transports: Transports { usb_hid: true, ble: false },
    peripherals: PeripheralsInfo {
        display: DisplayKind::None,
        keypad: false,
        buttons: true,
        led: true,
        fingerprint: false,
        console: false,
    },
    storage: StorageInfo { kind: StorageKind::InternalFlash, capacity: STORE_BYTES },
};

/// Monotonic millisecond timebase from `embassy-time`.
#[cfg(target_arch = "arm")]
pub fn now_ms() -> u64 {
    embassy_time::Instant::now().as_millis()
}

#[cfg(target_arch = "arm")]
mod board {
    use embassy_stm32::flash::Flash;
    use embassy_stm32::gpio::{Input, Level, Output, Pull, Speed};
    use embassy_stm32::peripherals::{FLASH, PA0, PC13};
    use embassy_stm32::Peri;
    use embassy_time::Instant;

    use librekey_board::{
        Board, BoardInfo, ButtonPlatform, Buttons, Led, NoFingerprint, RandomSource,
    };
    use librekey_stm32f4::{Entropy, FlashStore, HwFlash};

    use crate::BOARD_INFO;

    /// Every chip peripheral consumed by the STM32F411 Black Pill board.
    ///
    /// The firmware moves these out of `embassy_stm32::init()`'s
    /// `Peripherals`; USB (USB_OTG_FS, PA11/PA12) stays with the firmware's
    /// transport layer.
    pub struct Stm32f411BlackPillPins<'d> {
        pub flash: Peri<'d, FLASH>,
        /// KEY button: PA0, active high, internal pull-down.
        pub confirm: Peri<'d, PA0>,
        /// Status LED: PC13, active low (0 = lit).
        pub led: Peri<'d, PC13>,
    }

    /// Gather boot-time entropy from timer/loop timing jitter. The STM32F411
    /// has no hardware TRNG, so this jitter plus the 96-bit UID seeds the
    /// SHA-256 DRBG in `Entropy`.
    fn gather_boot_jitter(out: &mut [u8]) {
        let mut acc: u64 = 0x9E37_79B9_7F4A_7C15;
        for (i, slot) in out.iter_mut().enumerate() {
            let mut mix: u64 = 0;
            for k in 0..8u64 {
                let t = Instant::now().as_ticks();
                // Vary the amount of work so the timer sampling point drifts.
                let mut z = k.wrapping_mul(31).wrapping_add(i as u64 * 17 + 3);
                let iters = (i as u64 * 7 + k * 3 + 1) % 61;
                for _ in 0..iters {
                    z = z.wrapping_mul(6364136223846793005).wrapping_add(t);
                    core::hint::black_box(z);
                }
                mix ^= t.rotate_left((k * 7) as u32 % 64) ^ z;
            }
            acc = acc.wrapping_mul(6364136223846793005).wrapping_add(mix);
            *slot = (acc >> 32) as u8;
        }
    }

    /// Board entropy source: newtype wrapper around the chip's `Entropy` so
    /// the board crate can implement [`RandomSource`].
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

    /// KEY button on PA0 (active high, internal pull-down).
    pub struct BlackPillButton<'d> {
        pin: Input<'d>,
    }

    impl<'d> BlackPillButton<'d> {
        pub fn new(pin: Peri<'d, PA0>) -> Self {
            Self { pin: Input::new(pin, Pull::Down) }
        }
    }

    impl Buttons for BlackPillButton<'_> {
        fn confirm(&mut self) -> bool {
            self.pin.is_high()
        }

        fn cancel(&mut self) -> bool {
            false
        }
    }

    /// Status LED on PC13 (active low: lit when the pin is driven low).
    pub struct BlackPillLed<'d> {
        pin: Output<'d>,
    }

    impl<'d> BlackPillLed<'d> {
        pub fn new(pin: Peri<'d, PC13>) -> Self {
            // Start with the LED off (pin high).
            Self { pin: Output::new(pin, Level::High, Speed::Low) }
        }
    }

    impl Led for BlackPillLed<'_> {
        fn set(&mut self, on: bool) {
            if on {
                self.pin.set_low();
            } else {
                self.pin.set_high();
            }
        }
    }

    /// Concrete board: credential store, KEY-button platform and status LED.
    pub struct Stm32f411BlackPillBoard<'d> {
        storage: FlashStore<HwFlash<'d>>,
        platform: ButtonPlatform<BoardEntropy, BlackPillButton<'d>, NoFingerprint>,
        led: BlackPillLed<'d>,
    }

    /// What the firmware loop needs after board bring-up.
    pub struct BoardParts<'d> {
        pub storage: FlashStore<HwFlash<'d>>,
        pub platform: ButtonPlatform<BoardEntropy, BlackPillButton<'d>, NoFingerprint>,
        pub led: BlackPillLed<'d>,
    }

    impl<'d> Stm32f411BlackPillBoard<'d> {
        /// Wire the board from its chip pins: sample boot jitter, open the
        /// flash store in sectors 6/7, build the UID-seeded entropy source,
        /// KEY button and PC13 LED.
        pub fn new(pins: Stm32f411BlackPillPins<'d>) -> Self {
            let mut jitter = [0u8; 32];
            gather_boot_jitter(&mut jitter);
            let storage = FlashStore::new(HwFlash::new(Flash::new_blocking(pins.flash)));
            let platform = ButtonPlatform::new(
                BoardEntropy::new(&jitter),
                BlackPillButton::new(pins.confirm),
                NoFingerprint,
            );
            let led = BlackPillLed::new(pins.led);
            Self { storage, platform, led }
        }

        /// Consume the board into the store, platform and LED that the
        /// firmware loop drives.
        pub fn into_parts(self) -> BoardParts<'d> {
            BoardParts { storage: self.storage, platform: self.platform, led: self.led }
        }
    }

    impl<'d> Board for Stm32f411BlackPillBoard<'d> {
        type Storage = FlashStore<HwFlash<'d>>;
        type Platform = ButtonPlatform<BoardEntropy, BlackPillButton<'d>, NoFingerprint>;

        fn info(&self) -> &'static BoardInfo {
            &BOARD_INFO
        }

        fn into_router(self) -> (Self::Storage, Self::Platform) {
            (self.storage, self.platform)
        }
    }
}

#[cfg(target_arch = "arm")]
pub use board::{
    BlackPillButton, BlackPillLed, BoardEntropy, BoardParts, Stm32f411BlackPillBoard,
    Stm32f411BlackPillPins,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_info_describes_stm32f411_blackpill() {
        assert_eq!(BOARD_INFO.chip.name, "STM32F411");
        assert!(!BOARD_INFO.chip.hardware_rng);
        assert_eq!(BOARD_INFO.chip.flash_bytes, 512 * 1024);
        assert!(BOARD_INFO.transports.usb_hid);
        assert!(!BOARD_INFO.transports.ble);
        assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::None);
        assert!(!BOARD_INFO.peripherals.keypad);
        assert!(BOARD_INFO.peripherals.buttons);
        assert!(BOARD_INFO.peripherals.led);
        assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
        assert_eq!(BOARD_INFO.storage.capacity, 12 * 1024);
    }
}