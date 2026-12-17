//! SSD1306 128x64 1-bit framebuffer, 5x7 ASCII font and screen renderers.
//!
//! The framebuffer layout matches SSD1306 page addressing: 8 pages of
//! 128 bytes, bit 0 of each byte is the top pixel of the page. The I2C driver
//! only needs to send [`SSD1306_INIT`] once, then for each dirty page a
//! write of `[page_header, 0x40, 128 data bytes]` (the header is 4 bytes:
//! `[0x00, 0xB0|page, 0x00, 0x10]`, the data write is prefixed by `0x40`).

#[cfg(feature = "zh")]
use crate::cjk_font;
use crate::i18n::{tr, Lang, Text};
use crate::menu::Menu;
use crate::pin_entry::PinEntry;

/// Default 7-bit I2C address of a 0.96" SSD1306 module (SA0 = 0).
pub const SSD1306_ADDR: u8 = 0x3C;
/// Bytes in one SSD1306 page.
pub const SSD1306_PAGE_STRIDE: usize = 128;
/// SSD1306 initialisation command bytes (each sent with control byte `0x00`).
///
/// 128x64, internal charge pump, horizontal addressing, normal orientation.
pub const SSD1306_INIT: &[u8] = &[
    0xAE, // display off
    0xD5, 0x80, // clock div
    0xA8, 0x3F, // multiplex 64
    0xD3, 0x00, // display offset 0
    0x40, // start line 0
    0x8D, 0x14, // charge pump on
    0x20, 0x00, // horizontal addressing
    0xA1, // segment remap
    0xC8, // COM scan dec
    0xDA, 0x12, // COM pins
    0x81, 0xCF, // contrast
    0xD9, 0xF1, // precharge
    0xDB, 0x40, // VCOMH
    0xA4, // resume from RAM
    0xA6, // normal (not inverted)
    0x2E, // deactivate scroll
    0xAF, // display on
];

/// Command header selecting `page` (0..8) with column address 0.
/// `B0..B7` = page start, `00` = low column nibble 0, `10` = high nibble 0.
pub const fn page_header(page: u8) -> [u8; 4] {
    [0x00, 0xB0 | (page & 0x07), 0x00, 0x10]
}

/// Extra on-screen note after a rejected submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinNotice {
    None,
    TooShort,
    TooLong,
}

/// 128x64 monochrome framebuffer.
#[derive(Clone)]
pub struct DisplayBuffer {
    pages: [[u8; SSD1306_PAGE_STRIDE]; 8],
}

impl DisplayBuffer {
    pub const fn new() -> Self {
        Self { pages: [[0u8; SSD1306_PAGE_STRIDE]; 8] }
    }

    pub fn clear(&mut self) {
        self.pages = [[0u8; SSD1306_PAGE_STRIDE]; 8];
    }

    pub fn page(&self, page: usize) -> &[u8; SSD1306_PAGE_STRIDE] {
        &self.pages[page]
    }

    /// Raw page data (8 pages x 128 bytes), ready to send after `0x40`.
    pub fn pages(&self) -> &[[u8; SSD1306_PAGE_STRIDE]; 8] {
        &self.pages
    }

    pub fn page_differs(&self, page: usize, other: &Self) -> bool {
        self.pages[page] != other.pages[page]
    }

    /// Copy one 128-byte page from `other` (used by the display driver to
    /// update its shadow framebuffer without a full-buffer temporary).
    pub fn copy_page_from(&mut self, page: usize, other: &Self) {
        self.pages[page].copy_from_slice(&other.pages[page]);
    }

    pub fn set_pixel(&mut self, x: i32, y: i32, on: bool) {
        if x < 0 || y < 0 || x >= 128 || y >= 64 {
            return;
        }
        let px = x as usize;
        let py = y as usize;
        let mask = 1u8 << (py & 7);
        if on {
            self.pages[py >> 3][px] |= mask;
        } else {
            self.pages[py >> 3][px] &= !mask;
        }
    }

    pub fn get_pixel(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= 128 || y >= 64 {
            return false;
        }
        let px = x as usize;
        let py = y as usize;
        self.pages[py >> 3][px] & (1u8 << (py & 7)) != 0
    }

    /// Horizontal advance for one character: 6 px per ASCII glyph, 12 px per
    /// CJK glyph, multiplied by `scale`.
    pub fn char_advance(ch: char, scale: i32) -> i32 {
        #[cfg(feature = "zh")]
        if !ch.is_ascii() {
            return 12 * scale;
        }
        let _ = ch;
        6 * scale
    }

    /// Draw one character with the 5x7 ASCII font or the bundled 12x12 CJK
    /// subset, scaled by `scale` (1 or 2). Unknown non-ASCII characters fall
    /// back to `?`. Returns the x position after the glyph.
    pub fn draw_char(&mut self, x: i32, y: i32, ch: char, scale: i32) -> i32 {
        let scale = if scale < 1 { 1 } else { scale };
        #[cfg(feature = "zh")]
        if !ch.is_ascii() {
            if let Some(rows) = cjk_font::glyph(ch) {
                for (row, bits) in rows.iter().enumerate() {
                    for col in 0..12i32 {
                        if bits & (1u16 << col) != 0 {
                            let px = x + col * scale;
                            let py = y + row as i32 * scale;
                            for dx in 0..scale {
                                for dy in 0..scale {
                                    self.set_pixel(px + dx, py + dy, true);
                                }
                            }
                        }
                    }
                }
                return x + 12 * scale;
            }
            return self.draw_char(x, y, '?', scale) + 6 * scale;
        }
        let cols = glyph(ch);
        for (ci, bits) in cols.iter().enumerate() {
            for row in 0..8i32 {
                if bits & (1u8 << row) != 0 {
                    let px = x + ci as i32 * scale;
                    let py = y + row * scale;
                    for dx in 0..scale {
                        for dy in 0..scale {
                            self.set_pixel(px + dx, py + dy, true);
                        }
                    }
                }
            }
        }
        x + 6 * scale
    }

    /// Draw a UTF-8 string (ASCII + CJK subset) clipped to the 128-pixel width.
    pub fn draw_str(&mut self, x: i32, y: i32, s: &str, scale: i32) -> i32 {
        let mut cx = x;
        let scale = if scale < 1 { 1 } else { scale };
        for ch in s.chars() {
            if cx >= 128 {
                break;
            }
            cx = self.draw_char(cx, y, ch, scale);
        }
        cx
    }

    /// Pixel width of `s` at `scale` (glyph advance minus trailing gap).
    pub fn text_width(s: &str, scale: i32) -> i32 {
        let mut w = -scale;
        for ch in s.chars() {
            w += Self::char_advance(ch, scale);
        }
        if s.is_empty() { 0 } else { w }
    }

    pub fn draw_str_centered(&mut self, y: i32, s: &str, scale: i32) {
        let w = Self::text_width(s, scale);
        let x = (128 - w) / 2;
        self.draw_str(x.max(0), y, s, scale);
    }
}

impl Default for DisplayBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the 5x7 glyph as 5 column bytes (bit 0 = top row). Lowercase input
/// is folded to uppercase; unsupported characters render as `?`.
pub fn glyph(ch: char) -> [u8; 5] {
    let c = ch.to_ascii_uppercase();
    match c {
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00],
        '#' => [0x14, 0x7F, 0x14, 0x7F, 0x14],
        '*' => [0x14, 0x08, 0x3E, 0x08, 0x14],
        '+' => [0x08, 0x08, 0x3E, 0x08, 0x08],
        '-' => [0x08, 0x08, 0x08, 0x08, 0x08],
        '.' => [0x00, 0x00, 0x60, 0x00, 0x00],
        '0' => [0x3E, 0x51, 0x49, 0x45, 0x3E],
        '1' => [0x00, 0x42, 0x7F, 0x40, 0x00],
        '2' => [0x42, 0x61, 0x51, 0x49, 0x46],
        '3' => [0x21, 0x41, 0x45, 0x4B, 0x31],
        '4' => [0x18, 0x14, 0x12, 0x7F, 0x10],
        '5' => [0x27, 0x45, 0x45, 0x45, 0x39],
        '6' => [0x3C, 0x4A, 0x49, 0x49, 0x30],
        '7' => [0x01, 0x71, 0x09, 0x05, 0x03],
        '8' => [0x36, 0x49, 0x49, 0x49, 0x36],
        '9' => [0x06, 0x49, 0x49, 0x29, 0x1E],
        ':' => [0x00, 0x36, 0x36, 0x00, 0x00],
        '?' => [0x02, 0x01, 0x51, 0x09, 0x06],
        'A' => [0x7E, 0x11, 0x11, 0x11, 0x7E],
        'B' => [0x7F, 0x49, 0x49, 0x49, 0x36],
        'C' => [0x3E, 0x41, 0x41, 0x41, 0x22],
        'D' => [0x7F, 0x41, 0x41, 0x22, 0x1C],
        'E' => [0x7F, 0x49, 0x49, 0x49, 0x41],
        'F' => [0x7F, 0x09, 0x09, 0x09, 0x01],
        'G' => [0x3E, 0x41, 0x49, 0x49, 0x7A],
        'H' => [0x7F, 0x08, 0x08, 0x08, 0x7F],
        'I' => [0x00, 0x41, 0x7F, 0x41, 0x00],
        'J' => [0x20, 0x40, 0x41, 0x3F, 0x01],
        'K' => [0x7F, 0x08, 0x14, 0x22, 0x41],
        'L' => [0x7F, 0x40, 0x40, 0x40, 0x40],
        'M' => [0x7F, 0x02, 0x0C, 0x02, 0x7F],
        'N' => [0x7F, 0x04, 0x08, 0x10, 0x7F],
        'O' => [0x3E, 0x41, 0x41, 0x41, 0x3E],
        'P' => [0x7F, 0x09, 0x09, 0x09, 0x06],
        'Q' => [0x3E, 0x41, 0x51, 0x21, 0x5E],
        'R' => [0x7F, 0x09, 0x19, 0x29, 0x46],
        'S' => [0x46, 0x49, 0x49, 0x49, 0x31],
        'T' => [0x01, 0x01, 0x7F, 0x01, 0x01],
        'U' => [0x3F, 0x40, 0x40, 0x40, 0x3F],
        'V' => [0x1F, 0x20, 0x40, 0x20, 0x1F],
        'W' => [0x3F, 0x40, 0x38, 0x40, 0x3F],
        'X' => [0x63, 0x14, 0x08, 0x14, 0x63],
        'Y' => [0x07, 0x08, 0x70, 0x08, 0x07],
        'Z' => [0x61, 0x51, 0x49, 0x45, 0x43],
        _ => [0x02, 0x01, 0x51, 0x09, 0x06], // '?'
    }
}

fn has_cjk(s: &str) -> bool {
    #[cfg(feature = "zh")]
    {
        s.as_bytes().iter().any(|&b| b & 0x80 != 0)
    }
    #[cfg(not(feature = "zh"))]
    {
        let _ = s;
        false
    }
}

fn top_y(s: &str, ascii_y: i32, cjk_y: i32) -> i32 {
    if has_cjk(s) { cjk_y } else { ascii_y }
}

/// Idle screen: product name and the menu hint.
pub fn render_idle(fb: &mut DisplayBuffer, lang: Lang) {
    fb.clear();
    fb.draw_str_centered(2, "LibreKey", 2);
    let passkey = tr(lang, Text::Passkey);
    fb.draw_str_centered(top_y(passkey, 26, 24), passkey, 1);
    let hint = tr(lang, Text::IdleHint);
    fb.draw_str_centered(top_y(hint, 50, 48), hint, 1);
}

/// Touch confirmation screen (WYSIWYS): operation title, relying party (up to
/// two 21-character lines) and user name on separate lines so both stay
/// visible for the decision. Margins are sized for the 12px CJK line height
/// as well as the 7px ASCII font.
pub fn render_touch(
    fb: &mut DisplayBuffer,
    prefix: &str,
    title: &str,
    rp_id: &str,
    user: &str,
    lang: Lang,
) {
    fb.clear();
    let y = if has_cjk(title) { 0 } else { 3 };
    draw_centered_parts(fb, y, prefix, title);
    let _ = lang;
    if !rp_id.is_empty() {
        let (rp1, rp2, ell) = split_two_lines(rp_id, 21);
        if !rp1.is_empty() {
            fb.draw_str_centered(12, rp1, 1);
        }
        if !rp2.is_empty() {
            if ell {
                draw_centered_with_ellipsis(fb, 20, rp2);
            } else {
                fb.draw_str_centered(20, rp2, 1);
            }
        }
    }
    if !user.is_empty() {
        let (u1, _, _) = split_two_lines(user, 21);
        fb.draw_str_centered(28, u1, 1);
    }
    let confirm = tr(lang, Text::TouchConfirm);
    fb.draw_str_centered(top_y(confirm, 43, 40), confirm, 1);
    let deny = tr(lang, Text::TouchDeny);
    fb.draw_str_centered(top_y(deny, 54, 52), deny, 1);
}

fn byte_at_char(s: &str, n: usize) -> Option<usize> {
    if n == 0 {
        return Some(0);
    }
    s.char_indices().nth(n).map(|(i, _)| i)
}

/// Split text into up to two lines of `width` characters. `ell` is true when
/// the text did not fit and the caller should append `..` to the second line.
fn split_two_lines(s: &str, width: usize) -> (&str, &str, bool) {
    let Some(cut) = byte_at_char(s, width) else {
        return (s, "", false);
    };
    let line1 = &s[..cut];
    let rest = &s[cut..];
    match byte_at_char(rest, width) {
        Some(_) => {
            let cut2 = byte_at_char(rest, width.saturating_sub(2)).unwrap_or(rest.len());
            (line1, &rest[..cut2], true)
        }
        None => (line1, rest, false),
    }
}

fn draw_centered_parts(fb: &mut DisplayBuffer, y: i32, a: &str, b: &str) {
    let wa = DisplayBuffer::text_width(a, 1);
    let wb = DisplayBuffer::text_width(b, 1);
    let gap = if wa > 0 && wb > 0 { 1 } else { 0 };
    let mut x = ((128 - (wa + gap + wb)) / 2).max(0);
    if !a.is_empty() {
        x = fb.draw_str(x, y, a, 1);
        x += gap;
    }
    fb.draw_str(x, y, b, 1);
}


fn draw_centered_with_ellipsis(fb: &mut DisplayBuffer, y: i32, s: &str) {
    let n = s.chars().count() as i32 + 2;
    let x = (128 - n * 6) / 2;
    let x = fb.draw_str(x, y, s, 1);
    fb.draw_str(x, y, "..", 1);
}

/// Onboard PIN entry screen: title, optional sub-line (e.g. retries),
/// masked digits and key hints.
pub fn render_pin(
    fb: &mut DisplayBuffer,
    prefix: &str,
    title: &str,
    retries_left: Option<u8>,
    entry: &PinEntry,
    notice: PinNotice,
    lang: Lang,
) {
    fb.clear();
    let title_y = if has_cjk(title) { 0 } else { 2 };
    draw_centered_parts(fb, title_y, prefix, title);
    if let Some(retries) = retries_left {
        let label = tr(lang, Text::PinTriesLeft);
        // PIN retries are capped at 8 (MAX_PIN_RETRIES); clamp defensively.
        let digit = [b'0' + retries.min(9)];
        let digits = core::str::from_utf8(&digit).unwrap_or("0");
        let y = if has_cjk(label) { 12 } else { 11 };
        draw_centered_parts(fb, y, label, digits);
    }
    let n = entry.len();
    let shown = n.min(10);
    if shown > 0 {
        let w = shown as i32 * 6 * 2 - 2;
        let mut x = (128 - w) / 2;
        for _ in 0..shown {
            x = fb.draw_char(x, 25, '*', 2);
        }
    }
    if n > 10 {
        // More than 10 digits: mark the overflow with a `+` after the dots.
        let dots_w = shown as i32 * 6 * 2 - 2;
        fb.draw_char((128 + dots_w) / 2 + 2, 25, '+', 1);
    }
    let keys = tr(lang, Text::PinKeys);
    fb.draw_str_centered(top_y(keys, 42, 40), keys, 1);
    let hint = match notice {
        PinNotice::None => tr(lang, Text::PinHintEsc),
        PinNotice::TooShort => tr(lang, Text::PinMinLen),
        PinNotice::TooLong => tr(lang, Text::PinMaxLen),
    };
    fb.draw_str_centered(top_y(hint, 54, 52), hint, 1);
}

/// Settings menu screen, including the factory-reset confirmation page.
pub fn render_menu(fb: &mut DisplayBuffer, menu: &Menu, lang: Lang) {
    fb.clear();
    if menu.is_confirming() {
        let title = tr(lang, Text::ConfirmFactoryTitle);
        fb.draw_str_centered(top_y(title, 2, 0), title, 1);
        let l1 = tr(lang, Text::ConfirmFactoryLine1);
        fb.draw_str_centered(top_y(l1, 20, 16), l1, 1);
        let l2 = tr(lang, Text::ConfirmFactoryLine2);
        fb.draw_str_centered(top_y(l2, 30, 30), l2, 1);
        let yn = tr(lang, Text::ConfirmYesNo);
        fb.draw_str_centered(top_y(yn, 48, 48), yn, 1);
        return;
    }
    let title = tr(lang, Text::MenuTitle);
    fb.draw_str_centered(top_y(title, 2, 0), title, 1);
    for i in 0..menu.item_count() {
        let y = 12 + i as i32 * 12;
        let item = crate::i18n::menu_item(lang, i);
        if i as u8 == menu.index() {
            fb.draw_str(2, y, ">", 1);
        }
        fb.draw_str(12, y, item, 1);
    }
    let footer = tr(lang, Text::MenuFooter);
    fb.draw_str_centered(57, footer, 1);
}

/// Two-line transient message (e.g. "PIN UPDATED" / "NO BLE").
pub fn render_message(fb: &mut DisplayBuffer, line1: &str, line2: &str) {
    fb.clear();
    if has_cjk(line1) || has_cjk(line2) {
        fb.draw_str_centered(12, line1, 1);
        fb.draw_str_centered(38, line2, 1);
        return;
    }
    if line1.len() <= 10 {
        fb.draw_str_centered(18, line1, 2);
    } else {
        fb.draw_str_centered(22, line1, 1);
    }
    fb.draw_str_centered(44, line2, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "zh")]
    #[test]
    fn cjk_glyphs_draw_with_wide_advance() {
        assert_eq!(DisplayBuffer::text_width("设置", 1), 23);
        assert_eq!(DisplayBuffer::text_width("PIN 设置", 1), 18 + 6 + 24 - 1);
        let mut fb = DisplayBuffer::new();
        assert_eq!(fb.draw_str(0, 0, "设置", 1), 24);
        assert!(fb.pages().iter().any(|p| p.iter().any(|&b| b != 0)));
        // Characters outside the bundled subset fall back to `?` (12 px wide).
        let mut fb2 = DisplayBuffer::new();
        assert_eq!(fb2.draw_str(0, 0, "\u{9f98}", 1), 12);
        assert!(fb2.pages().iter().any(|p| p.iter().any(|&b| b != 0)));
    }

    #[test]
    fn touch_wraps_long_rp_id_with_visible_ellipsis() {
        let (a, b, ell) = split_two_lines("example.com", 21);
        assert_eq!((a, b, ell), ("example.com", "", false));
        let long = "abcdefghijklmnopqrstuvwxyz1234";
        let (a, b, ell) = split_two_lines(long, 21);
        assert_eq!(a, "abcdefghijklmnopqrstu");
        assert_eq!(b, "vwxyz1234");
        assert!(!ell);
        let too_long = "a".repeat(60);
        let (a, b, ell) = split_two_lines(&too_long, 21);
        assert_eq!(a.chars().count(), 21);
        assert_eq!(b.chars().count(), 19);
        assert!(ell);
    }

    #[test]
    fn pixels_clip_and_address() {
        let mut fb = DisplayBuffer::new();
        fb.set_pixel(0, 0, true);
        assert!(fb.get_pixel(0, 0));
        assert_eq!(fb.page(0)[0], 0x01);
        fb.set_pixel(127, 63, true);
        assert!(fb.get_pixel(127, 63));
        assert_eq!(fb.page(7)[127], 0x80);
        fb.set_pixel(127, 63, false);
        assert!(!fb.get_pixel(127, 63));
        fb.set_pixel(-1, 0, true);
        fb.set_pixel(128, 0, true);
        fb.set_pixel(0, 64, true);
        assert_eq!(fb.page(0)[0], 0x01);
    }

    #[test]
    fn draw_str_produces_pixels_and_clips() {
        let mut fb = DisplayBuffer::new();
        let end = fb.draw_str(0, 0, "A", 1);
        assert_eq!(end, 6);
        let any = (0..6).any(|x| (0..8).any(|y| fb.get_pixel(x, y)));
        assert!(any);
        // Long strings clip instead of panicking.
        let mut fb2 = DisplayBuffer::new();
        fb2.draw_str(120, 60, "WWWWWWWWWW", 2);
        // Lowercase folds to uppercase.
        assert_eq!(glyph('a'), glyph('A'));
        assert_eq!(glyph('?'), glyph('\u{7f}'));
    }

    #[test]
    fn renderers_paint_and_differ() {
        let mut idle = DisplayBuffer::new();
        render_idle(&mut idle, Lang::En);
        assert!(idle.pages().iter().any(|p| p.iter().any(|&b| b != 0)));

        let mut touch = DisplayBuffer::new();
        render_touch(&mut touch, "[USB] ", "Register?", "example.com", "alice", Lang::En);
        assert_ne!(touch.pages(), idle.pages());

        let mut pin = DisplayBuffer::new();
        let mut entry = PinEntry::new();
        entry.push_digit(1, 8);
        entry.push_digit(2, 8);
        render_pin(&mut pin, "[USB] ", "Enter PIN", Some(7), &entry, PinNotice::None, Lang::En);
        let mut pin2 = DisplayBuffer::new();
        render_pin(&mut pin2, "[USB] ", "Enter PIN", Some(7), &entry, PinNotice::TooShort, Lang::En);
        assert_ne!(pin.pages(), pin2.pages());

        let mut menu = Menu::new();
        menu.open();
        let mut m = DisplayBuffer::new();
        render_menu(&mut m, &menu, Lang::En);
        assert!(m.pages().iter().any(|p| p.iter().any(|&b| b != 0)));

        let mut msg = DisplayBuffer::new();
        render_message(&mut msg, "PIN UPDATED", "Press any key");
        assert!(msg.pages().iter().any(|p| p.iter().any(|&b| b != 0)));
    }

    #[test]
    fn page_header_encodes_page() {
        assert_eq!(page_header(0), [0x00, 0xB0, 0x00, 0x10]);
        assert_eq!(page_header(3), [0x00, 0xB3, 0x00, 0x10]);
        assert_eq!(page_header(7), [0x00, 0xB7, 0x00, 0x10]);
    }

    #[test]
    fn diff_detects_changed_page_only() {
        let a = DisplayBuffer::new();
        let mut b = DisplayBuffer::new();
        b.set_pixel(5, 40, true); // page 5
        assert!(!a.page_differs(0, &b));
        assert!(a.page_differs(5, &b));
    }
}