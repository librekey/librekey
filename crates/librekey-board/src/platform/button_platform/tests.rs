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
    let buttons = FakeButtons {
        confirm: true,
        cancel: false,
    };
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
    let buttons = FakeButtons {
        confirm: false,
        cancel: true,
    };
    let mut p = ButtonPlatform::new(FakeRandom, buttons, NoFingerprint);
    p.set_prompt(touch_prompt());
    assert!(matches!(p.poll_user(), UserEvent::Deny));
}

#[test]
fn pin_prompt_stays_pending_without_keypad() {
    let buttons = FakeButtons {
        confirm: true,
        cancel: false,
    };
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
