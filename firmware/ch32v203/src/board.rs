//! CH32V203 reference-board support: keypad matrix, SSD1306 OLED and the
//! `Platform` implementation that turns them into semantic user events.
//!
//! Board wiring (see `docs/ch32v203.md` § Board UI):
//!   * 4x3 matrix keypad: rows PC0..PC3 (drive low one at a time, idle high),
//!     columns PC4..PC6 (input, pull-up; low = pressed)
//!   * SSD1306 128x64 OLED on I2C1 remapped: SCL = PB8, SDA = PB9, 400 kHz
//!   * confirm button PA0 (active high, pull-down), cancel button PA2
//!   * status LED PC13 (active low), owned by `main`

use ch32_hal as hal;
use hal::gpio::{Input, Level, Output, Pull, Speed};
use hal::i2c::{self, I2c};
use hal::mode::Blocking;
use hal::peripherals::{I2C1, PA0, PA2, PB8, PB9, PC0, PC1, PC2, PC3, PC4, PC5, PC6};
use hal::time::Hertz;
use hal::Peri;
use librekey_ch32v203::Entropy;
use librekey_core::platform::{
    Operation, PinBuffer, PinInput, PinPurpose, Platform, Prompt, TransportId, UserEvent,
};
use librekey_core::ui::{self, UiProfile, UiView};
use librekey_ui::{
    page_header, render_idle, render_menu, render_message, render_pin, render_touch, DisplayBuffer,
    Key, KeyEvent, KeypadScanner, Menu, MenuAction, PinAction, PinEntry, PinNotice, SSD1306_ADDR,
    SSD1306_INIT, SSD1306_PAGE_STRIDE,
};

/// Confirm-button hold time for the "deny / cancel" long press.
pub const CONFIRM_HOLD_MS: u64 = 1_500;
/// How long a transient status message (toast) stays on screen.
const MESSAGE_MS: u64 = 2_000;
const RP_MAX: usize = 32;
const USER_MAX: usize = 16;

/// 4x3 keypad matrix (rows PC0..PC3, columns PC4..PC6).
///
/// Layout:
/// ```text
///  1 2 3      PC0
///  4 5 6      PC1
///  7 8 9      PC2
///  * 0 #      PC3
///   ^ ^ ^
///  PC4 PC5 PC6
/// ```
pub struct KeypadHw<'d> {
    rows: [Output<'d>; 4],
    cols: [Input<'d>; 3],
}

impl<'d> KeypadHw<'d> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        row0: Peri<'d, PC0>,
        row1: Peri<'d, PC1>,
        row2: Peri<'d, PC2>,
        row3: Peri<'d, PC3>,
        col0: Peri<'d, PC4>,
        col1: Peri<'d, PC5>,
        col2: Peri<'d, PC6>,
    ) -> Self {
        Self {
            rows: [
                Output::new(row0, Level::High, Speed::Low),
                Output::new(row1, Level::High, Speed::Low),
                Output::new(row2, Level::High, Speed::Low),
                Output::new(row3, Level::High, Speed::Low),
            ],
            cols: [
                Input::new(col0, Pull::Up),
                Input::new(col1, Pull::Up),
                Input::new(col2, Pull::Up),
            ],
        }
    }

    /// Scan the matrix once; returns the 12-bit active mask
    /// (`bit = row * 3 + col`).
    pub fn scan(&mut self) -> u16 {
        let mut mask = 0u16;
        for (r, row) in self.rows.iter_mut().enumerate() {
            row.set_low();
            // Let the column pull-ups settle (~microseconds).
            for _ in 0..400 {
                core::hint::black_box(0u32);
            }
            for (c, col) in self.cols.iter().enumerate() {
                if col.is_low() {
                    mask |= 1 << (r * 3 + c);
                }
            }
            row.set_high();
        }
        mask
    }
}

/// Blocking SSD1306 driver over I2C1. Only pages that differ from the last
/// successfully flushed framebuffer are sent.
pub struct Ssd1306<'d> {
    i2c: I2c<'d, I2C1, Blocking>,
    shadow: DisplayBuffer,
    ready: bool,
}

impl<'d> Ssd1306<'d> {
    pub fn new(peri: Peri<'d, I2C1>, scl: Peri<'d, PB8>, sda: Peri<'d, PB9>) -> Self {
        // Short bus timeout: a missing/unresponsive OLED must not stall the
        // 5 ms USB ticker for a full second.
        let mut cfg = i2c::Config::default();
        cfg.timeout = embassy_time::Duration::from_millis(20);
        let i2c = I2c::new_blocking::<1>(peri, scl, sda, Hertz::khz(400), cfg);
        Self { i2c, shadow: DisplayBuffer::new(), ready: false }
    }

    /// Send the SSD1306 power-on command list. Safe to call again after an
    /// error (the controller is re-initialised lazily by `flush`).
    pub fn init(&mut self) -> Result<(), i2c::Error> {
        let mut buf = [0x00u8; 1 + SSD1306_INIT.len()];
        buf[1..].copy_from_slice(SSD1306_INIT);
        self.i2c.blocking_write(SSD1306_ADDR, &buf)?;
        self.ready = true;
        self.shadow = DisplayBuffer::new();
        Ok(())
    }

    /// Push changed pages to the display. When the panel is missing or the
    /// bus errors the call returns `Err` and the shadow is left unchanged so
    /// the next flush retries.
    pub fn flush(&mut self, fb: &DisplayBuffer) -> Result<(), i2c::Error> {
        if !self.ready {
            self.init()?;
        }
        let mut buf = [0u8; 1 + SSD1306_PAGE_STRIDE];
        for page in 0..8usize {
            if !fb.page_differs(page, &self.shadow) {
                continue;
            }
            self.i2c.blocking_write(SSD1306_ADDR, &page_header(page as u8))?;
            buf[0] = 0x40;
            buf[1..].copy_from_slice(fb.page(page));
            self.i2c.blocking_write(SSD1306_ADDR, &buf)?;
            self.shadow.copy_page_from(page, fb);
        }
        Ok(())
    }
}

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

/// Transient status toast.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MsgTag {
    PinUpdated,
    PinFailed,
    PinNotSet,
    PinBlocked,
    Busy,
    NoBle,
}

impl MsgTag {
    fn lines(self) -> (&'static str, &'static str) {
        match self {
            MsgTag::PinUpdated => ("PIN UPDATED", "Press any key"),
            MsgTag::PinFailed => ("PIN CHANGE", "FAILED"),
            MsgTag::PinNotSet => ("NO PIN SET", "Set via host"),
            MsgTag::PinBlocked => ("PIN BLOCKED", "Reset device"),
            MsgTag::Busy => ("BUSY", "Try again"),
            MsgTag::NoBle => ("NO BLE", "Not paired"),
        }
    }
}
#[derive(Clone, Copy)]
struct Message {
    tag: MsgTag,
    until_ms: u64,
}

/// Board platform: entropy + buttons + keypad + OLED state.
///
/// Controls (screen + 4x3 keypad):
/// * Idle: long-press `#` opens the settings menu (`Change PIN`,
///   `Unpair BLE`, `Back`). In the menu `2`/`8` move, `#` selects, `*` back.
/// * Touch prompt: `#` or PA0 short = Confirm, `*` or PA2 = Deny,
///   PA0 held >= 1.5 s = Deny.
/// * PIN prompt: digits append, `*` backspace, `#` or PA0 submit,
///   long `*` clear, long `#` / PA2 / PA0 held = Cancel.
pub struct BoardPlatform<'d> {
    entropy: Entropy,
    confirm: Input<'d>,
    cancel: Input<'d>,
    keypad: KeypadHw<'d>,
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
    message: Option<Message>,
    generation: u32,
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

impl<'d> BoardPlatform<'d> {
    pub fn new(
        entropy: Entropy,
        confirm: Peri<'d, PA0>,
        cancel: Peri<'d, PA2>,
        keypad: KeypadHw<'d>,
    ) -> Self {
        Self {
            entropy,
            confirm: Input::new(confirm, Pull::Down),
            cancel: Input::new(cancel, Pull::Down),
            keypad,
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
            message: None,
            generation: 0,
        }
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Monotonic counter bumped whenever the screen content may have changed.
    pub fn ui_generation(&self) -> u32 {
        self.generation
    }

    fn active_message(&self, now_ms: u64) -> Option<MsgTag> {
        self.message.as_ref().filter(|m| now_ms < m.until_ms).map(|m| m.tag)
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

    /// Build a borrowing [`Prompt`] view of the owned prompt for `UiModel`.
    fn as_prompt(&self) -> Prompt<'_> {
        match &self.prompt {
            OwnedPrompt::None => Prompt::None,
            OwnedPrompt::Touch {
                operation,
                rp_id,
                rp_len,
                user,
                user_len,
                transport,
            } => {
                let rp = core::str::from_utf8(&rp_id[..*rp_len as usize]).ok().filter(|s| !s.is_empty());
                let un = core::str::from_utf8(&user[..*user_len as usize]).ok().filter(|s| !s.is_empty());
                Prompt::Touch {
                    operation: *operation,
                    rp_id: rp,
                    user_name: un,
                    transport: *transport,
                }
            }
            OwnedPrompt::Pin { purpose, retries_left, min_len, max_len, transport } => Prompt::Pin {
                purpose: *purpose,
                retries_left: *retries_left,
                min_len: *min_len,
                max_len: *max_len,
                transport: *transport,
            },
        }
    }

    /// Current `UiModel` view (used for the LED pattern).
    pub fn ui_view(&self) -> UiView {
        ui::render(&self.as_prompt(), UiProfile::Display)
    }

    /// Draw the current state into `fb`. `now_ms` decides whether a toast is
    /// still visible.
    pub fn render(&self, fb: &mut DisplayBuffer, now_ms: u64) {
        if let Some(tag) = self.active_message(now_ms) {
            let (l1, l2) = tag.lines();
            render_message(fb, l1, l2);
            return;
        }
        match &self.prompt {
            OwnedPrompt::None => {
                if self.menu.is_open() {
                    render_menu(fb, &self.menu);
                } else {
                    render_idle(fb);
                }
            }
            OwnedPrompt::Touch { .. } => {
                let view = self.ui_view();
                render_touch(fb, view.line1.as_str(), view.line2.as_str());
            }
            OwnedPrompt::Pin { .. } => {
                let view = self.ui_view();
                render_pin(
                    fb,
                    view.line1.as_str(),
                    view.line2.as_str(),
                    &self.pin_entry,
                    self.pin_notice,
                );
            }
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
            Prompt::Pin { purpose, retries_left, min_len, max_len, transport } => OwnedPrompt::Pin {
                purpose,
                retries_left,
                min_len,
                max_len,
                transport,
            },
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
            MenuAction::ChangePin | MenuAction::UnpairBle => {
                self.menu_action = Some(action);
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

        // --- debounced physical buttons ----------------------------------
        let confirm = self.confirm.is_high();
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

        let cancel = self.cancel.is_high();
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
                if cancel_edge {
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

impl Platform for BoardPlatform<'_> {
    fn fill_random(&mut self, out: &mut [u8]) {
        self.entropy.fill(out);
    }

    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        self.set_prompt_impl(prompt);
    }

    fn poll_user(&mut self) -> UserEvent {
        self.poll(now_ms())
    }
}

/// Monotonic millisecond timebase from `embassy-time`.
pub fn now_ms() -> u64 {
    embassy_time::Instant::now().as_millis()
}
