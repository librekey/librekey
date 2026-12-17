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
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Ticker};
use embassy_usb::class::hid::device::{
    Config as HidConfig, HidReaderWriter, ReadError, State as HidState,
};
use embassy_usb::class::hid::{HidBootProtocol, HidSubclass};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config as UsbConfig};
use hal::bind_interrupts;
use hal::usbd::Driver;
use librekey_board::{Board, MsgTag};
use librekey_board_ch32v203_ref::{Ch32v203RefBoard, Ch32v203RefPins, now_ms};
use librekey_ch32v203::hw::usb as usb_ident;
use librekey_core::authenticator::{Activity, HID_PACKET_SIZE};
use librekey_core::error::CtapError;
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_ui::MenuAction;
use panic_halt as _;

struct NoInline<F>(F);
impl<F: Future> Future for NoInline<F> {
    type Output = F::Output;
    #[inline(never)]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        unsafe { self.map_unchecked_mut(|s| &mut s.0) }.poll(cx)
    }
}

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
        flash: p.FLASH,
        adc: p.ADC1,
        noise: p.PA1,
        keypad: (p.PC0, p.PC1, p.PC2, p.PC3, p.PC4, p.PC5, p.PC6),
        confirm: p.PA0,
        cancel: p.PA2,
        oled: (p.I2C1, p.PB8, p.PB9),
        led: p.PC13,
    });
    let _ = board.info();

    // --- USB HID (CTAPHID) --------------------------------------------------
    let driver = Driver::new(p.USBD, Irqs, p.PA12, p.PA11);
    let mut usb_cfg = UsbConfig::new(usb_ident::VID, usb_ident::PID);
    usb_cfg.manufacturer = Some(usb_ident::MANUFACTURER);
    usb_cfg.product = Some(usb_ident::PRODUCT);
    usb_cfg.max_power = usb_ident::MAX_POWER_MA;
    usb_cfg.max_packet_size_0 = 64;
    usb_cfg.device_class = 0x00;
    usb_cfg.device_sub_class = 0x00;
    usb_cfg.device_protocol = 0x00;
    usb_cfg.composite_with_iads = false;

    let mut config_descriptor = [0u8; 256];
    let mut bos_descriptor = [0u8; 256];
    let mut control_buf = [0u8; 64];
    let mut hid_state = HidState::new();

    let mut builder = Builder::new(
        driver,
        usb_cfg,
        &mut config_descriptor,
        &mut bos_descriptor,
        &mut [],
        &mut control_buf,
    );

    let hid_config = HidConfig {
        report_descriptor: usb_ident::HID_REPORT_DESCRIPTOR,
        request_handler: None,
        poll_ms: 1,
        max_packet_size: 64,
        hid_subclass: HidSubclass::No,
        hid_boot_protocol: HidBootProtocol::None,
    };

    let (mut hid_reader, mut hid_writer) =
        HidReaderWriter::<_, HID_PACKET_SIZE, HID_PACKET_SIZE>::new(
            &mut builder,
            &mut hid_state,
            hid_config,
        )
        .split();
    let mut usb = builder.build();
    let usb_fut = usb.run();

    // Host -> device packets are handed from the reader task to the device
    // task through a small queue so the reader future is never cancelled
    // mid-transfer (embassy-usb HID reads are not cancel safe).
    let packets: Channel<CriticalSectionRawMutex, [u8; HID_PACKET_SIZE], 4> = Channel::new();
    let packet_sender = packets.sender();
    let packet_receiver = packets.receiver();

    let reader_fut = async move {
        let mut buf = [0u8; HID_PACKET_SIZE];
        loop {
            match hid_reader.read(&mut buf).await {
                Ok(len) => {
                    let mut pkt = [0u8; HID_PACKET_SIZE];
                    let n = core::cmp::min(len, HID_PACKET_SIZE);
                    pkt[..n].copy_from_slice(&buf[..n]);
                    let _ = packet_sender.try_send(pkt);
                }
                Err(ReadError::Disabled) => hid_reader.ready().await,
                Err(ReadError::BufferOverflow) => {}
                Err(ReadError::Sync(_)) => {}
            }
        }
    };

    let device_fut = async move {
        // Build the router (with the board platform) inside this future so
        // its buffers live in the task pool once.
        let (store, platform) = board.into_router();
        let mut router = Router::new(store, platform);
        // Reference board has a keypad + OLED: use the onboard PIN (internal
        // UV) as the default user-verification method (persisted in LKS2).
        let _ = router.engine_mut().set_uv_mode(true);

        let mut ticker = Ticker::every(Duration::from_millis(5));
        let mut tx = [0u8; HID_PACKET_SIZE];

        loop {
            // Wait for a host packet or the next tick.
            let now = match select(packet_receiver.receive(), ticker.next()).await {
                Either::First(pkt) => {
                    let now = now_ms();
                    router.engine_mut().platform_mut().set_time(now);
                    router.on_report(TransportId::Usb, &pkt, now);
                    now
                }
                Either::Second(()) => {
                    let now = now_ms();
                    router.engine_mut().platform_mut().set_time(now);
                    router.tick(now);
                    now
                }
            };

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

            // Drain every queued CTAPHID response packet before reading the
            // next host packet.
            while router.next_packet(TransportId::Usb, &mut tx) {
                match hid_writer.write(&tx).await {
                    Ok(()) => {}
                    Err(EndpointError::Disabled) => {
                        hid_writer.ready().await;
                        break;
                    }
                    Err(EndpointError::BufferOverflow) => break,
                }
            }
        }
    };

    join(
        NoInline(usb_fut),
        join(NoInline(reader_fut), NoInline(device_fut)),
    )
    .await;
}
