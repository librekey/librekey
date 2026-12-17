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
use librekey_board::Led;
use librekey_board_rp2040_pico::{BoardParts, Rp2040PicoBoard, Rp2040PicoPins, now_ms};
use librekey_core::authenticator::{Activity, HID_PACKET_SIZE};
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_rp::hw::usb as usb_ident;
use panic_halt as _;

embassy_rp::bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => embassy_rp::usb::InterruptHandler<embassy_rp::peripherals::USB>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    // --- board: QSPI flash store (last 12 KiB) + entropy + button + LED ---
    let board = Rp2040PicoBoard::new(Rp2040PicoPins {
        flash: p.FLASH,
        confirm: p.PIN_15,
        led: p.PIN_25,
    });
    let BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();

    // --- USB device HID (CTAPHID) -----------------------------------------
    let driver = embassy_rp::usb::Driver::new(p.USB, Irqs);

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
