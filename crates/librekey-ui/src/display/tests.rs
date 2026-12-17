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
    render_touch(
        &mut touch,
        "[USB] ",
        "Register?",
        "example.com",
        "alice",
        Lang::En,
    );
    assert_ne!(touch.pages(), idle.pages());

    let mut pin = DisplayBuffer::new();
    let mut entry = PinEntry::new();
    entry.push_digit(1, 8);
    entry.push_digit(2, 8);
    render_pin(
        &mut pin,
        "[USB] ",
        "Enter PIN",
        Some(7),
        &entry,
        PinNotice::None,
        Lang::En,
    );
    let mut pin2 = DisplayBuffer::new();
    render_pin(
        &mut pin2,
        "[USB] ",
        "Enter PIN",
        Some(7),
        &entry,
        PinNotice::TooShort,
        Lang::En,
    );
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
