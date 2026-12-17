//! LibreKey board abstraction.
//!
//! A **board** is the composition of three layers:
//!
//! * **chip** — MCU services and metadata ([`ChipInfo`], [`RandomSource`]);
//! * **storage** — the credential snapshot store ([`Storage`], described by
//!   [`StorageInfo`]);
//! * **peripherals** — human-interface hardware behind small traits:
//!   [`Buttons`]/[`KeyMatrix`] (input), [`Display`] (128x64 LCD/OLED),
//!   [`Led`] and [`Fingerprint`] (see [`peripherals`]).
//!
//! Concrete boards live in `boards/*` (e.g. `librekey-board-ch32v203-ref`,
//! `librekey-board-esp32-devkit`) and implement [`Board`] on a struct that
//! wires a chip crate, a `librekey-store` store and the board's peripheral
//! drivers together. Everything in this crate is hardware-independent,
//! `no_std`, allocation-free and host-testable; the board platforms
//! ([`ButtonPlatform`], [`KeypadOledPlatform`]) implement the core
//! [`librekey_core::platform::Platform`] seam on top of those traits.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod info;
pub mod peripherals;
pub mod platform;
pub mod random;

pub use info::{
    BoardInfo, ChipInfo, DisplayKind, PeripheralsInfo, StorageInfo, StorageKind, Transports,
};
pub use librekey_ui::DisplayBuffer;
pub use peripherals::{
    Buttons, Display, Fingerprint, FingerprintEvent, KeyMatrix, Led, NoFingerprint, NoLed,
    NullDisplay,
};
pub use platform::{
    ButtonPlatform, CONFIRM_HOLD_MS, DISPLAY_RETRY_MS, KeypadOledPlatform, MESSAGE_MS, MsgTag,
};
pub use random::{RandomSource, gather_timing_jitter};

pub use librekey_core::storage::Storage;
pub use librekey_core::time::{blink_even, ticks_to_ms, ticks_to_ms_hz};

/// A fully wired board.
///
/// Implemented by the concrete board crates. The firmware owns a `Board`,
/// describes it through [`Board::info`], and hands its two router parts
/// (credential store + UI platform) to `Router::new`.
pub trait Board {
    /// Credential snapshot store (usually `FlashStore<HwFlash<..>>`).
    type Storage: Storage;
    /// User-interface platform implementing `librekey_core::platform::Platform`.
    type Platform: librekey_core::platform::Platform;

    /// Static description of chip, storage, transports and peripherals.
    fn info(&self) -> &'static BoardInfo;

    /// Consume the board into the pair expected by `Router::new(store, platform)`.
    fn into_router(self) -> (Self::Storage, Self::Platform);
}
