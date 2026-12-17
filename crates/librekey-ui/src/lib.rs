//! Pure-logic board UI for LibreKey (no hardware access, `no_std`, no deps).
//!
//! The firmware feeds raw keypad/button state and timestamps into these
//! state machines and renders the resulting [`DisplayBuffer`] to an SSD1306
//! over I2C. Everything here is host-testable:
//!
//! * [`Key`] / [`KeypadScanner`]: 4x3 matrix keypad (`1-9 * 0 #`), debounce,
//!   short-press and long-press events.
//! * [`PinEntry`]: masked digit entry with `*` backspace, `#` submit,
//!   long-`*` clear, long-`#` cancel.
//! * [`Menu`]: idle long-`#` settings menu (Change PIN / Unpair BLE / Back).
//! * [`DisplayBuffer`]: 128x64 1-bit framebuffer with a 5x7 ASCII font and
//!   renderers for idle / touch / PIN / menu / message screens.

#![no_std]

pub mod cjk_font;
pub mod display;
pub mod i18n;
pub mod keypad;
pub mod menu;
pub mod pin_entry;

pub use display::{
    DisplayBuffer, PinNotice, SSD1306_ADDR, SSD1306_INIT, SSD1306_PAGE_STRIDE, page_header,
    render_idle, render_menu, render_message, render_pin, render_touch,
};
pub use i18n::{Lang, Text, TextBuf, tr};
pub use keypad::{DEBOUNCE_MS, Key, KeyEvent, KeypadScanner, LONG_PRESS_MS};
pub use menu::{MENU_ITEMS, Menu, MenuAction};
pub use pin_entry::{MIN_PIN_LEN, PinAction, PinEntry};
