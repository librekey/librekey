//! Hardware peripheral abstractions used by board platforms.
//!
//! Each trait is a tiny category seam: a board crate implements it with the
//! concrete driver for its pins/bus (GPIO keypad rows/columns, I2C OLED,
//! GPIO LED, fingerprint UART/SPI sensor, ...), and the board platform in
//! [`crate::platform`] only sees the trait. Host tests substitute fakes.

pub mod display;
pub mod fingerprint;
pub mod input;
pub mod led;

pub use display::{Display, NullDisplay};
pub use fingerprint::{Fingerprint, FingerprintEvent, NoFingerprint};
pub use input::{Buttons, KeyMatrix};
pub use led::{Led, NoLed};
