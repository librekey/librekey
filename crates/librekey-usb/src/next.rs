//! CTAPHID USB transport for `embassy-usb` 0.7 (`embassy-usb-driver` 0.3).
//!
//! ESP32-P4's USB OTG driver in `esp-hal` 1.3 implements the newer
//! `embassy-usb-driver` 0.3 traits, while the CH32V203 / STM32F411 / RP2040 /
//! RP2350 ports stay on the pinned `embassy-usb` 0.6 git revision. This module
//! mirrors [`crate::run_ctaphid`] on top of `embassy-usb` 0.7 so the ESP32-P4
//! firmware shares the same CTAPHID wiring and router loop.

use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Instant, Ticker};
use embassy_usb::Builder;
use embassy_usb::class::hid::device::{
    Config as HidConfig, HidReaderWriter, ReadError, State as HidState,
};
use embassy_usb::class::hid::{HidBootProtocol, HidSubclass};
use embassy_usb::driver::{Driver, EndpointError};
use embassy_usb_next as embassy_usb;

use librekey_core::authenticator::HID_PACKET_SIZE;
use librekey_core::platform::{Platform, TransportId};
use librekey_core::router::Router;
use librekey_core::storage::Storage;

use crate::UsbIdentity;

/// Buffers required for the lifetime of the USB transport.
pub struct TransportBuffers<'d> {
    config_descriptor: [u8; 256],
    bos_descriptor: [u8; 256],
    control_buf: [u8; 64],
    hid_state: HidState<'d>,
}

impl<'d> TransportBuffers<'d> {
    pub const fn new() -> Self {
        Self {
            config_descriptor: [0; 256],
            bos_descriptor: [0; 256],
            control_buf: [0; 64],
            hid_state: HidState::new(),
        }
    }
}

impl<'d> Default for TransportBuffers<'d> {
    fn default() -> Self {
        Self::new()
    }
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// Run the CTAPHID USB transport until the futures are cancelled (never).
pub async fn run_ctaphid<'d, D, S, P, F>(
    driver: D,
    identity: UsbIdentity,
    buffers: &'d mut TransportBuffers<'d>,
    router: &mut Router<S, P>,
    mut after_event: F,
) where
    D: Driver<'d>,
    S: Storage,
    P: Platform,
    F: FnMut(&mut Router<S, P>, u64),
{
    let TransportBuffers {
        config_descriptor,
        bos_descriptor,
        control_buf,
        hid_state,
    } = buffers;

    let mut cfg = embassy_usb::Config::new(identity.vid, identity.pid);
    cfg.manufacturer = Some(identity.manufacturer);
    cfg.product = Some(identity.product);
    cfg.max_power = identity.max_power_ma;
    cfg.max_packet_size_0 = 64;
    cfg.device_class = 0x00;
    cfg.device_sub_class = 0x00;
    cfg.device_protocol = 0x00;
    cfg.composite_with_iads = false;

    let mut builder = Builder::new(
        driver,
        cfg,
        config_descriptor,
        bos_descriptor,
        &mut [],
        control_buf,
    );

    let hid_config = HidConfig {
        report_descriptor: &librekey_core::usb::HID_REPORT_DESCRIPTOR,
        request_handler: None,
        poll_ms: 1,
        max_packet_size: 64,
        hid_subclass: HidSubclass::No,
        hid_boot_protocol: HidBootProtocol::None,
        interface_name: None,
    };

    let (mut hid_reader, mut hid_writer) =
        HidReaderWriter::<_, HID_PACKET_SIZE, HID_PACKET_SIZE>::new(
            &mut builder,
            hid_state,
            hid_config,
        )
        .split();
    let mut usb = builder.build();
    let usb_fut = usb.run();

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

    let device_fut = async {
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

            after_event(router, now);

            while router.next_packet(TransportId::Usb, &mut tx) {
                match hid_writer.write(&tx).await {
                    Ok(()) => {}
                    Err(EndpointError::Disabled) => {
                        hid_writer.ready().await;
                        break;
                    }
                    Err(_) => break,
                }
            }
        }
    };

    join(usb_fut, join(reader_fut, device_fut)).await;
}
