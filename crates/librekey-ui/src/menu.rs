//! Local settings menu: Change PIN / Unpair BLE / [Language] / Factory reset.

use crate::keypad::Key;

/// Number of entries in the settings menu. The Language entry is only
/// present when the `zh` feature (English/Chinese switching) is enabled.
pub const MENU_ITEMS: usize = if cfg!(feature = "zh") { 4 } else { 3 };

/// Action requested by a menu key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    None,
    ChangePin,
    UnpairBle,
    ToggleLanguage,
    FactoryReset,
    Close,
}

/// Four-item settings menu (`Change PIN`, `Unpair BLE`, `Language`,
/// `Factory reset`). `2` = up, `8` = down, `#` = select, `*` (or any long
/// press) = back/close. Selecting `Factory reset` opens an in-menu
/// confirmation screen (`#` = confirm, `*` = cancel) so the destructive action
/// always needs two deliberate key presses. Labels are provided by
/// [`crate::i18n::menu_item`] in the active language.
#[derive(Debug, Clone)]
pub struct Menu {
    open: bool,
    index: u8,
    confirm_reset: bool,
}

impl Menu {
    pub const fn new() -> Self {
        Self { open: false, index: 0, confirm_reset: false }
    }

    pub fn open(&mut self) {
        self.open = true;
        self.index = 0;
        self.confirm_reset = false;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.confirm_reset = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// True while the factory-reset confirmation screen is shown.
    pub fn is_confirming(&self) -> bool {
        self.open && self.confirm_reset
    }

    pub fn index(&self) -> u8 {
        self.index
    }

    pub fn item_count(&self) -> u8 {
        MENU_ITEMS as u8
    }

    pub fn handle_key(&mut self, key: Key, long: bool) -> MenuAction {
        if !self.open {
            return MenuAction::None;
        }
        if long {
            self.close();
            return MenuAction::Close;
        }
        if self.confirm_reset {
            return match key {
                Key::KHash => {
                    self.close();
                    MenuAction::FactoryReset
                }
                Key::KStar | Key::K5 => {
                    self.confirm_reset = false;
                    MenuAction::None
                }
                _ => MenuAction::None,
            };
        }
        match key {
            Key::K2 => {
                self.index = self.index.saturating_sub(1);
                MenuAction::None
            }
            Key::K8 => {
                let max = (MENU_ITEMS - 1) as u8;
                if self.index < max {
                    self.index += 1;
                }
                MenuAction::None
            }
            Key::KHash => match self.index {
                0 => {
                    self.close();
                    MenuAction::ChangePin
                }
                1 => {
                    self.close();
                    MenuAction::UnpairBle
                }
                #[cfg(feature = "zh")]
                2 => {
                    self.close();
                    MenuAction::ToggleLanguage
                }
                _ => {
                    self.confirm_reset = true;
                    MenuAction::None
                }
            },
            Key::KStar | Key::K5 => {
                self.close();
                MenuAction::Close
            }
            _ => MenuAction::None,
        }
    }
}

impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_navigate_select() {
        let mut m = Menu::new();
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::None);
        m.open();
        assert!(m.is_open());
        assert_eq!(m.index(), 0);
        assert_eq!(m.handle_key(Key::K8, false), MenuAction::None);
        assert_eq!(m.index(), 1);
        assert_eq!(m.handle_key(Key::K8, false), MenuAction::None);
        for _ in 2..MENU_ITEMS {
            assert_eq!(m.handle_key(Key::K8, false), MenuAction::None);
        }
        let last = (MENU_ITEMS - 1) as u8;
        assert_eq!(m.index(), last);
        assert_eq!(m.handle_key(Key::K8, false), MenuAction::None);
        assert_eq!(m.index(), last);
        assert_eq!(m.handle_key(Key::K2, false), MenuAction::None);
        assert_eq!(m.index(), last - 1);
        #[cfg(feature = "zh")]
        {
            assert_eq!(m.handle_key(Key::KHash, false), MenuAction::ToggleLanguage);
            assert!(!m.is_open());
            m.open();
            assert_eq!(m.handle_key(Key::K8, false), MenuAction::None);
        }
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::UnpairBle);
        m.open();
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::ChangePin);
    }

    #[test]
    fn change_pin_and_back() {
        let mut m = Menu::new();
        m.open();
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::ChangePin);
        assert!(!m.is_open());
        m.open();
        assert_eq!(m.handle_key(Key::K2, false), MenuAction::None);
        assert_eq!(m.index(), 0);
        m.open();
        assert_eq!(m.handle_key(Key::KStar, false), MenuAction::Close);
        assert!(!m.is_open());
    }

    #[test]
    fn factory_reset_needs_confirmation() {
        let mut m = Menu::new();
        m.open();
        for _ in 1..MENU_ITEMS {
            assert_eq!(m.handle_key(Key::K8, false), MenuAction::None);
        }
        assert_eq!(m.index(), (MENU_ITEMS - 1) as u8);
        // First select only opens the confirmation screen.
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::None);
        assert!(m.is_open());
        assert!(m.is_confirming());
        // `*` cancels back to the menu without resetting.
        assert_eq!(m.handle_key(Key::KStar, false), MenuAction::None);
        assert!(m.is_open() && !m.is_confirming());
        // Confirm with `#` -> FactoryReset.
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::None);
        assert_eq!(m.handle_key(Key::KHash, false), MenuAction::FactoryReset);
        assert!(!m.is_open());
    }

    #[test]
    fn long_press_closes() {
        let mut m = Menu::new();
        m.open();
        assert_eq!(m.handle_key(Key::K8, true), MenuAction::Close);
        assert!(!m.is_open());
    }
}