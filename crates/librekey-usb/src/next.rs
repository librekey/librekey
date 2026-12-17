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
use embassy_time::{Duration, Ticker};
use embassy_usb::class::hid::device::{ReadError, State as HidState};
use embassy_usb::driver::{Driver, EndpointError};
use embassy_usb_next as embassy_usb;

use librekey_core::authenticator::HID_PACKET_SIZE;
use librekey_core::platform::{Platform, TransportId};
use librekey_core::router::Router;
use librekey_core::storage::Storage;

use crate::UsbIdentity;

declare_transport_buffers!(HidState);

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
    ctaphid_run!(
        embassy_usb,
        v07,
        driver,
        identity,
        buffers,
        router,
        after_event
    );
}
