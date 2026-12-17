//! Localisation for the board UI (English / Simplified Chinese).
//!
//! All user-facing strings live here so boards only deal with a [`Lang`]
//! value. Strings are UTF-8; the display renderer draws ASCII with the 5x7
//! font and Chinese characters from the bundled 12x12 subset in
//! [`crate::cjk_font`]. Chinese glyphs are generated from the OFL-licensed
//! Fusion Pixel Font (12px, zh_hans); see `docs/ch32v203.md`.

/// UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Zh,
}

impl Lang {
    pub const fn toggle(self) -> Self {
        if cfg!(feature = "zh") {
            match self {
                Lang::En => Lang::Zh,
                Lang::Zh => Lang::En,
            }
        } else {
            self
        }
    }
}

impl Default for Lang {
    fn default() -> Self {
        Lang::En
    }
}

/// Fixed-capacity UTF-8 text buffer for composing labels on the stack.
#[derive(Clone, Copy)]
pub struct TextBuf {
    buf: [u8; 96],
    len: usize,
}

impl TextBuf {
    pub const fn new() -> Self {
        Self { buf: [0; 96], len: 0 }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    pub fn push_str(&mut self, s: &str) {
        for b in s.as_bytes() {
            if self.len >= self.buf.len() {
                break;
            }
            self.buf[self.len] = *b;
            self.len += 1;
        }
    }

    pub fn push_char(&mut self, ch: char) {
        let mut tmp = [0u8; 4];
        self.push_str(ch.encode_utf8(&mut tmp));
    }

    pub fn push_u8(&mut self, mut v: u8) {
        if v >= 100 {
            self.push_char((b'0' + v / 100) as char);
            v %= 100;
            self.push_char((b'0' + v / 10) as char);
            self.push_char((b'0' + v % 10) as char);
        } else if v >= 10 {
            self.push_char((b'0' + v / 10) as char);
            self.push_char((b'0' + v % 10) as char);
        } else {
            self.push_char((b'0' + v) as char);
        }
    }
}

impl Default for TextBuf {
    fn default() -> Self {
        Self::new()
    }
}

/// Static UI strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    IdleHint,
    Passkey,
    TouchRegister,
    TouchSignIn,
    TouchReset,
    TouchConfirm,
    TouchDeny,
    PinSet,
    PinRepeat,
    PinEnter,
    PinOld,
    PinTriesLeft,
    PinKeys,
    PinHintEsc,
    PinMinLen,
    PinMaxLen,
    MenuTitle,
    MenuChangePin,
    MenuUnpairBle,
    MenuLanguageEn,
    MenuLanguageZh,
    MenuFactoryReset,
    MenuFooter,
    ConfirmFactoryTitle,
    ConfirmFactoryLine1,
    ConfirmFactoryLine2,
    ConfirmYesNo,
    MsgPinUpdated1,
    MsgPinUpdated2,
    MsgPinFailed1,
    MsgPinFailed2,
    MsgPinNotSet1,
    MsgPinNotSet2,
    MsgPinBlocked1,
    MsgPinBlocked2,
    MsgBusy1,
    MsgBusy2,
    MsgNoBle1,
    MsgNoBle2,
    MsgResetDone1,
    MsgResetDone2,
    MsgResetFailed1,
    MsgResetFailed2,
}

/// Translate a static UI string.
pub fn tr(lang: Lang, text: Text) -> &'static str {
    use Lang::*;
    use Text::*;
    match lang {
        En => match text {
            IdleHint => "Hold #",
            Passkey => "Passkey",
            TouchRegister => "Reg",
            TouchSignIn => "Sign",
            TouchReset => "Factory reset?",
            TouchConfirm => "#OK",
            TouchDeny => "*No",
            PinSet => "New PIN",
            PinRepeat => "Repeat PIN",
            PinEnter => "Enter PIN",
            PinOld => "Old PIN",
            PinTriesLeft => "Left: ",
            PinKeys => "#OK *D",
            PinHintEsc => "Hold*",
            PinMinLen => "Min 4",
            PinMaxLen => "Long",
            MenuTitle => "Setup",
            MenuChangePin => "Change PIN",
            MenuUnpairBle => "Unpair",
            MenuLanguageEn => "Lang EN",
            #[cfg(feature = "zh")]
            MenuLanguageZh => "语言: 中文",
            #[cfg(not(feature = "zh"))]
            MenuLanguageZh => "Lang EN",
            MenuFactoryReset => "Factory reset",
            MenuFooter => "# *Bk",
            ConfirmFactoryTitle => "Factory reset?",
            ConfirmFactoryLine1 => "Erase PIN",
            ConfirmFactoryLine2 => "passkeys?",
            ConfirmYesNo => "#Yes *No",
            MsgPinUpdated1 => "PIN OK",
            MsgPinUpdated2 => "Key",
            MsgPinFailed1 => "CHANGE",
            MsgPinFailed2 => "FAILED",
            MsgPinNotSet1 => "NO PIN",
            MsgPinNotSet2 => "Host",
            MsgPinBlocked1 => "BLOCKED",
            MsgPinBlocked2 => "Reset",
            MsgBusy1 => "BUSY",
            MsgBusy2 => "Retry",
            MsgNoBle1 => "NO BLE",
            MsgNoBle2 => "No pair",
            MsgResetDone1 => "RESET DONE",
            MsgResetDone2 => "Clear",
            MsgResetFailed1 => "FAILED",
            MsgResetFailed2 => "Retry",
        },
        #[cfg(not(feature = "zh"))]
        Zh => tr(Lang::En, text),
        #[cfg(feature = "zh")]
        Zh => match text {
            IdleHint => "长按 # 进菜单",
            Passkey => "通行密钥",
            TouchRegister => "注册?",
            TouchSignIn => "登录?",
            TouchReset => "恢复出厂?",
            TouchConfirm => "# 确认",
            TouchDeny => "* 拒绝",
            PinSet => "设置 PIN",
            PinRepeat => "确认 PIN",
            PinEnter => "输入 PIN",
            PinOld => "旧 PIN",
            PinTriesLeft => "剩余次数: ",
            PinKeys => "# 确定 * 删除",
            PinHintEsc => "长按* 取消",
            PinMinLen => "至少 4 位",
            PinMaxLen => "PIN 过长",
            MenuTitle => "设置",
            MenuChangePin => "修改 PIN",
            MenuUnpairBle => "解绑 BLE",
            MenuLanguageEn => "语言: EN",
            MenuLanguageZh => "语言: 中文",
            MenuFactoryReset => "恢复出厂",
            MenuFooter => "# 选 * 返回",
            ConfirmFactoryTitle => "恢复出厂?",
            ConfirmFactoryLine1 => "清除 PIN 和",
            ConfirmFactoryLine2 => "所有密钥?",
            ConfirmYesNo => "# 是  * 否",
            MsgPinUpdated1 => "PIN 已更新",
            MsgPinUpdated2 => "按任意键",
            MsgPinFailed1 => "修改 PIN",
            MsgPinFailed2 => "失败",
            MsgPinNotSet1 => "未设 PIN",
            MsgPinNotSet2 => "请用主机设置",
            MsgPinBlocked1 => "PIN 已锁定",
            MsgPinBlocked2 => "请重置设备",
            MsgBusy1 => "正忙",
            MsgBusy2 => "请重试",
            MsgNoBle1 => "无 BLE",
            MsgNoBle2 => "未配对",
            MsgResetDone1 => "已恢复出厂",
            MsgResetDone2 => "设备已清空",
            MsgResetFailed1 => "恢复出厂",
            MsgResetFailed2 => "失败",
        },
    }
}

/// Label for settings-menu entry `index`.
#[cfg(feature = "zh")]
pub fn menu_item(lang: Lang, index: u8) -> &'static str {
    match index {
        0 => tr(lang, Text::MenuChangePin),
        1 => tr(lang, Text::MenuUnpairBle),
        2 => match lang {
            Lang::En => tr(lang, Text::MenuLanguageEn),
            Lang::Zh => tr(lang, Text::MenuLanguageZh),
        },
        _ => tr(lang, Text::MenuFactoryReset),
    }
}

/// Flash-tight build (`zh` disabled): the Language entry is omitted.
#[cfg(not(feature = "zh"))]
pub fn menu_item(_lang: Lang, index: u8) -> &'static str {
    match index {
        0 => tr(Lang::En, Text::MenuChangePin),
        1 => tr(Lang::En, Text::MenuUnpairBle),
        _ => tr(Lang::En, Text::MenuFactoryReset),
    }
}

#[cfg(test)]
mod tests {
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
}
