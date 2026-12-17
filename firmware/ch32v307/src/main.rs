//! LibreKey passkey authenticator firmware for the WCH CH32V307.
//!
//! Architecture (same core as CH32V203 / STM32F411 / RP2350):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-ch32v307` — chip layer: flash store driver (top 20 KiB of
//!   USR_1, shared geometry with large-blob banks), hardware TRNG entropy
//!   and USB identity.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-ch32v307-devkit` — the reference board: flash
//!   credential store, hardware TRNG, confirm button (PA0) platform and
//!   status LED (PE11).
//! * This crate only adds the transport: USB FS OTG HID (FIDO usage page
//!   0xF1D0, D+ = PA12, D- = PA11) and a 5 ms/event loop driving `Router`.
//!
//! The board is headless (no keypad/OLED), so the host collects the PIN via
//! `clientPIN` (`uv_mode = false`) and the button confirms touch prompts.
//! The CH32V307 has a hardware TRNG (`librekey-ch32v307::hw::Entropy`).

#![no_std]
#![no_main]

use ch32_hal as hal;
use ch32_hal::bind_interrupts;
use ch32_hal::otg_fs::Driver;
use ch32_hal::usb::EndpointDataBuffer64;
use embassy_executor::Spawner;
use librekey_board::Led;
use librekey_board_ch32v307_devkit::{
    Ch32v307DevkitBoard, Ch32v307DevkitPins, board_confirm_pin, board_flash_pin, board_led_pin,
};
use librekey_ch32v307::hw::usb as usb_ident;
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    OTG_FS => hal::otg_fs::InterruptHandler<hal::peripherals::OTG_FS>;
});

#[embassy_executor::main(entry = "qingke_rt::entry")]
async fn main(_spawner: Spawner) {
    let mut cfg = hal::Config::default();
    // 96 MHz from the internal HSI; USB gets 48 MHz from PLL/2.
    cfg.rcc = hal::rcc::Config::SYSCLK_FREQ_96MHZ_HSI;
    let p = hal::init(cfg);

    // --- board: hardware TRNG + flash store + button + LED -----------------
    // The board owns FLASH, RNG, PA0 and PE11; USB (OTG_FS, PA11/PA12) stays
    // with the transport below.
    let board = Ch32v307DevkitBoard::new(Ch32v307DevkitPins {
        flash: board_flash_pin!(p),
        rng: p.RNG,
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
    });
    let librekey_board_ch32v307_devkit::BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB FS OTG HID (CTAPHID) via the shared transport ----------------
    // EP0 + HID IN + HID OUT, 64-byte packets each.
    let mut ep_buffer = [
        EndpointDataBuffer64::default(),
        EndpointDataBuffer64::default(),
        EndpointDataBuffer64::default(),
    ];
    let driver = Driver::new(p.OTG_FS, p.PA12, p.PA11, &mut ep_buffer);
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
