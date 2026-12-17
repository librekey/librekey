//! Shared USB CTAPHID transport for LibreKey USB firmwares.
//!
//! The CH32V203, CH32V208, CH32V307, STM32F411, RP2040, RP2350, nRF52840 and
//! ESP32-P4 ports differ only in how the USB driver is constructed and how the
//! board reacts to events. Everything else is identical and lives here:
//!
//! * the USB device configuration ([`UsbIdentity`]: VID/PID, strings,
//!   power budget and the CTAPHID HID report descriptor from
//!   `librekey_core::usb`);
//! * the embassy-usb builder + HID class setup;
//! * the non-cancel-safe HID reader task feeding a small packet queue;
//! * the 5 ms tick / host-packet loop driving `Router`, calling the
//!   caller's `after_event` hook for board-specific UI (LED, OLED, menu) and
//!   draining all queued CTAPHID response packets.

#![no_std]

use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Instant, Ticker};
use embassy_usb::class::hid::device::{ReadError, State as HidState};
use embassy_usb::driver::{Driver, EndpointError};
use librekey_core::authenticator::HID_PACKET_SIZE;
use librekey_core::platform::{Platform, TransportId};
use librekey_core::router::Router;
use librekey_core::storage::Storage;

/// USB device identity presented to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbIdentity {
    pub vid: u16,
    pub pid: u16,
    pub manufacturer: &'static str,
    pub product: &'static str,
    pub max_power_ma: u16,
}

/// Build the embassy-usb device configuration from a [`UsbIdentity`].
///
/// Expanded with the crate that owns the `Config` type (`embassy_usb` 0.6 or
/// `embassy_usb_next` 0.7) so both versions share one set of descriptor
/// fields and cannot drift apart.
macro_rules! usb_config {
    ($usb:ident, $identity:ident) => {{
        let mut cfg = $usb::Config::new($identity.vid, $identity.pid);
        cfg.manufacturer = Some($identity.manufacturer);
        cfg.product = Some($identity.product);
        cfg.max_power = $identity.max_power_ma;
        cfg.max_packet_size_0 = 64;
        // Class is defined at the interface level by the HID function.
        cfg.device_class = 0x00;
        cfg.device_sub_class = 0x00;
        cfg.device_protocol = 0x00;
        cfg.composite_with_iads = false;
        cfg
    }};
}

impl UsbIdentity {
    /// Build the identity for a LibreKey USB port from its chip-specific PID
    /// and product string. VID, manufacturer and power budget are shared by
    /// every USB port (`librekey_core::usb`).
    pub const fn from_parts(pid: u16, product: &'static str) -> Self {
        Self {
            vid: librekey_core::usb::VID,
            pid,
            manufacturer: librekey_core::usb::MANUFACTURER,
            product,
            max_power_ma: librekey_core::usb::MAX_POWER_MA,
        }
    }

    /// Build the embassy-usb device configuration for a CTAPHID HID device.
    pub fn usb_config(&self) -> embassy_usb::Config<'static> {
        usb_config!(embassy_usb, self)
    }
}

/// Declare the caller-owned USB transport buffers for a given embassy-usb
/// `HidState` type. Both embassy-usb versions use identical buffer sizes; only
/// the `HidState` type comes from their respective crate.
macro_rules! declare_transport_buffers {
    ($hid_state:ident) => {
        /// Buffers required for the lifetime of the USB transport.
        ///
        /// Declare one `mut TransportBuffers::new()` in the firmware's `main`
        /// and pass it to [`run_ctaphid`]. Keeping the buffers caller-owned
        /// lets the builder borrow them for the driver lifetime without
        /// `static mut`.
        pub struct TransportBuffers<'d> {
            pub(crate) config_descriptor: [u8; 256],
            pub(crate) bos_descriptor: [u8; 256],
            pub(crate) control_buf: [u8; 64],
            pub(crate) hid_state: $hid_state<'d>,
        }

        impl<'d> TransportBuffers<'d> {
            pub const fn new() -> Self {
                Self {
                    config_descriptor: [0; 256],
                    bos_descriptor: [0; 256],
                    control_buf: [0; 64],
                    hid_state: $hid_state::new(),
                }
            }
        }

        impl<'d> Default for TransportBuffers<'d> {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}

declare_transport_buffers!(HidState);

fn now_ms() -> u64 {
    librekey_core::time::ticks_to_ms_hz(Instant::now().as_ticks(), embassy_time::TICK_HZ)
}

/// Shared CTAPHID reader/device-loop body for both embassy-usb wrappers.
///
/// Kept as a macro so both versions expand to the exact same future layout
/// (no extra adapter future layers on the size-constrained CH32V203 build).
macro_rules! ctaphid_loop {
    ($usb_fut:ident, $hid_reader:ident, $hid_writer:ident, $router:ident, $after_event:ident, $read_err:ident, $ep_err:ident) => {{
        // Host -> device packets are handed from the reader task to the device
        // task through a small queue so the reader future is never cancelled
        // mid-transfer (embassy-usb HID reads are not cancel safe).
        let packets: Channel<CriticalSectionRawMutex, [u8; HID_PACKET_SIZE], 4> = Channel::new();
        let packet_sender = packets.sender();
        let packet_receiver = packets.receiver();

        let reader_fut = async move {
            let mut buf = [0u8; HID_PACKET_SIZE];
            loop {
                match $hid_reader.read(&mut buf).await {
                    Ok(len) => {
                        let mut pkt = [0u8; HID_PACKET_SIZE];
                        let n = core::cmp::min(len, HID_PACKET_SIZE);
                        pkt[..n].copy_from_slice(&buf[..n]);
                        // Wait for a free queue slot instead of dropping a
                        // packet: a burst (e.g. an 18-packet CBOR message)
                        // must never be truncated mid-reassembly.
                        packet_sender.send(pkt).await;
                    }
                    Err($read_err::Disabled) => $hid_reader.ready().await,
                    Err($read_err::BufferOverflow) => {}
                    Err($read_err::Sync(_)) => {}
                }
            }
        };

        let device_fut = async {
            let mut ticker = Ticker::every(Duration::from_millis(5));
            let mut tx = [0u8; HID_PACKET_SIZE];

            loop {
                // Wait for a host packet or the next tick.
                let now = match select(packet_receiver.receive(), ticker.next()).await {
                    Either::First(pkt) => {
                        let now = $crate::now_ms();
                        $router.engine_mut().platform_mut().set_time(now);
                        $router.on_report(TransportId::Usb, &pkt, now);
                        now
                    }
                    Either::Second(()) => {
                        let now = $crate::now_ms();
                        $router.engine_mut().platform_mut().set_time(now);
                        $router.tick(now);
                        now
                    }
                };

                // Drain every queued CTAPHID response packet before running
                // board UI work and before reading the next host packet, so a
                // blocking screen flush or LED update cannot delay the reply.
                while $router.next_packet(TransportId::Usb, &mut tx) {
                    match $hid_writer.write(&tx).await {
                        Ok(()) => {}
                        Err($ep_err::Disabled) => {
                            $hid_writer.ready().await;
                            break;
                        }
                        Err(_) => break,
                    }
                }

                $after_event(&mut *$router, now);
            }
        };

        join($usb_fut, join(reader_fut, device_fut)).await
    }};
}

/// HID function configuration shared by both embassy-usb versions. 0.7 adds
/// `interface_name`; every other descriptor field is identical.
macro_rules! ctaphid_hid_config {
    ($usb:ident, v06) => {
        $usb::class::hid::device::Config {
            report_descriptor: &librekey_core::usb::HID_REPORT_DESCRIPTOR,
            request_handler: None,
            poll_ms: 1,
            max_packet_size: 64,
            hid_subclass: $usb::class::hid::HidSubclass::No,
            hid_boot_protocol: $usb::class::hid::HidBootProtocol::None,
        }
    };
    ($usb:ident, v07) => {
        $usb::class::hid::device::Config {
            report_descriptor: &librekey_core::usb::HID_REPORT_DESCRIPTOR,
            request_handler: None,
            poll_ms: 1,
            max_packet_size: 64,
            hid_subclass: $usb::class::hid::HidSubclass::No,
            hid_boot_protocol: $usb::class::hid::HidBootProtocol::None,
            interface_name: None,
        }
    };
}

/// Build the device/HID stack and run the shared CTAPHID loop against the
/// chosen embassy-usb crate. `$ver` is `v06` or `v07` and only selects the
/// HID config layout (0.7's extra `interface_name` field).
macro_rules! ctaphid_run {
    ($usb:ident, $ver:ident, $driver:ident, $identity:ident, $buffers:ident, $router:ident, $after_event:ident) => {{
        let TransportBuffers {
            config_descriptor,
            bos_descriptor,
            control_buf,
            hid_state,
        } = $buffers;

        let cfg = usb_config!($usb, $identity);
        let mut builder = $usb::Builder::new(
            $driver,
            cfg,
            config_descriptor,
            bos_descriptor,
            &mut [],
            control_buf,
        );
        let hid_config = ctaphid_hid_config!($usb, $ver);
        let (mut hid_reader, mut hid_writer) = $usb::class::hid::device::HidReaderWriter::<
            _,
            HID_PACKET_SIZE,
            HID_PACKET_SIZE,
        >::new(&mut builder, hid_state, hid_config)
        .split();
        let mut usb = builder.build();
        let usb_fut = usb.run();

        ctaphid_loop!(
            usb_fut,
            hid_reader,
            hid_writer,
            $router,
            $after_event,
            ReadError,
            EndpointError
        );
    }};
}

/// Run the CTAPHID USB transport until the futures are cancelled (never).
///
/// `driver` is the chip-specific embassy-usb driver already constructed by
/// the firmware (the CH32 USBD, STM32 OTG FS or RP USB peripheral). All
/// host reports are handled on [`TransportId::Usb`]; `after_event` is called
/// after each 5 ms tick or host packet and after response packets are drained,
/// so board code can drive LEDs/OLED/menu state from the router.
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
    ctaphid_run!(
        embassy_usb,
        v06,
        driver,
        identity,
        buffers,
        router,
        after_event
    );
}

#[cfg(feature = "usb-next")]
pub mod next;
