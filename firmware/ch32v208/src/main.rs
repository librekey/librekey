//! LibreKey passkey authenticator firmware for the WCH CH32V208.
//!
//! Architecture (same core as CH32V203 / STM32F411 / RP2350):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-ch32v208` — chip layer: flash store driver (top 7.5 KiB,
//!   compact CH32 geometry), UID + jitter seeded DRBG entropy and USB
//!   identity.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-ch32v208-devkit` — the reference board: flash
//!   credential store, confirm button (PA0) platform and status LED (PC13).
//! * This crate only adds the transport: USB FS HID (FIDO usage page 0xF1D0,
//!   D+ = PA12, D- = PA11) and a 5 ms/event loop driving `Router`.
//!
//! The board is headless (no keypad/OLED), so the host collects the PIN via
//! `clientPIN` (`uv_mode = false`) and the button confirms touch prompts.
//! The CH32V208's BLE radio is not driven: the WCH BLE stack is not
//! available to this no_std Rust firmware, so BLE transport is USB-only.

#![no_std]
#![no_main]

use ch32_hal as hal;
use ch32_hal::bind_interrupts;
use ch32_hal::usbd::Driver;
use embassy_executor::Spawner;
use librekey_board::Led;
use librekey_board_ch32v208_devkit::{
    Ch32v208DevkitBoard, Ch32v208DevkitPins, board_confirm_pin, board_flash_pin, board_led_pin,
};
use librekey_ch32v208::hw::usb as usb_ident;
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    USB_LP_CAN1_RX0 => hal::usbd::InterruptHandler<hal::peripherals::USBD>;
});

#[embassy_executor::main(entry = "qingke_rt::entry")]
async fn main(_spawner: Spawner) {
    let mut cfg = hal::Config::default();
    // 96 MHz from the internal HSI keeps flash access below its write/erase
    // limit; USB gets 48 MHz from PLL/2.
    cfg.rcc = hal::rcc::Config::SYSCLK_FREQ_96MHZ_HSI;
    let p = hal::init(cfg);

    // --- board: UID+jitter entropy + flash store + button + LED ------------
    // The board owns FLASH, PA0 and PC13; USB (USBD, PA11/PA12) stays with
    // the transport below.
    let board = Ch32v208DevkitBoard::new(Ch32v208DevkitPins {
        flash: board_flash_pin!(p),
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
    });
    let librekey_board_ch32v208_devkit::BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB HID (CTAPHID) via the shared transport ------------------------
    let driver = Driver::new(p.USBD, Irqs, p.PA12, p.PA11);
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
