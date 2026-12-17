//! LibreKey passkey authenticator firmware for the WCH CH32V203.
//!
//! Architecture:
//!
//! * `librekey-core` implements CTAPHID + CTAP2 (getInfo, makeCredential,
//!   getAssertion, clientPIN 1/2, reset, credProtect). It is hardware agnostic.
//! * `librekey-ch32v203` — chip layer: flash store driver, entropy, USB
//!   identifiers.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-ch32v203-ref` — the CH32V203 reference board: flash
//!   credential store (top 7.5 KiB of flash), entropy seeded from ADC noise on
//!   PA1, 4x3 keypad (PC0..PC3 × PC4..PC6), confirm/cancel buttons (PA0/PA2),
//!   SSD1306 OLED on I2C1 (PB8/PB9) and status LED (PC13).
//! * This crate only adds the transport: USB HID (FIDO usage page 0xF1D0,
//!   D+ = PA12, D- = PA11) and a 5 ms/event loop driving `Router` (the
//!   router's `Platform` is the board platform, driven with `set_time` /
//!   `present`).
//!
//! The firmware enables the onboard PIN mode (`set_uv_mode(true)`) at boot,
//! so `uv:true` requests prompt on the OLED/keypad instead of the host.

#![no_std]
#![no_main]

use ch32_hal as hal;
use ch32_hal::bind_interrupts;
use ch32_hal::usbd::Driver;
use embassy_executor::Spawner;
use librekey_board::{Board, MsgTag};
use librekey_board_ch32v203_ref::{
    Ch32v203RefBoard, Ch32v203RefPins, board_adc_pin, board_cancel_pin, board_confirm_pin,
    board_flash_pin, board_keypad_pins, board_led_pin, board_noise_pin, board_oled_pins,
};
use librekey_ch32v203::hw::usb as usb_ident;
use librekey_core::authenticator::Activity;
use librekey_core::error::CtapError;
use librekey_core::router::Router;
use librekey_ui::MenuAction;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    USB_LP_CAN1_RX0 => hal::usbd::InterruptHandler<hal::peripherals::USBD>;
});

fn error_tag(e: CtapError) -> MsgTag {
    match e {
        CtapError::PinBlocked => MsgTag::PinBlocked,
        CtapError::PinNotSet => MsgTag::PinNotSet,
        CtapError::OperationPending => MsgTag::Busy,
        _ => MsgTag::PinFailed,
    }
}

#[embassy_executor::main(entry = "qingke_rt::entry")]
async fn main(_spawner: Spawner) {
    let mut cfg = hal::Config::default();
    // 96 MHz from the internal HSI keeps flash access below its write/erase
    // limit; USB gets 48 MHz from PLL/2.
    cfg.rcc = hal::rcc::Config::SYSCLK_FREQ_96MHZ_HSI;
    let p = hal::init(cfg);

    // --- board: chip entropy + flash store + keypad/OLED/LED platform ------
    // The board owns FLASH, ADC1/PA1, the keypad, buttons, I2C1 OLED and LED;
    // USB (USBD, PA11/PA12) stays with the transport below.
    let board = Ch32v203RefBoard::new(Ch32v203RefPins {
        flash: board_flash_pin!(p),
        adc: board_adc_pin!(p),
        noise: board_noise_pin!(p),
        keypad: board_keypad_pins!(p),
        confirm: board_confirm_pin!(p),
        cancel: board_cancel_pin!(p),
        oled: board_oled_pins!(p),
        led: board_led_pin!(p),
    });
    let _ = board.info();

    let (store, platform) = board.into_router();
    let mut router = Router::new(store, platform);
    // Reference board has a keypad + OLED: use the onboard PIN (internal
    // UV) as the default user-verification method (persisted in LKS2).
    let _ = router.engine_mut().set_uv_mode(true);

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
            // Local "change PIN" workflow finished? Show the outcome.
            if let Some(res) = router.engine_mut().take_change_pin_result() {
                let tag = match res {
                    Ok(()) => MsgTag::PinUpdated,
                    Err(e) => error_tag(e),
                };
                router.engine_mut().platform_mut().show_message(tag, now);
            }

            // Settings-menu commands.
            let action = router.engine_mut().platform_mut().take_menu_action();
            match action {
                Some(MenuAction::ChangePin) => {
                    if let Err(e) = router.engine_mut().start_change_pin(now) {
                        router
                            .engine_mut()
                            .platform_mut()
                            .show_message(error_tag(e), now);
                    }
                }
                Some(MenuAction::UnpairBle) => {
                    // No BLE backend is wired on CH32V203 yet; report it
                    // instead of silently doing nothing.
                    router
                        .engine_mut()
                        .platform_mut()
                        .show_message(MsgTag::NoBle, now);
                }
                Some(MenuAction::FactoryReset) => {
                    let tag = match router.engine_mut().local_factory_reset() {
                        Ok(()) => MsgTag::ResetDone,
                        Err(_) => MsgTag::ResetFailed,
                    };
                    router.engine_mut().platform_mut().show_message(tag, now);
                }
                _ => {}
            }

            // Drive the board LED pattern (WINK overrides) and flush the OLED
            // only when the UI state changed (or a failed flush is due).
            let wink = router.engine().activity(now) == Activity::Wink;
            router.engine_mut().platform_mut().present(now, wink);
        },
    )
    .await;
}
