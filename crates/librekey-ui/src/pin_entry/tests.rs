use super::*;

fn keys(e: &mut PinEntry, s: &str) -> (PinAction, bool) {
    let mut last = PinAction::None;
    for c in s.chars() {
        let k = match c {
            '0'..='9' => Key::from_index(match c {
                '1' => 0,
                '2' => 1,
                '3' => 2,
                '4' => 3,
                '5' => 4,
                '6' => 5,
                '7' => 6,
                '8' => 7,
                '9' => 8,
                '0' => 10,
                _ => unreachable!(),
            })
            .unwrap(),
            '*' => Key::KStar,
            '#' => Key::KHash,
            _ => unreachable!(),
        };
        last = e.handle_key(k, false, 8);
    }
    (last, !e.is_empty())
}

#[test]
fn digits_append_and_backspace_removes() {
    let mut e = PinEntry::new();
    assert_eq!(e.handle_key(Key::K1, false, 8), PinAction::Updated);
    assert_eq!(e.handle_key(Key::K2, false, 8), PinAction::Updated);
    assert_eq!(e.bytes(), b"12");
    assert_eq!(e.handle_key(Key::KStar, false, 8), PinAction::Updated);
    assert_eq!(e.bytes(), b"1");
    assert_eq!(e.handle_key(Key::KStar, false, 8), PinAction::Updated);
    assert_eq!(e.handle_key(Key::KStar, false, 8), PinAction::None);
    assert!(e.is_empty());
}

#[test]
fn submit_requires_min_length() {
    let mut e = PinEntry::new();
    assert_eq!(e.handle_key(Key::KHash, false, 8), PinAction::Incomplete);
    for c in "123".chars() {
        let mut b = [0u8; 4];
        let (_, _) = keys(&mut e, c.encode_utf8(&mut b));
    }
    assert_eq!(e.handle_key(Key::KHash, false, 8), PinAction::Incomplete);
    let (_, _) = keys(&mut e, "4");
    assert_eq!(e.handle_key(Key::KHash, false, 8), PinAction::Submit);
    assert_eq!(e.bytes(), b"1234");
}

#[test]
fn max_len_is_enforced() {
    let mut e = PinEntry::new();
    let (_, _) = keys(&mut e, "1234");
    assert_eq!(e.handle_key(Key::K5, false, 4), PinAction::None);
    assert_eq!(e.bytes(), b"1234");
    // max_len below MIN_PIN_LEN is clamped up to MIN_PIN_LEN.
    let mut e2 = PinEntry::new();
    let (_, _) = keys(&mut e2, "1234");
    assert_eq!(e2.handle_key(Key::K5, false, 2), PinAction::None);
}

#[test]
fn long_star_clears_and_long_hash_cancels() {
    let mut e = PinEntry::new();
    let (_, _) = keys(&mut e, "1234");
    assert_eq!(e.handle_key(Key::KStar, true, 8), PinAction::Updated);
    assert!(e.is_empty());
    assert_eq!(e.handle_key(Key::KStar, true, 8), PinAction::None);
    let (_, _) = keys(&mut e, "12");
    assert_eq!(e.handle_key(Key::KHash, true, 8), PinAction::Cancel);
}

#[test]
fn reset_zeroes_buffer() {
    let mut e = PinEntry::new();
    let (_, _) = keys(&mut e, "9876");
    e.reset();
    assert!(e.is_empty());
    assert_eq!(e.len(), 0);
}
