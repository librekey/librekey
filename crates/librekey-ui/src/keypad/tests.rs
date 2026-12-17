use super::*;

#[test]
fn key_index_mapping() {
    let expected = [
        Key::K1,
        Key::K2,
        Key::K3,
        Key::K4,
        Key::K5,
        Key::K6,
        Key::K7,
        Key::K8,
        Key::K9,
        Key::KStar,
        Key::K0,
        Key::KHash,
    ];
    for (i, k) in expected.iter().enumerate() {
        assert_eq!(Key::from_index(i as u8), Some(*k));
    }
    assert_eq!(Key::from_index(12), None);
    assert_eq!(Key::K7.digit(), Some(7));
    assert_eq!(Key::KHash.digit(), None);
    assert_eq!(Key::KStar.as_char(), '*');
}

#[test]
fn press_is_debounced_and_emitted_once() {
    let mut s = KeypadScanner::new();
    // Glitch shorter than DEBOUNCE_MS is ignored.
    assert_eq!(s.scan(1 << 4, 0), None);
    assert_eq!(s.scan(0, 10), None);
    assert_eq!(s.scan(0, 40), None);
    // Real press: stable after 15 ms, emitted on the next scan.
    assert_eq!(s.scan(1 << 4, 100), None);
    assert_eq!(s.scan(1 << 4, 110), None);
    assert_eq!(s.scan(1 << 4, 115), Some(KeyEvent::Pressed(Key::K5)));
    assert_eq!(s.scan(1 << 4, 130), None);
    assert_eq!(s.scan(1 << 4, 300), None);
    // Release needs debounce too, then re-press emits again.
    assert_eq!(s.scan(0, 400), None);
    assert_eq!(s.scan(0, 420), None);
    assert_eq!(s.scan(1 << 4, 500), None);
    assert_eq!(s.scan(1 << 4, 515), Some(KeyEvent::Pressed(Key::K5)));
    assert_eq!(s.scan(1 << 4, 530), None);
}

#[test]
fn long_press_fires_once_after_hold() {
    let mut s = KeypadScanner::new();
    let mask: u16 = 1 << 11; // #
    assert_eq!(s.scan(mask, 0), None);
    assert_eq!(s.scan(mask, 20), Some(KeyEvent::Pressed(Key::KHash)));
    assert_eq!(s.scan(mask, 400), None);
    assert_eq!(s.scan(mask, 720), Some(KeyEvent::LongPressed(Key::KHash)));
    assert_eq!(s.scan(mask, 900), None);
    assert_eq!(s.scan(mask, 2000), None);
}

#[test]
fn multi_key_is_ignored() {
    let mut s = KeypadScanner::new();
    assert_eq!(s.scan((1 << 0) | (1 << 1), 0), None);
    assert_eq!(s.scan((1 << 0) | (1 << 1), 50), None);
    assert_eq!(s.scan(1 << 0, 100), None);
    assert_eq!(s.scan(1 << 0, 120), Some(KeyEvent::Pressed(Key::K1)));
}
