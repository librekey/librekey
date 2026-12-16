//! Input devices: physical buttons and the matrix keypad.

/// Physical confirm / cancel buttons.
///
/// Implementations return the *active* state (pressed = `true`) with whatever
/// polarity and debounce hardware needs; the platform derives edges, long
/// presses and semantics.
pub trait Buttons {
    /// True while the confirm button is pressed/active.
    fn confirm(&mut self) -> bool;
    /// True while the cancel button is pressed/active.
    fn cancel(&mut self) -> bool;
}

/// 4x3 matrix keypad.
///
/// `scan` drives the rows and returns the 12-bit active mask
/// (`bit = row * 3 + col`, `1-9 * 0 #` order) expected by
/// [`librekey_ui::KeypadScanner`].
pub trait KeyMatrix {
    fn scan(&mut self) -> u16;
}
