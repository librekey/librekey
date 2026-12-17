use super::*;

#[test]
fn finishes_without_truncating_and_toggle_round_trips() {
    let mut b = TextBuf::new();
    b.push_str("PIN ");
    b.push_char('中');
    b.push_u8(7);
    assert_eq!(b.as_str(), "PIN 中7");
    #[cfg(feature = "zh")]
    {
        assert_eq!(Lang::En.toggle(), Lang::Zh);
        assert_eq!(Lang::Zh.toggle(), Lang::En);
        assert_eq!(menu_item(Lang::Zh, 2), "语言: 中文");
        assert_eq!(menu_item(Lang::Zh, 0), "修改 PIN");
    }
    #[cfg(not(feature = "zh"))]
    assert_eq!(Lang::En.toggle(), Lang::En);
}
