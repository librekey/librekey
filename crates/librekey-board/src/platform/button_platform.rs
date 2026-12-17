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

use librekey_core::platform::{Prompt, Rng, UiPlatform, UserEvent, TRANSPORT_USB};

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

impl<R: RandomSource, B: Buttons, F: Fingerprint> UiPlatform
    for ButtonPlatform<R, B, F>
{
    fn transport_mask(&self) -> u8 {
        self.transport_mask
    }

    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        self.prompt = match prompt {
            Prompt::None => PromptKind::None,
            Prompt::Touch { .. } => PromptKind::Touch,
            Prompt::Pin { .. } => PromptKind::Pin,
        };
    }

    fn poll_user(&mut self) -> UserEvent {
        self.poll()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeRandom;
    impl RandomSource for FakeRandom {
        fn fill_random(&mut self, out: &mut [u8]) {
            for (i, b) in out.iter_mut().enumerate() {
                *b = i as u8;
            }
        }
    }

    #[derive(Default)]
    struct FakeButtons {
        confirm: bool,
        cancel: bool,
    }
    impl Buttons for FakeButtons {
        fn confirm(&mut self) -> bool {
            self.confirm
        }
        fn cancel(&mut self) -> bool {
            self.cancel
        }
    }

    struct FakeFingerprint(FingerprintEvent);
    impl Fingerprint for FakeFingerprint {
        fn poll(&mut self, _now_ms: u64) -> FingerprintEvent {
            self.0
        }
    }

    fn touch_prompt() -> Prompt<'static> {
        Prompt::Touch {
            operation: librekey_core::platform::Operation::MakeCredential,
            rp_id: None,
            user_name: None,
            transport: librekey_core::platform::TransportId::Ble,
        }
    }

    #[test]
    fn fill_random_delegates_to_chip_source() {
        let mut p = ButtonPlatform::new(FakeRandom, FakeButtons::default(), NoFingerprint);
        let mut buf = [0u8; 4];
        p.fill_random(&mut buf);
        assert_eq!(buf, [0, 1, 2, 3]);
    }

    #[test]
    fn button_press_confirms_touch_prompt_once() {
        let buttons = FakeButtons { confirm: true, cancel: false };
        let mut p = ButtonPlatform::new(FakeRandom, buttons, NoFingerprint);
        p.set_prompt(touch_prompt());
        assert!(matches!(p.poll_user(), UserEvent::Confirm));
        // Held button does not confirm a second time.
        assert!(matches!(p.poll_user(), UserEvent::None));
    }

    #[test]
    fn idle_press_requests_discovery_window() {
        let buttons = FakeButtons::default();
        let mut p = ButtonPlatform::new(FakeRandom, buttons, NoFingerprint);
        assert!(!p.take_discovery_request());
        p.buttons.confirm = true;
        assert!(matches!(p.poll_user(), UserEvent::None));
        assert!(p.take_discovery_request());
        assert!(!p.take_discovery_request());
        // During a touch prompt the same press is Confirm, not discovery.
        p.set_prompt(touch_prompt());
        p.set_prompt(Prompt::None);
        assert!(matches!(p.poll_user(), UserEvent::None));
        assert!(!p.take_discovery_request());
    }

    #[test]
    fn cancel_button_denies_touch_prompt() {
        let buttons = FakeButtons { confirm: false, cancel: true };
        let mut p = ButtonPlatform::new(FakeRandom, buttons, NoFingerprint);
        p.set_prompt(touch_prompt());
        assert!(matches!(p.poll_user(), UserEvent::Deny));
    }

    #[test]
    fn pin_prompt_stays_pending_without_keypad() {
        let buttons = FakeButtons { confirm: true, cancel: false };
        let mut p = ButtonPlatform::new(FakeRandom, buttons, NoFingerprint);
        p.set_prompt(Prompt::Pin {
            purpose: librekey_core::platform::PinPurpose::Verify,
            retries_left: 8,
            min_len: 4,
            max_len: 63,
            transport: librekey_core::platform::TransportId::Ble,
        });
        assert!(matches!(p.poll_user(), UserEvent::None));
        assert!(matches!(p.poll_user(), UserEvent::None));
    }

    #[test]
    fn fingerprint_confirms_and_rejects_touch_prompt() {
        let mut p = ButtonPlatform::new(
            FakeRandom,
            FakeButtons::default(),
            FakeFingerprint(FingerprintEvent::Rejected),
        );
        p.set_time(42);
        assert_eq!(p.fingerprint.poll(42), FingerprintEvent::Rejected);
        p.set_prompt(touch_prompt());
        assert!(matches!(p.poll_user(), UserEvent::Deny));

        p.fingerprint.0 = FingerprintEvent::Confirmed;
        p.set_prompt(touch_prompt());
        assert!(matches!(p.poll_user(), UserEvent::Confirm));
    }
}
