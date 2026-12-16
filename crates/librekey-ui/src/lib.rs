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

pub mod display;
pub mod keypad;
pub mod menu;
pub mod pin_entry;

pub use display::{
    page_header, render_idle, render_menu, render_message, render_pin, render_touch, DisplayBuffer,
    PinNotice, SSD1306_ADDR, SSD1306_INIT, SSD1306_PAGE_STRIDE,
};
pub use keypad::{Key, KeyEvent, KeypadScanner, DEBOUNCE_MS, LONG_PRESS_MS};
pub use menu::{Menu, MenuAction, MENU_ITEMS};
pub use pin_entry::{PinAction, PinEntry, MIN_PIN_LEN};