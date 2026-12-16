//! Reusable board platforms built only from [`crate::peripherals`] traits and
//! [`crate::random::RandomSource`].
//!
//! * [`ButtonPlatform`] — headless boards (single confirm button, optional
//!   fingerprint sensor, no display/keypad).
//! * [`KeypadOledPlatform`] — 4x3 keypad + buttons + 128x64 display + LED
//!   (+ optional fingerprint sensor), including rendering, toasts, the local
//!   settings menu and LED patterns.

pub mod button_platform;
pub mod keypad_oled_platform;

pub use button_platform::ButtonPlatform;
pub use keypad_oled_platform::{
    CONFIRM_HOLD_MS, DISPLAY_RETRY_MS, KeypadOledPlatform, MESSAGE_MS, MsgTag,
};
