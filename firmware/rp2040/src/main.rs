//! LibreKey passkey authenticator firmware for the RP2040 (Cortex-M0+).
//!
//! Architecture (same core as CH32V203 / ESP32-C3 / STM32F411, ARM + RP USB):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-rp` — chip layer: QSPI flash store driver (top 12 KiB of the
//!   2 MiB flash, one 4 KiB erase sector per bank), UID/JEDEC/jitter-seeded
//!   DRBG entropy and USB identity.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-rp2040-pico` — the Raspberry Pi Pico board: flash
//!   credential store, entropy, GPIO15 confirm button platform and GPIO25 LED.
//! * This crate only adds the transport: USB device HID (CTAPHID) and a
//!   5 ms/event loop driving `Router`.
//!
//! The board is headless (no keypad/OLED), so the host collects the PIN via
//! `clientPIN` (`uv_mode = false`) and the button confirms touch prompts.
//! Note: the RP2040 has no hardware TRNG; see `librekey-rp::hw::Entropy`.

#![no_std]
#![no_main]

use cortex_m_rt as _;
use embassy_executor::Spawner;
use librekey_board::Led;
use librekey_board_rp2040_pico::{
    BoardParts, Rp2040PicoBoard, Rp2040PicoPins, board_confirm_pin, board_flash_pin, board_led_pin,
};
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_rp::hw::usb as usb_ident;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

embassy_rp::bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => embassy_rp::usb::InterruptHandler<embassy_rp::peripherals::USB>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    // --- board: QSPI flash store (last 12 KiB) + entropy + button + LED ---
    let board = Rp2040PicoBoard::new(Rp2040PicoPins {
        flash: board_flash_pin!(p),
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
    });
    let BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB device HID (CTAPHID) via the shared transport -----------------
    let driver = embassy_rp::usb::Driver::new(p.USB, Irqs);
    let identity = UsbIdentity {
        vid: usb_ident::VID,
        pid: usb_ident::PID,
        manufacturer: usb_ident::MANUFACTURER,
        product: usb_ident::PRODUCT,
        max_power_ma: usb_ident::MAX_POWER_MA,
    };
    let mut buffers = TransportBuffers::new();

    run_ctaphid(
        driver,
        identity,
        &mut buffers,
        &mut router,
        |router, now| {
            // LED: lit while waiting for the user (touch) or on WINK.
            led.set(router.engine().activity(now) != Activity::Idle);
        },
    )
    .await;
}
