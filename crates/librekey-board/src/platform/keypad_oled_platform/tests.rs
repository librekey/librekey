use super::*;
use crate::peripherals::NoFingerprint;

struct FakeRandom;
impl RandomSource for FakeRandom {
    fn fill_random(&mut self, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(3);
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

#[derive(Default)]
struct FakeKeypad {
    mask: u16,
}
impl KeyMatrix for FakeKeypad {
    fn scan(&mut self) -> u16 {
        self.mask
    }
}

#[derive(Default)]
struct FakeDisplay {
    flushes: u32,
    attempts: u32,
    fail_next: bool,
}
impl Display for FakeDisplay {
    fn flush(&mut self, _fb: &DisplayBuffer) -> Result<(), ()> {
        self.attempts += 1;
        if self.fail_next {
            self.fail_next = false;
            return Err(());
        }
        self.flushes += 1;
        Ok(())
    }
}

#[derive(Default)]
struct FakeLed {
    on: bool,
}
impl Led for FakeLed {
    fn set(&mut self, on: bool) {
        self.on = on;
    }
}

#[derive(Default)]
struct FakeFingerprint {
    event: Option<FingerprintEvent>,
}
impl Fingerprint for FakeFingerprint {
    fn poll(&mut self, _now_ms: u64) -> FingerprintEvent {
        self.event.unwrap_or(FingerprintEvent::None)
    }
}

type TestPlatform =
    KeypadOledPlatform<FakeRandom, FakeButtons, FakeKeypad, FakeDisplay, FakeLed, FakeFingerprint>;

fn platform() -> TestPlatform {
    KeypadOledPlatform::new(
        FakeRandom,
        FakeButtons::default(),
        FakeKeypad::default(),
        FakeDisplay::default(),
        FakeLed::default(),
        FakeFingerprint::default(),
    )
}

const K1: u16 = 1 << 0;
const K2: u16 = 1 << 1;
const K3: u16 = 1 << 2;
const K4: u16 = 1 << 3;
const K8: u16 = 1 << 7;
const KSTAR: u16 = 1 << 9;
const KHASH: u16 = 1 << 11;

fn touch_prompt(transport: TransportId) -> Prompt<'static> {
    Prompt::Touch {
        operation: Operation::MakeCredential,
        rp_id: Some("example.com"),
        user_name: Some("alice"),
        transport,
    }
}

fn pin_prompt(purpose: PinPurpose) -> Prompt<'static> {
    Prompt::Pin {
        purpose,
        retries_left: 7,
        min_len: 4,
        max_len: 63,
        transport: TransportId::Usb,
    }
}

/// Press and release a key with proper debounce timing.
fn tap(p: &mut TestPlatform, mask: u16, t: &mut u64) -> UserEvent {
    p.set_time(*t);
    p.keypad.mask = mask;
    let _ = p.poll_user();
    *t += 20;
    p.set_time(*t);
    let out = p.poll_user();
    *t += 20;
    p.keypad.mask = 0;
    p.set_time(*t);
    let _ = p.poll_user();
    *t += 20;
    p.set_time(*t);
    let _ = p.poll_user();
    *t += 100;
    out
}

/// Hold a key past the long-press threshold, then release.
fn hold_long(p: &mut TestPlatform, mask: u16, t: &mut u64) -> UserEvent {
    p.set_time(*t);
    p.keypad.mask = mask;
    let _ = p.poll_user();
    *t += 20;
    p.set_time(*t);
    let _ = p.poll_user(); // debounced Pressed
    *t += 720;
    p.set_time(*t);
    let out = p.poll_user(); // LongPressed
    *t += 20;
    p.keypad.mask = 0;
    p.set_time(*t);
    let _ = p.poll_user();
    *t += 20;
    p.set_time(*t);
    let _ = p.poll_user();
    *t += 100;
    out
}

#[test]
fn fill_random_delegates_to_chip_source() {
    let mut p = platform();
    let mut buf = [0u8; 4];
    p.fill_random(&mut buf);
    assert_eq!(buf, [0, 3, 6, 9]);
}

#[test]
fn pin_digits_submit_as_entered_buffer() {
    let mut p = platform();
    p.set_prompt(pin_prompt(PinPurpose::Verify));
    let mut t = 100;
    for mask in [K1, K2, K3, K4] {
        assert!(matches!(tap(&mut p, mask, &mut t), UserEvent::None));
    }
    match tap(&mut p, KHASH, &mut t) {
        UserEvent::Pin(PinInput::Entered(buf)) => assert_eq!(buf.as_bytes(), b"1234"),
        other => panic!("expected PIN entry, got {other:?}"),
    }
    // Buffer was cleared after submit.
    assert_eq!(p.pin_entry.len(), 0);
}

#[test]
fn pin_short_submit_warns_and_cancel_button_aborts() {
    let mut p = platform();
    p.set_prompt(pin_prompt(PinPurpose::SetFirst));
    let mut t = 100;
    let _ = tap(&mut p, K1, &mut t);
    let _ = tap(&mut p, K2, &mut t);
    assert!(matches!(tap(&mut p, KHASH, &mut t), UserEvent::None));
    assert_eq!(p.pin_notice, PinNotice::TooShort);
    assert_eq!(p.pin_entry.len(), 2);

    p.buttons.cancel = true;
    p.set_time(t);
    assert!(matches!(p.poll_user(), UserEvent::Pin(PinInput::Cancel)));
    assert_eq!(p.pin_entry.len(), 0);
    assert_eq!(p.pin_notice, PinNotice::None);
}

#[test]
fn extra_digit_shows_max_length_notice() {
    let mut p = platform();
    p.set_prompt(Prompt::Pin {
        purpose: PinPurpose::SetFirst,
        retries_left: 7,
        min_len: 4,
        max_len: 4,
        transport: TransportId::Usb,
    });
    let mut t = 100;
    for mask in [K1, K2, K3, K4] {
        let _ = tap(&mut p, mask, &mut t);
    }
    assert_eq!(p.pin_entry.len(), 4);
    assert!(matches!(tap(&mut p, K1, &mut t), UserEvent::None));
    assert_eq!(p.pin_entry.len(), 4);
    assert_eq!(p.pin_notice, PinNotice::TooLong);
    // Backspace clears the notice.
    let _ = tap(&mut p, KSTAR, &mut t);
    assert_eq!(p.pin_entry.len(), 3);
    assert_eq!(p.pin_notice, PinNotice::None);
}

#[test]
fn pin_star_backspaces_and_long_hash_cancels() {
    let mut p = platform();
    p.set_prompt(pin_prompt(PinPurpose::Verify));
    let mut t = 100;
    let _ = tap(&mut p, K1, &mut t);
    let _ = tap(&mut p, K2, &mut t);
    let _ = tap(&mut p, KSTAR, &mut t);
    assert_eq!(p.pin_entry.len(), 1);
    assert!(matches!(
        hold_long(&mut p, KHASH, &mut t),
        UserEvent::Pin(PinInput::Cancel)
    ));
    assert_eq!(p.pin_entry.len(), 0);
}

#[test]
fn touch_prompt_accepts_keypad_buttons_and_denies() {
    let mut p = platform();
    p.set_prompt(touch_prompt(TransportId::Usb));
    let mut t = 100;
    assert!(matches!(tap(&mut p, KHASH, &mut t), UserEvent::Confirm));
    p.set_prompt(touch_prompt(TransportId::Usb));
    assert!(matches!(tap(&mut p, KSTAR, &mut t), UserEvent::Deny));

    // Confirm button: short press and release -> Confirm.
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.set_time(t);
    p.buttons.confirm = true;
    assert!(matches!(p.poll_user(), UserEvent::None));
    t += 100;
    p.set_time(t);
    p.buttons.confirm = false;
    assert!(matches!(p.poll_user(), UserEvent::Confirm));

    // Confirm button held >= 1.5 s -> Deny.
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.set_time(t);
    p.buttons.confirm = true;
    assert!(matches!(p.poll_user(), UserEvent::None));
    t += CONFIRM_HOLD_MS + 10;
    p.set_time(t);
    assert!(matches!(p.poll_user(), UserEvent::Deny));
    // Held past the threshold does not retrigger.
    t += 100;
    p.set_time(t);
    assert!(matches!(p.poll_user(), UserEvent::None));
    p.buttons.confirm = false;
    let _ = p.poll_user();

    // Cancel button -> Deny.
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.buttons.cancel = true;
    p.set_time(t);
    assert!(matches!(p.poll_user(), UserEvent::Deny));
    p.buttons.cancel = false;
    let _ = p.poll_user();
}

#[test]
fn menu_opens_on_long_hash_and_reports_commands() {
    let mut p = platform();
    let mut t = 100;
    assert!(matches!(hold_long(&mut p, KHASH, &mut t), UserEvent::None));
    assert!(p.menu.is_open());

    // First item: Change PIN.
    let _ = tap(&mut p, KHASH, &mut t);
    assert_eq!(p.take_menu_action(), Some(MenuAction::ChangePin));
    assert!(!p.menu.is_open());
    assert_eq!(p.take_menu_action(), None);

    // Reopen, move down to Unpair BLE, select.
    let _ = hold_long(&mut p, KHASH, &mut t);
    let _ = tap(&mut p, K8, &mut t);
    assert_eq!(p.menu.index(), 1);
    let _ = tap(&mut p, KHASH, &mut t);
    assert_eq!(p.take_menu_action(), Some(MenuAction::UnpairBle));

    // Language item toggles the UI language.
    let _ = hold_long(&mut p, KHASH, &mut t);
    let _ = tap(&mut p, K8, &mut t);
    let _ = tap(&mut p, K8, &mut t);
    assert_eq!(p.menu.index(), 2);
    let _ = tap(&mut p, KHASH, &mut t);
    assert_eq!(p.lang(), Lang::Zh);
    assert!(!p.menu.is_open());

    // Factory reset requires confirmation: select -> confirm screen, then #.
    let _ = hold_long(&mut p, KHASH, &mut t);
    for _ in 0..3 {
        let _ = tap(&mut p, K8, &mut t);
    }
    assert_eq!(p.menu.index(), 3);
    let _ = tap(&mut p, KHASH, &mut t);
    assert!(p.menu.is_confirming());
    assert_eq!(p.take_menu_action(), None);
    let _ = tap(&mut p, KHASH, &mut t);
    assert_eq!(p.take_menu_action(), Some(MenuAction::FactoryReset));

    // Reopen and close with *.
    let _ = hold_long(&mut p, KHASH, &mut t);
    let _ = tap(&mut p, KSTAR, &mut t);
    assert!(!p.menu.is_open());
    assert_eq!(p.take_menu_action(), None);
}

#[test]
fn toast_expires_and_any_key_dismisses_it() {
    let mut p = platform();
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.set_prompt(Prompt::None);
    p.show_message(MsgTag::PinUpdated, 100);
    assert_eq!(p.active_message(1_000), Some(MsgTag::PinUpdated));
    assert_eq!(p.active_message(2_100), None);

    // Expiry is noticed during a poll and bumps the generation.
    let before = p.ui_generation();
    p.set_time(2_100);
    assert!(matches!(p.poll_user(), UserEvent::None));
    assert!(p.ui_generation() != before);
    assert!(p.message.is_none());

    // A key press clears a live toast.
    p.show_message(MsgTag::NoBle, 3_000);
    let mut t = 3_100;
    let _ = tap(&mut p, K2, &mut t);
    assert!(p.message.is_none());
}

#[test]
fn present_flushes_only_on_change_and_retries_after_failure() {
    let mut p = platform();
    p.present(0, false);
    assert_eq!(p.renderer.display.flushes, 1);
    p.present(10, false);
    assert_eq!(p.renderer.display.flushes, 1);

    // State change bumps the generation -> one more flush.
    p.show_message(MsgTag::PinUpdated, 20);
    p.present(20, false);
    assert_eq!(p.renderer.display.flushes, 2);

    // Failed flush is retried after DISPLAY_RETRY_MS.
    p.renderer.display.fail_next = true;
    p.show_message(MsgTag::PinFailed, 30);
    p.present(30, false);
    assert_eq!(p.renderer.display.flushes, 2);
    assert_eq!(p.renderer.display.attempts, 3);
    p.present(30 + DISPLAY_RETRY_MS - 1, false);
    assert_eq!(p.renderer.display.attempts, 3);
    p.present(30 + DISPLAY_RETRY_MS, false);
    assert_eq!(p.renderer.display.flushes, 3);
    assert!(!p.renderer.pending_draw);
}

#[test]
fn led_follows_ui_view_blinks_and_wink() {
    let mut p = platform();
    // Touch over USB: slow blink (400 ms).
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.present(0, false);
    assert!(p.renderer.led.on);
    p.present(400, false);
    assert!(!p.renderer.led.on);
    p.present(800, false);
    assert!(p.renderer.led.on);

    // Touch over BLE: fast blink (120 ms).
    p.set_prompt(touch_prompt(TransportId::Ble));
    p.present(120, false);
    assert!(!p.renderer.led.on);
    p.present(240, false);
    assert!(p.renderer.led.on);

    // PIN prompt: solid.
    p.set_prompt(pin_prompt(PinPurpose::Verify));
    p.present(123, false);
    assert!(p.renderer.led.on);
    p.present(999, false);
    assert!(p.renderer.led.on);

    // WINK overrides the prompt pattern (80 ms).
    p.present(80, true);
    assert!(!p.renderer.led.on);
    p.present(160, true);
    assert!(p.renderer.led.on);
}

#[test]
fn fingerprint_confirms_and_rejects_touch_prompt() {
    let mut p = platform();
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.fingerprint.event = Some(FingerprintEvent::Rejected);
    assert!(matches!(p.poll_user(), UserEvent::Deny));
    p.set_prompt(touch_prompt(TransportId::Usb));
    p.fingerprint.event = Some(FingerprintEvent::Confirmed);
    assert!(matches!(p.poll_user(), UserEvent::Confirm));
    // Fingerprint never affects PIN entry.
    p.set_prompt(pin_prompt(PinPurpose::Verify));
    assert!(matches!(p.poll_user(), UserEvent::None));
}

#[test]
fn zero_fingerprint_default_is_silent() {
    let p = KeypadOledPlatform::new(
        FakeRandom,
        FakeButtons::default(),
        FakeKeypad::default(),
        FakeDisplay::default(),
        FakeLed::default(),
        NoFingerprint,
    );
    // Type-level check: default F parameter works with NoFingerprint.
    let _ = p.ui_view();
}
