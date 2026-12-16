//! Optional fingerprint sensor abstraction.
//!
//! No concrete sensor driver exists yet; the trait, its null implementation
//! and the board platform hook (a `Confirmed` reading satisfies a touch
//! prompt) are in place so a board can add a sensor without touching
//! `librekey-core` or the platform state machine.

/// Result of polling the fingerprint sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerprintEvent {
    /// No finger / no decision yet.
    None,
    /// A finger is present but not matched yet.
    Detected,
    /// The sensor (or its matcher) confirmed the user.
    Confirmed,
    /// The sensor explicitly rejected the user.
    Rejected,
}

/// Non-blocking fingerprint sensor input.
pub trait Fingerprint {
    /// Poll the sensor at `now_ms` (milliseconds from the platform clock).
    fn poll(&mut self, now_ms: u64) -> FingerprintEvent;
}

/// Placeholder for boards without a fingerprint sensor.
pub struct NoFingerprint;

impl Fingerprint for NoFingerprint {
    fn poll(&mut self, _now_ms: u64) -> FingerprintEvent {
        FingerprintEvent::None
    }
}
