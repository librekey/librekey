//! LibreKey passkey authenticator firmware for the STM32F411 (Cortex-M4F).
//!
//! Architecture (same core as CH32V203 / ESP32-C3, ARM + USB OTG FS):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-stm32f4` — chip layer: flash store driver (bank 0 in sector 6,
//!   bank 1 in sector 7), hardware TRNG entropy and USB identity.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-stm32f411-blackpill` — the STM32F411CEU6 "Black Pill"
//!   board: flash credential store, TRNG-backed entropy, KEY button (PA0)
//!   platform and status LED (PC13).
//! * This crate only adds the transport: USB OTG FS HID (D- = PA11,
//!   D+ = PA12, internal FS PHY) and a 5 ms/event loop driving `Router`.
//!
//! The board is headless (no keypad/OLED), so the host collects the PIN via
//! `clientPIN` (`uv_mode = false`) and KEY confirms touch prompts.

#![no_std]
#![no_main]

use cortex_m_rt as _;
use embassy_executor::Spawner;
use embassy_stm32::bind_interrupts;
use embassy_stm32::peripherals::USB_OTG_FS;
use embassy_stm32::rcc::{Pll, PllMul, PllPDiv, PllPreDiv, PllQDiv, PllSource, Sysclk};
use embassy_stm32::usb;
use librekey_board::Led;
use librekey_board_stm32f411_blackpill::{
    Stm32f411BlackPillBoard, Stm32f411BlackPillPins, board_confirm_pin, board_flash_pin,
    board_led_pin,
};
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_stm32f4::hw::usb as usb_ident;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    OTG_FS => usb::InterruptHandler<USB_OTG_FS>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let mut cfg = embassy_stm32::Config::default();
    // HSI 16 MHz -> /8 = 2 MHz PLL input -> *192 = 384 MHz VCO:
    //   /P (8) = 48 MHz SYSCLK, /Q (8) = 48 MHz USB OTG FS clock.
    cfg.rcc.hsi = true;
    cfg.rcc.pll_src = PllSource::HSI;
    cfg.rcc.pll = Some(Pll {
        prediv: PllPreDiv::DIV8,
        mul: PllMul::MUL192,
        divp: Some(PllPDiv::DIV8),
        divq: Some(PllQDiv::DIV8),
        divr: None,
    });
    cfg.rcc.sys = Sysclk::PLL1_P;
    let p = embassy_stm32::init(cfg);

    // --- board: flash store (sectors 6/7) + entropy + KEY button + LED -----
    let board = Stm32f411BlackPillBoard::new(Stm32f411BlackPillPins {
        flash: board_flash_pin!(p),
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
    });
    let librekey_board_stm32f411_blackpill::BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB OTG FS HID (CTAPHID) via the shared transport -----------------
    let mut ep_out_buffer = [0u8; 256];
    let driver = usb::Driver::new_fs(
        p.USB_OTG_FS,
        Irqs,
        p.PA12,
        p.PA11,
        &mut ep_out_buffer,
        usb::Config::default(),
    );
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
