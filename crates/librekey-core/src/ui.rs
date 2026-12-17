//! Pure-logic UI model: maps a [`Prompt`] to what a board should display.
//!
//! `UiView` is display-agnostic: two short ASCII text lines, an LED mode and
//! an optional beep. Boards render the lines with whatever font/display they
//! have (or just the LED for a screenless board). No protocol decision is
//! made here.

use crate::platform::{Operation, PinPurpose, Prompt, TransportId};

/// Maximum characters per UI line (including the NUL-free length).
pub const UI_LINE_LEN: usize = 21;

/// Fixed-capacity ASCII line.
#[derive(Clone, Copy)]
pub struct UiLine {
    buf: [u8; UI_LINE_LEN],
    len: u8,
}

impl UiLine {
    pub const fn empty() -> Self {
        Self {
            buf: [0; UI_LINE_LEN],
            len: 0,
        }
    }

    pub fn as_str(&self) -> &str {
        // Only ASCII is ever pushed.
        core::str::from_utf8(&self.buf[..self.len as usize]).unwrap_or("")
    }

    pub fn push_str(&mut self, s: &str) {
        for &b in s.as_bytes() {
            if self.len as usize >= UI_LINE_LEN {
                break;
            }
            self.buf[self.len as usize] = if b.is_ascii_graphic() || b == b' ' {
                b
            } else {
                b'?'
            };
            self.len += 1;
        }
    }

    pub fn push_u8(&mut self, mut v: u8) {
        if v >= 100 {
            let mut n = 0u8;
            let mut div = 100u8;
            while div > 0 {
                let d = v / div;
                if d != 0 || n > 0 {
                    let mut t = [0u8; 1];
                    t[0] = b'0' + d;
                    self.push_str(core::str::from_utf8(&t).unwrap_or(""));
                    n += 1;
                }
                v %= div;
                div /= 10;
            }
        } else if v >= 10 {
            let mut t = [0u8; 2];
            t[0] = b'0' + v / 10;
            t[1] = b'0' + v % 10;
            self.push_str(core::str::from_utf8(&t).unwrap_or(""));
        } else {
            let mut t = [0u8; 1];
            t[0] = b'0' + v;
            self.push_str(core::str::from_utf8(&t).unwrap_or(""));
        }
    }
}

/// LED animation requested by the current prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedMode {
    Off,
    /// Waiting for user confirmation on USB (slow blink).
    SlowBlink,
    /// Waiting for user confirmation on BLE (fast blink).
    FastBlink,
    /// Waiting for PIN entry (solid).
    Solid,
}

/// Rendered view of the current prompt.
#[derive(Clone, Copy)]
pub struct UiView {
    pub line1: UiLine,
    pub line2: UiLine,
    pub led: LedMode,
    pub beep: bool,
}

/// Target display capability the renderer is producing for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiProfile {
    /// Two-line text display (OLED/LCD).
    Display,
    /// No display: LED only.
    LedOnly,
}

fn transport_tag(t: TransportId) -> &'static str {
    match t {
        TransportId::Usb => "USB",
        TransportId::Ble => "BLE",
        TransportId::Nfc => "NFC",
        TransportId::Other(_) => "---",
    }
}

fn led_for_touch(t: TransportId) -> LedMode {
    match t {
        TransportId::Ble => LedMode::FastBlink,
        _ => LedMode::SlowBlink,
    }
}

/// Map a prompt to a [`UiView`]. `profile` hides text on screenless boards.
pub fn render(prompt: &Prompt<'_>, profile: UiProfile) -> UiView {
    let mut line1 = UiLine::empty();
    let mut line2 = UiLine::empty();
    let mut led = LedMode::Off;
    let mut beep = false;

    match *prompt {
        Prompt::None => {}
        Prompt::Touch {
            operation,
            rp_id,
            user_name,
            transport,
        } => {
            led = led_for_touch(transport);
            line1.push_str("[");
            line1.push_str(transport_tag(transport));
            line1.push_str("] ");
            match operation {
                Operation::MakeCredential => line1.push_str("Register?"),
                Operation::GetAssertion => line1.push_str("Sign in?"),
                Operation::Reset => line1.push_str("Factory reset?"),
            }
            beep = true;
            if let Some(rp) = rp_id {
                if !rp.is_empty() {
                    line2.push_str(rp);
                } else if let Some(u) = user_name
                    && !u.is_empty()
                {
                    line2.push_str(u);
                }
            }
        }
        Prompt::Pin {
            purpose,
            retries_left,
            transport,
            ..
        } => {
            led = LedMode::Solid;
            line1.push_str("[");
            line1.push_str(transport_tag(transport));
            line1.push_str("] ");
            match purpose {
                PinPurpose::SetFirst => line1.push_str("New PIN"),
                PinPurpose::ConfirmNew | PinPurpose::ChangeNewConfirm => {
                    line1.push_str("Repeat PIN")
                }
                PinPurpose::Verify => line1.push_str("Enter PIN"),
                PinPurpose::ChangeOld => line1.push_str("Old PIN"),
                PinPurpose::ChangeNew => line1.push_str("New PIN"),
            }
            if (purpose == PinPurpose::Verify || purpose == PinPurpose::ChangeOld)
                && retries_left <= 8
            {
                line2.push_str("Tries left: ");
                line2.push_u8(retries_left);
            }
        }
    }

    if profile == UiProfile::LedOnly {
        line1 = UiLine::empty();
        line2 = UiLine::empty();
    }
    UiView {
        line1,
        line2,
        led,
        beep,
    }
}
