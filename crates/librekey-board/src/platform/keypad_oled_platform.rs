//! Full-featured board platform: 4x3 keypad + buttons + 128x64 display + LED
//! (+ optional fingerprint sensor).
//!
//! This is the hardware-agnostic state machine formerly living in the
//! CH32V203 firmware's `board.rs`, now parameterized over the peripheral
//! traits in [`crate::peripherals`]:
//!
//! * **Idle**: long-press `#` opens the settings menu (`Change PIN`,
//!   `Unpair BLE`, `Factory reset`, `Back`); in the menu `2`/`8` move, `#`
//!   selects, `*` back. `Factory reset` needs a second `#` on a confirmation
//!   screen (`*` cancels).
//! * **Touch prompt**: `#` or confirm button short = Confirm, `*` or cancel
//!   button = Deny, confirm held >= 1.5 s = Deny; a fingerprint `Confirmed`
//!   reading counts as Confirm and `Rejected` as Deny.
//! * **PIN prompt**: digits append, `*` backspace, `#` or confirm button
//!   submit, long `*` clear, long `#` / cancel / confirm held = Cancel.
//!
//! The main loop must call [`KeypadOledPlatform::set_time`] (or
//! [`KeypadOledPlatform::present`], which also updates the time) with the
//! current millisecond clock before polling the router, and call `present`
//! once per iteration to drive the LED pattern and flush changed display
//! pages (with retry on bus failure).

use librekey_core::platform::{
    Operation, PinBuffer, PinInput, PinPurpose, Prompt, Rng, TransportId, UiPlatform,
    UserEvent,
};
use librekey_core::ui::{self, LedMode, UiProfile, UiView};
use librekey_ui::{
    DisplayBuffer, Key, KeyEvent, KeypadScanner, Lang, Menu, MenuAction, PinAction, PinEntry,
    PinNotice, Text, render_idle, render_menu, render_message, render_pin, render_touch, tr,
};

use crate::peripherals::{
    Buttons, Display, Fingerprint, FingerprintEvent, KeyMatrix, Led, NoFingerprint,
};
use crate::random::RandomSource;

/// Confirm-button hold time for the "deny / cancel" long press.
pub const CONFIRM_HOLD_MS: u64 = 1_500;
/// How long a transient status message (toast) stays on screen.
pub const MESSAGE_MS: u64 = 2_000;
/// Delay before retrying a failed display flush.
pub const DISPLAY_RETRY_MS: u64 = 1_000;
const RP_MAX: usize = 32;
const USER_MAX: usize = 16;

/// Owned copy of the core prompt so the platform can render without holding
/// borrows into the engine.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnedPrompt {
    None,
    Touch {
        operation: Operation,
        rp_id: [u8; RP_MAX],
        rp_len: u8,
        user: [u8; USER_MAX],
        user_len: u8,
        transport: TransportId,
    },
    Pin {
        purpose: PinPurpose,
        retries_left: u8,
        min_len: u8,
        max_len: u8,
        transport: TransportId,
    },
}

/// Transient status toast shown on the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgTag {
    PinUpdated,
    PinFailed,
    PinNotSet,
    PinBlocked,
    Busy,
    NoBle,
    ResetDone,
    ResetFailed,
}

impl MsgTag {
    fn lines(self, lang: Lang) -> (&'static str, &'static str) {
        match self {
            MsgTag::PinUpdated => (tr(lang, Text::MsgPinUpdated1), tr(lang, Text::MsgPinUpdated2)),
            MsgTag::PinFailed => (tr(lang, Text::MsgPinFailed1), tr(lang, Text::MsgPinFailed2)),
            MsgTag::PinNotSet => (tr(lang, Text::MsgPinNotSet1), tr(lang, Text::MsgPinNotSet2)),
            MsgTag::PinBlocked => (tr(lang, Text::MsgPinBlocked1), tr(lang, Text::MsgPinBlocked2)),
            MsgTag::Busy => (tr(lang, Text::MsgBusy1), tr(lang, Text::MsgBusy2)),
            MsgTag::NoBle => (tr(lang, Text::MsgNoBle1), tr(lang, Text::MsgNoBle2)),
            MsgTag::ResetDone => (tr(lang, Text::MsgResetDone1), tr(lang, Text::MsgResetDone2)),
            MsgTag::ResetFailed => (tr(lang, Text::MsgResetFailed1), tr(lang, Text::MsgResetFailed2)),
        }
    }
}


const TRANSPORT_PREFIX_USB: &str = "[USB] ";
const TRANSPORT_PREFIX_BLE: &str = "[BLE] ";
const TRANSPORT_PREFIX_OTHER: &str = "[---] ";

fn transport_prefix(t: TransportId) -> &'static str {
    match t {
        TransportId::Usb => TRANSPORT_PREFIX_USB,
        TransportId::Ble => TRANSPORT_PREFIX_BLE,
        TransportId::Other(_) => TRANSPORT_PREFIX_OTHER,
    }
}

fn touch_label(lang: Lang, operation: Operation) -> &'static str {
    tr(
        lang,
        match operation {
            Operation::MakeCredential => Text::TouchRegister,
            Operation::GetAssertion => Text::TouchSignIn,
            Operation::Reset => Text::TouchReset,
        },
    )
}

fn pin_label(lang: Lang, purpose: PinPurpose) -> &'static str {
    tr(
        lang,
        match purpose {
            PinPurpose::SetFirst => Text::PinSet,
            PinPurpose::ConfirmNew | PinPurpose::ChangeNewConfirm => Text::PinRepeat,
            PinPurpose::Verify => Text::PinEnter,
            PinPurpose::ChangeOld => Text::PinOld,
            PinPurpose::ChangeNew => Text::PinSet,
        },
    )
}

#[derive(Clone, Copy)]
struct Message {
    tag: MsgTag,
    until_ms: u64,
}

/// Board platform built from a random source and the board's input, display,
/// LED and (optional) fingerprint peripherals.
pub struct KeypadOledPlatform<R, B, K, D, L, F = NoFingerprint> {
    random: R,
    buttons: B,
    keypad: K,
    display: D,
    led: L,
    fingerprint: F,
    time_ms: u64,
    scanner: KeypadScanner,
    confirm_down: bool,
    confirm_start_ms: u64,
    confirm_long_sent: bool,
    cancel_down: bool,
    prompt: OwnedPrompt,
    pin_entry: PinEntry,
    pin_notice: PinNotice,
    menu: Menu,
    menu_action: Option<MenuAction>,
    lang: Lang,
    message: Option<Message>,
    generation: u32,
    drawn_generation: u32,
    fb: DisplayBuffer,
    pending_draw: bool,
    retry_at: u64,
}

fn copy_str<const N: usize>(dst: &mut [u8; N], src: Option<&str>) -> u8 {
    let mut n = 0usize;
    if let Some(s) = src {
        for ch in s.chars() {
            let mut tmp = [0u8; 4];
            let enc = ch.encode_utf8(&mut tmp).as_bytes();
            if n + enc.len() > N {
                break;
            }
            dst[n..n + enc.len()].copy_from_slice(enc);
            n += enc.len();
        }
    }
    n as u8
}

fn split_event(ev: KeyEvent) -> (Key, bool) {
    match ev {
        KeyEvent::Pressed(k) => (k, false),
        KeyEvent::LongPressed(k) => (k, true),
    }
}

fn prompt_view(prompt: &OwnedPrompt) -> Prompt<'_> {
    match prompt {
        OwnedPrompt::None => Prompt::None,
        OwnedPrompt::Touch {
            operation,
            rp_id,
            rp_len,
            user,
            user_len,
            transport,
        } => {
            let rp = core::str::from_utf8(&rp_id[..*rp_len as usize])
                .ok()
                .filter(|s| !s.is_empty());
            let un = core::str::from_utf8(&user[..*user_len as usize])
                .ok()
                .filter(|s| !s.is_empty());
            Prompt::Touch {
                operation: *operation,
                rp_id: rp,
                user_name: un,
                transport: *transport,
            }
        }
        OwnedPrompt::Pin {
            purpose,
            retries_left,
            min_len,
            max_len,
            transport,
        } => Prompt::Pin {
            purpose: *purpose,
            retries_left: *retries_left,
            min_len: *min_len,
            max_len: *max_len,
            transport: *transport,
        },
    }
}

fn render_state(
    fb: &mut DisplayBuffer,
    prompt: &OwnedPrompt,
    menu: &Menu,
    pin_entry: &PinEntry,
    pin_notice: PinNotice,
    message: Option<Message>,
    now_ms: u64,
    lang: Lang,
) {
    if let Some(m) = message {
        if now_ms < m.until_ms {
            let (l1, l2) = m.tag.lines(lang);
            render_message(fb, l1, l2);
            return;
        }
    }
    match prompt {
        OwnedPrompt::None => {
            if menu.is_open() {
                render_menu(fb, menu, lang);
            } else {
                render_idle(fb, lang);
            }
        }
        OwnedPrompt::Touch {
            operation,
            rp_id,
            rp_len,
            user,
            user_len,
            transport,
        } => {
            let rp = core::str::from_utf8(&rp_id[..*rp_len as usize]).unwrap_or("");
            let un = core::str::from_utf8(&user[..*user_len as usize]).unwrap_or("");
            render_touch(
                fb,
                transport_prefix(*transport),
                touch_label(lang, *operation),
                rp,
                un,
                lang,
            );
        }
        OwnedPrompt::Pin { purpose, retries_left, transport, .. } => {
            let retries = if matches!(purpose, PinPurpose::Verify | PinPurpose::ChangeOld)
                && *retries_left <= 8
            {
                Some(*retries_left)
            } else {
                None
            };
            render_pin(
                fb,
                transport_prefix(*transport),
                pin_label(lang, *purpose),
                retries,
                pin_entry,
                pin_notice,
                lang,
            );
        }
    }
}

impl<R, B, K, D, L, F> KeypadOledPlatform<R, B, K, D, L, F>
where
    R: RandomSource,
    B: Buttons,
    K: KeyMatrix,
    D: Display,
    L: Led,
    F: Fingerprint,
{
    pub fn new(random: R, buttons: B, keypad: K, display: D, led: L, fingerprint: F) -> Self {
        Self {
            random,
            buttons,
            keypad,
            display,
            led,
            fingerprint,
            time_ms: 0,
            scanner: KeypadScanner::new(),
            confirm_down: false,
            confirm_start_ms: 0,
            confirm_long_sent: false,
            cancel_down: false,
            prompt: OwnedPrompt::None,
            pin_entry: PinEntry::new(),
            pin_notice: PinNotice::None,
            menu: Menu::new(),
            menu_action: None,
            lang: Lang::En,
            message: None,
            generation: 0,
            drawn_generation: u32::MAX,
            fb: DisplayBuffer::new(),
            pending_draw: false,
            retry_at: 0,
        }
    }

    /// Update the platform millisecond clock. Call before `Router::tick` /
    /// `Router::on_report` so keypad debounce, long-press and toast timing see
    /// the current time.
    pub fn set_time(&mut self, now_ms: u64) {
        self.time_ms = now_ms;
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Monotonic counter bumped whenever the screen content may have changed.
    pub fn ui_generation(&self) -> u32 {
        self.generation
    }

    /// Currently visible toast at `now_ms`, if any.
    pub fn active_message(&self, now_ms: u64) -> Option<MsgTag> {
        self.message
            .as_ref()
            .filter(|m| now_ms < m.until_ms)
            .map(|m| m.tag)
    }

    /// Show a transient status message for [`MESSAGE_MS`] (cleared early by
    /// any key press).
    pub fn show_message(&mut self, tag: MsgTag, now_ms: u64) {
        self.message = Some(Message { tag, until_ms: now_ms.saturating_add(MESSAGE_MS) });
        self.bump();
    }

    /// Take a pending menu command for the firmware task to execute.
    pub fn take_menu_action(&mut self) -> Option<MenuAction> {
        self.menu_action.take()
    }

    /// Active UI language.
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Switch the UI language immediately (used by the menu and tests).
    pub fn set_lang(&mut self, lang: Lang) {
        if self.lang != lang {
            self.lang = lang;
            self.bump();
        }
    }

    /// LED pattern for the current prompt (computed directly so firmware
    /// builds that only render localized text don't pull in the core
    /// English renderer).
    fn led_mode(&self) -> LedMode {
        match &self.prompt {
            OwnedPrompt::None => LedMode::Off,
            OwnedPrompt::Touch { transport, .. } => match transport {
                TransportId::Ble => LedMode::FastBlink,
                _ => LedMode::SlowBlink,
            },
            OwnedPrompt::Pin { .. } => LedMode::Solid,
        }
    }

    /// Current `UiModel` view (text lines for the display, LED pattern).
    pub fn ui_view(&self) -> UiView {
        ui::render(&prompt_view(&self.prompt), UiProfile::Display)
    }

    /// Draw the current state into `fb`. `now_ms` decides whether a toast is
    /// still visible.
    pub fn render(&self, fb: &mut DisplayBuffer, now_ms: u64) {
        render_state(
            fb,
            &self.prompt,
            &self.menu,
            &self.pin_entry,
            self.pin_notice,
            self.message,
            now_ms,
            self.lang,
        );
    }

    /// Drive the LED and the display for this iteration.
    ///
    /// `wink` is the CTAPHID WINK activity (flashes the LED at 80 ms). The
    /// display is flushed only when the UI generation changed or a previously
    /// failed flush is due for retry.
    pub fn present(&mut self, now_ms: u64, wink: bool) {
        self.time_ms = now_ms;
        let on = if wink {
            (now_ms / 80) % 2 == 0
        } else {
            match self.led_mode() {
                LedMode::Off => false,
                LedMode::Solid => true,
                LedMode::SlowBlink => (now_ms / 400) % 2 == 0,
                LedMode::FastBlink => (now_ms / 120) % 2 == 0,
            }
        };
        self.led.set(on);

        let due = self.generation != self.drawn_generation
            || (self.pending_draw && now_ms >= self.retry_at);
        if due {
            {
                let Self { fb, prompt, menu, pin_entry, pin_notice, message, lang, .. } = self;
                render_state(fb, prompt, menu, pin_entry, *pin_notice, *message, now_ms, *lang);
            }
            match self.display.flush(&self.fb) {
                Ok(()) => self.pending_draw = false,
                Err(()) => {
                    self.pending_draw = true;
                    self.retry_at = now_ms.saturating_add(DISPLAY_RETRY_MS);
                }
            }
            self.drawn_generation = self.generation;
        }
    }

    fn set_prompt_impl(&mut self, prompt: Prompt<'_>) {
        let new = match prompt {
            Prompt::None => OwnedPrompt::None,
            Prompt::Touch { operation, rp_id, user_name, transport } => {
                let mut rp_id_buf = [0u8; RP_MAX];
                let rp_len = copy_str(&mut rp_id_buf, rp_id);
                let mut user_buf = [0u8; USER_MAX];
                let user_len = copy_str(&mut user_buf, user_name);
                OwnedPrompt::Touch {
                    operation,
                    rp_id: rp_id_buf,
                    rp_len,
                    user: user_buf,
                    user_len,
                    transport,
                }
            }
            Prompt::Pin { purpose, retries_left, min_len, max_len, transport } => {
                OwnedPrompt::Pin { purpose, retries_left, min_len, max_len, transport }
            }
        };
        if new == self.prompt {
            return;
        }
        let entering_pin = matches!(new, OwnedPrompt::Pin { .. });
        let same_pin_purpose = match (&new, &self.prompt) {
            (OwnedPrompt::Pin { purpose: a, .. }, OwnedPrompt::Pin { purpose: b, .. }) => a == b,
            _ => false,
        };
        if entering_pin {
            // A new PIN entry (first prompt, purpose change, or retry after
            // the core cleared the prompt) always starts from an empty buffer.
            if !same_pin_purpose {
                self.pin_entry.reset();
            }
            self.pin_notice = PinNotice::None;
            self.menu.close();
        } else {
            self.pin_notice = PinNotice::None;
            if !matches!(new, OwnedPrompt::None) {
                self.menu.close();
            }
        }
        self.message = None;
        self.prompt = new;
        self.bump();
    }

    fn pin_submit(&mut self) -> UserEvent {
        let n = self.pin_entry.len();
        let mut raw = [0u8; 63];
        raw[..n].copy_from_slice(self.pin_entry.bytes());
        self.pin_entry.reset();
        self.pin_notice = PinNotice::None;
        self.bump();
        let ev = match PinBuffer::new(&raw[..n]) {
            Some(buf) => UserEvent::Pin(PinInput::Entered(buf)),
            None => UserEvent::Pin(PinInput::Cancel),
        };
        for b in raw.iter_mut() {
            // SAFETY: plain byte write kept from being optimized away.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        ev
    }

    fn pin_cancel(&mut self) -> UserEvent {
        self.pin_entry.reset();
        self.pin_notice = PinNotice::None;
        self.bump();
        UserEvent::Pin(PinInput::Cancel)
    }

    fn apply_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::None => {}
            MenuAction::ChangePin | MenuAction::UnpairBle | MenuAction::FactoryReset => {
                self.menu_action = Some(action);
            }
            MenuAction::ToggleLanguage => {
                self.lang = self.lang.toggle();
            }
            MenuAction::Close => {}
        }
        self.bump();
    }

    fn poll(&mut self, now: u64) -> UserEvent {
        let mut dirty = false;
        if let Some(m) = self.message {
            if now >= m.until_ms {
                self.message = None;
                dirty = true;
            }
        }

        let fingerprint = self.fingerprint.poll(now);

        // --- debounced physical buttons ----------------------------------
        let confirm = self.buttons.confirm();
        let confirm_edge = confirm && !self.confirm_down;
        let confirm_release = !confirm && self.confirm_down;
        if confirm_edge {
            self.confirm_down = true;
            self.confirm_start_ms = now;
            self.confirm_long_sent = false;
        } else if !confirm {
            self.confirm_down = false;
        }
        let long_now = confirm
            && self.confirm_down
            && !self.confirm_long_sent
            && now.saturating_sub(self.confirm_start_ms) >= CONFIRM_HOLD_MS;
        let short_release = confirm_release && !self.confirm_long_sent;

        let cancel = self.buttons.cancel();
        let cancel_edge = cancel && !self.cancel_down;
        self.cancel_down = cancel;

        // --- keypad --------------------------------------------------------
        let raw = self.keypad.scan();
        let key_ev = self.scanner.scan(raw, now);

        if dirty {
            self.bump();
        }

        // Any input dismisses a visible toast first.
        if self.message.is_some() && (confirm_edge || cancel_edge || key_ev.is_some()) {
            self.message = None;
            self.bump();
        }

        match self.prompt {
            OwnedPrompt::Pin { max_len, .. } => {
                if cancel_edge {
                    return self.pin_cancel();
                }
                if short_release {
                    if self.pin_entry.can_submit() {
                        return self.pin_submit();
                    }
                    self.pin_notice = PinNotice::TooShort;
                    self.bump();
                    return UserEvent::None;
                }
                if long_now {
                    self.confirm_long_sent = true;
                    return self.pin_cancel();
                }
                if let Some(ev) = key_ev {
                    let (key, long) = split_event(ev);
                    let cap = (max_len as usize).clamp(4, 63);
                    if !long && key.digit().is_some() && self.pin_entry.len() >= cap {
                        self.pin_notice = PinNotice::TooLong;
                        self.bump();
                        return UserEvent::None;
                    }
                    match self.pin_entry.handle_key(key, long, max_len) {
                        PinAction::None => {}
                        PinAction::Updated => {
                            self.pin_notice = PinNotice::None;
                            self.bump();
                        }
                        PinAction::Incomplete => {
                            self.pin_notice = PinNotice::TooShort;
                            self.bump();
                        }
                        PinAction::Submit => return self.pin_submit(),
                        PinAction::Cancel => return self.pin_cancel(),
                    }
                }
                UserEvent::None
            }
            OwnedPrompt::Touch { .. } => {
                if fingerprint == FingerprintEvent::Confirmed {
                    return UserEvent::Confirm;
                }
                if fingerprint == FingerprintEvent::Rejected || cancel_edge {
                    return UserEvent::Deny;
                }
                if short_release {
                    return UserEvent::Confirm;
                }
                if long_now {
                    self.confirm_long_sent = true;
                    return UserEvent::Deny;
                }
                if let Some(ev) = key_ev {
                    match ev {
                        KeyEvent::Pressed(Key::KHash) => return UserEvent::Confirm,
                        KeyEvent::Pressed(Key::KStar) | KeyEvent::LongPressed(Key::KStar) => {
                            return UserEvent::Deny;
                        }
                        _ => {}
                    }
                }
                UserEvent::None
            }
            OwnedPrompt::None => {
                if self.menu.is_open() {
                    if cancel_edge {
                        self.menu.close();
                        self.bump();
                        return UserEvent::None;
                    }
                    if short_release {
                        let action = self.menu.handle_key(Key::KHash, false);
                        self.apply_menu_action(action);
                        return UserEvent::None;
                    }
                    if long_now {
                        self.confirm_long_sent = true;
                        self.menu.close();
                        self.bump();
                        return UserEvent::None;
                    }
                    if let Some(ev) = key_ev {
                        let (key, long) = split_event(ev);
                        let action = self.menu.handle_key(key, long);
                        self.apply_menu_action(action);
                    }
                } else if let Some(KeyEvent::LongPressed(Key::KHash)) = key_ev {
                    self.menu.open();
                    self.bump();
                }
                UserEvent::None
            }
        }
    }
}

impl<R, B, K, D, L, F> Rng for KeypadOledPlatform<R, B, K, D, L, F>
where
    R: RandomSource,
    B: Buttons,
    K: KeyMatrix,
    D: Display,
    L: Led,
    F: Fingerprint,
{
    fn fill_random(&mut self, out: &mut [u8]) {
        self.random.fill_random(out);
    }
}

impl<R, B, K, D, L, F> UiPlatform for KeypadOledPlatform<R, B, K, D, L, F>
where
    R: RandomSource,
    B: Buttons,
    K: KeyMatrix,
    D: Display,
    L: Led,
    F: Fingerprint,
{
    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        self.set_prompt_impl(prompt);
    }

    fn poll_user(&mut self) -> UserEvent {
        self.poll(self.time_ms)
    }
}

#[cfg(test)]
mod tests {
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
        assert!(matches!(hold_long(&mut p, KHASH, &mut t), UserEvent::Pin(PinInput::Cancel)));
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
        assert_eq!(p.display.flushes, 1);
        p.present(10, false);
        assert_eq!(p.display.flushes, 1);

        // State change bumps the generation -> one more flush.
        p.show_message(MsgTag::PinUpdated, 20);
        p.present(20, false);
        assert_eq!(p.display.flushes, 2);

        // Failed flush is retried after DISPLAY_RETRY_MS.
        p.display.fail_next = true;
        p.show_message(MsgTag::PinFailed, 30);
        p.present(30, false);
        assert_eq!(p.display.flushes, 2);
        assert_eq!(p.display.attempts, 3);
        p.present(30 + DISPLAY_RETRY_MS - 1, false);
        assert_eq!(p.display.attempts, 3);
        p.present(30 + DISPLAY_RETRY_MS, false);
        assert_eq!(p.display.flushes, 3);
        assert!(!p.pending_draw);
    }

    #[test]
    fn led_follows_ui_view_blinks_and_wink() {
        let mut p = platform();
        // Touch over USB: slow blink (400 ms).
        p.set_prompt(touch_prompt(TransportId::Usb));
        p.present(0, false);
        assert!(p.led.on);
        p.present(400, false);
        assert!(!p.led.on);
        p.present(800, false);
        assert!(p.led.on);

        // Touch over BLE: fast blink (120 ms).
        p.set_prompt(touch_prompt(TransportId::Ble));
        p.present(120, false);
        assert!(!p.led.on);
        p.present(240, false);
        assert!(p.led.on);

        // PIN prompt: solid.
        p.set_prompt(pin_prompt(PinPurpose::Verify));
        p.present(123, false);
        assert!(p.led.on);
        p.present(999, false);
        assert!(p.led.on);

        // WINK overrides the prompt pattern (80 ms).
        p.present(80, true);
        assert!(!p.led.on);
        p.present(160, true);
        assert!(p.led.on);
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
}
