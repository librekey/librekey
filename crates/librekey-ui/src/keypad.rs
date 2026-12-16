//! 4x3 matrix keypad scanner: physical key identity, debounce, long press.

/// Time a key state must stay unchanged before it is accepted.
pub const DEBOUNCE_MS: u64 = 15;
/// Hold time after which a pressed key emits [`KeyEvent::LongPressed`].
pub const LONG_PRESS_MS: u64 = 700;

/// Logical key on the `1..9, *, 0, #` phone keypad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    K1,
    K2,
    K3,
    K4,
    K5,
    K6,
    K7,
    K8,
    K9,
    KStar,
    K0,
    KHash,
}

impl Key {
    /// Map a row-major active bit index (`row * 3 + col`, 0..12) to a key.
    pub const fn from_index(index: u8) -> Option<Self> {
        Some(match index {
            0 => Key::K1,
            1 => Key::K2,
            2 => Key::K3,
            3 => Key::K4,
            4 => Key::K5,
            5 => Key::K6,
            6 => Key::K7,
            7 => Key::K8,
            8 => Key::K9,
            9 => Key::KStar,
            10 => Key::K0,
            11 => Key::KHash,
            _ => return None,
        })
    }

    /// Numeric value for digit keys.
    pub const fn digit(self) -> Option<u8> {
        Some(match self {
            Key::K0 => 0,
            Key::K1 => 1,
            Key::K2 => 2,
            Key::K3 => 3,
            Key::K4 => 4,
            Key::K5 => 5,
            Key::K6 => 6,
            Key::K7 => 7,
            Key::K8 => 8,
            Key::K9 => 9,
            Key::KStar | Key::KHash => return None,
        })
    }

    pub const fn as_char(self) -> char {
        match self {
            Key::K0 => '0',
            Key::K1 => '1',
            Key::K2 => '2',
            Key::K3 => '3',
            Key::K4 => '4',
            Key::K5 => '5',
            Key::K6 => '6',
            Key::K7 => '7',
            Key::K8 => '8',
            Key::K9 => '9',
            Key::KStar => '*',
            Key::KHash => '#',
        }
    }
}

/// Keypad event produced by [`KeypadScanner::scan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Pressed(Key),
    LongPressed(Key),
}

/// Debounced matrix scanner plus long-press detection.
///
/// The hardware layer performs the row/column scan and passes a 12-bit
/// active-low mask (bit `row * 3 + col` set = key closed). The scanner
/// accepts a new key only after the raw mask has been stable for
/// [`DEBOUNCE_MS`] and requires exactly one key to be down.
#[derive(Debug, Clone)]
pub struct KeypadScanner {
    raw_last: u16,
    raw_changed_ms: u64,
    stable: u16,
    current: Option<Key>,
    press_start_ms: u64,
    long_fired: bool,
}

impl KeypadScanner {
    pub const fn new() -> Self {
        Self {
            raw_last: 0,
            raw_changed_ms: 0,
            stable: 0,
            current: None,
            press_start_ms: 0,
            long_fired: false,
        }
    }

    fn single_key(mask: u16) -> Option<Key> {
        if mask.count_ones() != 1 {
            return None;
        }
        Key::from_index(mask.trailing_zeros() as u8)
    }

    /// Feed one raw matrix sample taken at `now_ms`.
    pub fn scan(&mut self, raw_active_mask: u16, now_ms: u64) -> Option<KeyEvent> {
        let raw = raw_active_mask & 0x0FFF;
        if raw != self.raw_last {
            self.raw_last = raw;
            self.raw_changed_ms = now_ms;
        }
        if now_ms.saturating_sub(self.raw_changed_ms) >= DEBOUNCE_MS {
            self.stable = raw;
        }

        let key_now = Self::single_key(self.stable);
        if key_now != self.current {
            // Release (or switch to another key) ends the previous press.
            if self.current.is_some() {
                self.current = None;
                self.long_fired = false;
            }
            if let Some(k) = key_now {
                self.current = Some(k);
                self.press_start_ms = now_ms;
                self.long_fired = false;
                return Some(KeyEvent::Pressed(k));
            }
            return None;
        }

        if let Some(k) = self.current {
            if !self.long_fired && now_ms.saturating_sub(self.press_start_ms) >= LONG_PRESS_MS {
                self.long_fired = true;
                return Some(KeyEvent::LongPressed(k));
            }
        }
        None
    }
}

impl Default for KeypadScanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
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
}