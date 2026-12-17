//! Headless board platform: confirm button (+ optional fingerprint sensor).
//!
//! Used by boards without a keypad/display (e.g. the ESP32-C3 DevKit):
//!
//! * while the core waits for touch, a button press (edge) or a fingerprint
//!   `Confirmed` reading is `UserEvent::Confirm`; the cancel button (if
//!   wired) or a fingerprint `Rejected` reading is `UserEvent::Deny`;
//! * while idle, a button press flags a discovery request
//!   ([`ButtonPlatform::take_discovery_request`]) so the firmware can open
//!   the BLE discovery window;
//! * PIN prompts are left unanswered — a board without a keypad stays in
//!   `clientPIN` mode (`uv_mode = false`), the host collects the PIN.

use librekey_core::platform::{
    Prompt, PromptSink, Rng, TRANSPORT_USB, UiPlatform, UserEvent, UserInput,
};

use crate::peripherals::{Buttons, Fingerprint, FingerprintEvent, NoFingerprint};
use crate::random::RandomSource;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptKind {
    None,
    Touch,
    Pin,
}

/// Headless platform built from a random source, buttons and an optional
/// fingerprint sensor.
pub struct ButtonPlatform<R, B, F = NoFingerprint> {
    random: R,
    buttons: B,
    fingerprint: F,
    prompt: PromptKind,
    last_pressed: bool,
    discovery_requested: bool,
    now_ms: u64,
    transport_mask: u8,
}

impl<R: RandomSource, B: Buttons, F: Fingerprint> ButtonPlatform<R, B, F> {
    pub fn new(random: R, buttons: B, fingerprint: F) -> Self {
        Self {
            random,
            buttons,
            fingerprint,
            prompt: PromptKind::None,
            last_pressed: false,
            discovery_requested: false,
            now_ms: 0,
            transport_mask: TRANSPORT_USB,
        }
    }

    /// Advertise the transports this board really exposes (e.g. BLE-only
    /// ESP32 boards), so `authenticatorGetInfo` does not claim USB.
    pub fn with_transports(mut self, mask: u8) -> Self {
        self.transport_mask = mask;
        self
    }

    /// Update the platform millisecond clock. Call before `Router::tick` /
    /// `Router::on_report` so prompt timing and fingerprint polling see the
    /// current time.
    pub fn set_time(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// True once per idle press of the confirm button: the firmware should
    /// open a (60 s) BLE discovery window.
    pub fn take_discovery_request(&mut self) -> bool {
        core::mem::take(&mut self.discovery_requested)
    }

    fn poll(&mut self) -> UserEvent {
        let fp = self.fingerprint.poll(self.now_ms);
        let pressed = self.buttons.confirm();
        let edge = pressed && !self.last_pressed;
        self.last_pressed = pressed;
        match self.prompt {
            PromptKind::Touch => {
                if edge || fp == FingerprintEvent::Confirmed {
                    self.prompt = PromptKind::None;
                    UserEvent::Confirm
                } else if self.buttons.cancel() || fp == FingerprintEvent::Rejected {
                    self.prompt = PromptKind::None;
                    UserEvent::Deny
                } else {
                    UserEvent::None
                }
            }
            // No keypad: leave onboard PIN prompts pending rather than
            // faking confirmation (host-side clientPIN is used instead).
            PromptKind::Pin => UserEvent::None,
            PromptKind::None => {
                if edge {
                    self.discovery_requested = true;
                }
                UserEvent::None
            }
        }
    }
}

impl<R: RandomSource, B: Buttons, F: Fingerprint> Rng for ButtonPlatform<R, B, F> {
    fn fill_random(&mut self, out: &mut [u8]) {
        self.random.fill_random(out);
    }
}

impl<R: RandomSource, B: Buttons, F: Fingerprint> PromptSink for ButtonPlatform<R, B, F> {
    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        self.prompt = match prompt {
            Prompt::None => PromptKind::None,
            Prompt::Touch { .. } => PromptKind::Touch,
            Prompt::Pin { .. } => PromptKind::Pin,
        };
    }
}

impl<R: RandomSource, B: Buttons, F: Fingerprint> UserInput for ButtonPlatform<R, B, F> {
    fn poll_user(&mut self) -> UserEvent {
        self.poll()
    }
}

impl<R: RandomSource, B: Buttons, F: Fingerprint> UiPlatform for ButtonPlatform<R, B, F> {
    fn transport_mask(&self) -> u8 {
        self.transport_mask
    }

    fn set_time(&mut self, now_ms: u64) {
        ButtonPlatform::set_time(self, now_ms);
    }
}

#[cfg(test)]
mod tests;
