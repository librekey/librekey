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
