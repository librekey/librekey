//! **LibreKey Raspberry Pi Pico board** — the board abstraction for the
//! RP2040-based Pico (non-wireless).
//!
//! Composition (see `librekey_board`):
//!
//! * **chip** — `librekey-rp` (Cortex-M0+, 2 MiB QSPI flash, no hardware TRNG);
//! * **storage** — `FlashStore<HwFlash>`: the last 12 KiB of the 2 MiB flash,
//!   one 4 KiB erase sector each (bank 0 at `0x1F_D000`, bank 1 at
//!   `0x1F_E000`, hot region at `0x1F_F000` in flash offsets);
//! * **peripherals** — confirm button on GPIO15 (external button to GND,
//!   internal pull-up, active low); status LED on GPIO25 (active high, the
//!   on-board LED); no display/keypad/fingerprint, so the board uses
//!   [`ButtonPlatform`] (host-side `clientPIN`, button confirms touch prompts).
//!
//! The RP2040 has no hardware TRNG: `Entropy` is seeded from the external
//! flash's 64-bit unique ID, JEDEC ID and boot-time timing jitter.
//!
//! USB (pins D+/D- dedicated on RP2040) stays with the firmware's transport.

#![no_std]

use librekey_board::{
    BoardInfo, ChipInfo, DisplayKind, PeripheralsInfo, StorageInfo, StorageKind, Transports,
};
use librekey_rp::{CHIP_NAME, FLASH_BYTES, STORE_BYTES};

/// Human-readable board name reported by [`Board::info`].
pub const BOARD_NAME: &str = "LibreKey RP2040 Pico";

/// Static description of the Raspberry Pi Pico board.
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
    use embassy_rp::flash::Flash;
    use embassy_rp::gpio::{Input, Level, Output, Pull};
    use embassy_rp::peripherals::{FLASH, PIN_15, PIN_25};
    use embassy_rp::Peri;
    use embassy_time::Instant;

    use librekey_board::{
        Board, BoardInfo, ButtonPlatform, Buttons, Led, NoFingerprint, RandomSource,
    };
    use librekey_rp::{Entropy, FlashStore, HwFlash};

    use crate::BOARD_INFO;

    /// Every chip peripheral consumed by the RP2040 Pico board.
    ///
    /// The firmware moves these out of `embassy_rp::init()`'s `Peripherals`;
    /// USB (`USB` peripheral) stays with the firmware's transport layer.
    pub struct Rp2040PicoPins<'d> {
        pub flash: Peri<'d, FLASH>,
        /// Confirm button: GPIO15, external button to GND, pull-up, active low.
        pub confirm: Peri<'d, PIN_15>,
        /// Status LED: GPIO25 (on-board LED), active high.
        pub led: Peri<'d, PIN_25>,
    }

    /// Gather boot-time entropy from timer/loop timing jitter. RP2040 has no
    /// hardware TRNG, so jitter plus the flash UID/JEDEC ID seeds the DRBG.
    fn gather_boot_jitter(out: &mut [u8]) {
        let mut acc: u64 = 0xD1B5_4A32_D192_ED03;
        for (i, slot) in out.iter_mut().enumerate() {
            let mut mix: u64 = 0;
            for k in 0..8u64 {
                let t = Instant::now().as_ticks();
                let mut z = k.wrapping_mul(37).wrapping_add(i as u64 * 13 + 5);
                let iters = (i as u64 * 11 + k * 5 + 1) % 53;
                for _ in 0..iters {
                    z = z.wrapping_mul(6364136223846793005).wrapping_add(t);
                    core::hint::black_box(z);
                }
                mix ^= t.rotate_left((k * 9) as u32 % 64) ^ z;
            }
            acc = acc.wrapping_mul(6364136223846793005).wrapping_add(mix);
            *slot = (acc >> 32) as u8;
        }
    }

    /// Board entropy source: newtype wrapper around the chip's `Entropy` so
    /// the board crate can implement [`RandomSource`].
    pub struct BoardEntropy(Entropy);

    impl BoardEntropy {
        pub fn new(uid: &[u8], jedec_id: u32, jitter: &[u8]) -> Self {
            Self(Entropy::new(uid, jedec_id, jitter))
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

    /// Confirm button on GPIO15 (active low, internal pull-up).
    pub struct PicoButton<'d> {
        pin: Input<'d>,
    }

    impl<'d> PicoButton<'d> {
        pub fn new(pin: Peri<'d, PIN_15>) -> Self {
            Self { pin: Input::new(pin, Pull::Up) }
        }
    }

    impl Buttons for PicoButton<'_> {
        fn confirm(&mut self) -> bool {
            self.pin.is_low()
        }

        fn cancel(&mut self) -> bool {
            false
        }
    }

    /// Status LED on GPIO25 (on-board LED, active high).
    pub struct PicoLed<'d> {
        pin: Output<'d>,
    }

    impl<'d> PicoLed<'d> {
        pub fn new(pin: Peri<'d, PIN_25>) -> Self {
            // Start with the LED off (pin low).
            Self { pin: Output::new(pin, Level::Low) }
        }
    }

    impl Led for PicoLed<'_> {
        fn set(&mut self, on: bool) {
            if on {
                self.pin.set_high();
            } else {
                self.pin.set_low();
            }
        }
    }

    /// Concrete board: credential store, button platform and status LED.
    pub struct Rp2040PicoBoard<'d> {
        storage: FlashStore<HwFlash<'d>>,
        platform: ButtonPlatform<BoardEntropy, PicoButton<'d>, NoFingerprint>,
        led: PicoLed<'d>,
    }

    /// What the firmware loop needs after board bring-up.
    pub struct BoardParts<'d> {
        pub storage: FlashStore<HwFlash<'d>>,
        pub platform: ButtonPlatform<BoardEntropy, PicoButton<'d>, NoFingerprint>,
        pub led: PicoLed<'d>,
    }

    impl<'d> Rp2040PicoBoard<'d> {
        /// Wire the board from its chip pins: read the QSPI flash unique/JEDEC
        /// ID, sample boot jitter, open the flash store in the top 12 KiB.
        pub fn new(pins: Rp2040PicoPins<'d>) -> Self {
            let mut flash = Flash::new_blocking(pins.flash);
            let mut uid = [0u8; 8];
            let _ = flash.blocking_unique_id(&mut uid);
            let jedec_id = flash.blocking_jedec_id().unwrap_or(0);

            let mut jitter = [0u8; 32];
            gather_boot_jitter(&mut jitter);

            let storage = FlashStore::new(HwFlash::new(flash));
            let platform = ButtonPlatform::new(
                BoardEntropy::new(&uid, jedec_id, &jitter),
                PicoButton::new(pins.confirm),
                NoFingerprint,
            );
            let led = PicoLed::new(pins.led);
            Self { storage, platform, led }
        }

        /// Consume the board into the store, platform and LED that the
        /// firmware loop drives.
        pub fn into_parts(self) -> BoardParts<'d> {
            BoardParts { storage: self.storage, platform: self.platform, led: self.led }
        }
    }

    impl<'d> Board for Rp2040PicoBoard<'d> {
        type Storage = FlashStore<HwFlash<'d>>;
        type Platform = ButtonPlatform<BoardEntropy, PicoButton<'d>, NoFingerprint>;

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
    BoardParts, BoardEntropy, PicoButton, PicoLed, Rp2040PicoBoard, Rp2040PicoPins,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_info_describes_rp2040_pico() {
        assert_eq!(BOARD_INFO.chip.name, "RP2040");
        assert!(!BOARD_INFO.chip.hardware_rng);
        assert_eq!(BOARD_INFO.chip.flash_bytes, 2 * 1024 * 1024);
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