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
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_stm32::bind_interrupts;
use embassy_stm32::peripherals::USB_OTG_FS;
use embassy_stm32::rcc::{Pll, PllMul, PllPDiv, PllPreDiv, PllQDiv, PllSource, Sysclk};
use embassy_stm32::usb;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Ticker};
use embassy_usb::class::hid::device::{
    Config as HidConfig, HidReaderWriter, ReadError, State as HidState,
};
use embassy_usb::class::hid::{HidBootProtocol, HidSubclass};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config as UsbConfig};
use librekey_board::Led;
use librekey_board_stm32f411_blackpill::{Stm32f411BlackPillBoard, Stm32f411BlackPillPins, now_ms};
use librekey_core::authenticator::{Activity, HID_PACKET_SIZE};
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_stm32f4::hw::usb as usb_ident;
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
        flash: p.FLASH,
        confirm: p.PA0,
        led: p.PC13,
    });
    let librekey_board_stm32f411_blackpill::BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();

    // --- USB OTG FS HID (CTAPHID) ------------------------------------------
    let mut ep_out_buffer = [0u8; 256];
    let driver = usb::Driver::new_fs(
        p.USB_OTG_FS,
        Irqs,
        p.PA12,
        p.PA11,
        &mut ep_out_buffer,
        usb::Config::default(),
    );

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
        let mut router = Router::new(storage, platform);
        // No keypad/display: PIN verification stays host-side (clientPIN).

        let mut ticker = Ticker::every(Duration::from_millis(5));
        let mut tx = [0u8; HID_PACKET_SIZE];

        loop {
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

            // LED: lit while waiting for the user (touch) or on WINK.
            led.set(router.engine().activity(now) != Activity::Idle);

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

    join(usb_fut, join(reader_fut, device_fut)).await;
}
