//! LibreKey passkey authenticator firmware for the Nordic nRF52840.
//!
//! Architecture (same core as CH32V203 / STM32F411 / RP2350):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-nrf52840` — chip layer: NVMC flash store driver (top 20 KiB
//!   of the 1 MiB internal flash, shared geometry with large-blob banks),
//!   hardware RNG entropy and USB identity.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-nrf52840-dongle` — the reference board: flash
//!   credential store, hardware RNG, confirm button (P1.06 / SW1) platform
//!   and status LED (P0.06 / LD1).
//! * This crate only adds the transport: USB FS HID (FIDO usage page 0xF1D0,
//!   dedicated D+/D- pins) via `embassy-nrf`'s USB driver, and a 5 ms/event
//!   loop driving `Router`.
//!
//! The board is headless (no keypad/OLED), so the host collects the PIN via
//! `clientPIN` (`uv_mode = false`) and the button confirms touch prompts.
//! The BLE radio is not driven yet (needs the SoftDevice Controller +
//! trouble-host); this firmware is USB-only.

#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_nrf::bind_interrupts;
use embassy_nrf::config::{Config, HfclkSource};
use embassy_nrf::usb::Driver;
use embassy_nrf::usb::vbus_detect::SoftwareVbusDetect;
use librekey_board::Led;
use librekey_board_nrf52840_dongle::{
    Nrf52840DongleBoard, Nrf52840DonglePins, board_confirm_pin, board_flash_pin, board_led_pin,
};
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_nrf52840::hw::usb as usb_ident;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    USBD => embassy_nrf::usb::InterruptHandler<embassy_nrf::peripherals::USBD>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    // The dongle has a 32 MHz crystal, which USB needs for an accurate
    // 48 MHz clock; LFCLK stays on the internal RC so no 32.768 kHz crystal
    // is required and the RTC1 time driver works on any nRF52840 board.
    let mut cfg = Config::default();
    cfg.hfclk_source = HfclkSource::ExternalXtal;
    let p = embassy_nrf::init(cfg);

    // --- board: hardware RNG + flash store + button + LED ------------------
    // The board owns NVMC, RNG, P1.06 and P0.06; USB (USBD) stays with the
    // transport below.
    let board = Nrf52840DongleBoard::new(Nrf52840DonglePins {
        nvmc: board_flash_pin!(p),
        rng: p.RNG,
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
    });
    let librekey_board_nrf52840_dongle::BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB FS HID (CTAPHID) via the shared transport ---------------------
    // Bus powered dongle: VBUS is always present, so no VBUS-detect wiring.
    let vbus = SoftwareVbusDetect::new(true, true);
    let driver = Driver::new(p.USBD, Irqs, &vbus);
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
