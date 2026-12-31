use std::fmt;
use std::str::FromStr;

pub(crate) const TAB_NUMBER: &str = "Ctrl with a number from 1 to 9 always chooses a tab.";
pub(crate) const WORKSPACE_NUMBER: &str = "Alt with a number from 1 to 9 always chooses a workspace.";
pub(crate) const EDITING: &str = "This key is needed for editing text.";
pub(crate) const CLOSES_WINDOW: &str = "Windows uses this key to close the window.";
pub(crate) const NEEDS_MODIFIER: &str =
    "Add Ctrl or Alt: other keys would run while you type. Only F1 to F24 work alone or with Shift.";

const FUNCTION_KEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16", "F17", "F18", "F19",
    "F20", "F21", "F22", "F23", "F24",
];

const LETTERS_AND_DIGITS: [&str; 36] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y",
    "Z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

const SIGNS: [(&str, &str); 17] = [
    ("Add", "Num +"),
    ("Subtract", "Num -"),
    ("Comma", ","),
    ("Period", "."),
    ("Slash", "/"),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("BracketLeft", "["),
    ("BracketRight", "]"),
    ("Backslash", "\\"),
    ("Backquote", "`"),
    ("Equal", "+"),
    ("Minus", "-"),
    ("ArrowLeft", "←"),
    ("ArrowRight", "→"),
    ("ArrowUp", "↑"),
    ("ArrowDown", "↓"),
];

const NAMED: [&str; 74] = [
    "Tab",
    "Enter",
    "Space",
    "Escape",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "CapsLock",
    "NumLock",
    "ScrollLock",
    "PrintScreen",
    "Pause",
    "ContextMenu",
    "Help",
    "Fn",
    "FnLock",
    "IntlBackslash",
    "IntlRo",
    "IntlYen",
    "Convert",
    "NonConvert",
    "KanaMode",
    "Lang1",
    "Lang2",
    "Lang3",
    "Lang4",
    "Lang5",
    "NumpadBackspace",
    "NumpadClear",
    "NumpadClearEntry",
    "NumpadComma",
    "NumpadDecimal",
    "NumpadDivide",
    "NumpadEnter",
    "NumpadEqual",
    "NumpadHash",
    "NumpadMemoryAdd",
    "NumpadMemoryClear",
    "NumpadMemoryRecall",
    "NumpadMemoryStore",
    "NumpadMemorySubtract",
    "NumpadMultiply",
    "NumpadParenLeft",
    "NumpadParenRight",
    "NumpadStar",
    "BrowserBack",
    "BrowserFavorites",
    "BrowserForward",
    "BrowserHome",
    "BrowserRefresh",
    "BrowserSearch",
    "BrowserStop",
    "Eject",
    "LaunchApp1",
    "LaunchApp2",
    "LaunchMail",
    "MediaPlayPause",
    "MediaSelect",
    "MediaStop",
    "MediaTrackNext",
    "MediaTrackPrevious",
    "Power",
    "Sleep",
    "WakeUp",
    "AudioVolumeDown",
    "AudioVolumeMute",
    "AudioVolumeUp",
    "Copy",
    "Cut",
    "Paste",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Press<'a> {
    pub code: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Combo {
    ctrl: bool,
    alt: bool,
    shift: bool,
    code: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownCombo;

impl fmt::Display for UnknownCombo {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("unknown combination of keys")
    }
}

impl std::error::Error for UnknownCombo {}

fn known(name: &str) -> Option<&'static str> {
    let signs = SIGNS.iter().map(|(name, _)| name);
    LETTERS_AND_DIGITS.iter().chain(&FUNCTION_KEYS).chain(&NAMED).chain(signs).copied().find(|code| *code == name)
}

fn short(code: &str) -> &str {
    let numpad = |rest: &&str| matches!(*rest, "Add" | "Subtract") || matches!(rest.as_bytes(), [b'0'..=b'9']);
    code.strip_prefix("Key")
        .or_else(|| code.strip_prefix("Digit"))
        .or_else(|| code.strip_prefix("Numpad").filter(numpad))
        .unwrap_or(code)
}

pub(crate) fn held(ctrl: bool, alt: bool, shift: bool) -> impl Iterator<Item = &'static str> {
    [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift")].into_iter().filter_map(|(down, name)| down.then_some(name))
}

impl Press<'_> {
    pub fn combo(&self) -> Option<Combo> {
        let code = known(short(self.code)).filter(|_| !self.win)?;
        Some(Combo { ctrl: self.ctrl, alt: self.alt, shift: self.shift, code })
    }
}

impl Combo {
    pub fn pretty(self) -> String {
        self.joined(SIGNS.iter().find(|(name, _)| *name == self.code).map_or(self.code, |(_, sign)| sign))
    }

    pub fn is_allowed(self) -> bool {
        self.why_not().is_none()
    }

    pub fn why_not(self) -> Option<&'static str> {
        match (self.ctrl, self.alt, self.shift, self.code) {
            (true, false, false, _) if self.number().is_some() => Some(TAB_NUMBER),
            (false, true, false, _) if self.number().is_some() => Some(WORKSPACE_NUMBER),
            (true, false, false, "A" | "C" | "V" | "X" | "Y" | "Z") => Some(EDITING),
            (false, true, false, "F4") => Some(CLOSES_WINDOW),
            (false, false, _, code) if !FUNCTION_KEYS.contains(&code) => Some(NEEDS_MODIFIER),
            _ => None,
        }
    }

    pub(crate) fn tab_number(self) -> Option<usize> {
        self.number().filter(|_| self.ctrl && !self.alt && !self.shift)
    }

    pub(crate) fn workspace_number(self) -> Option<usize> {
        self.number().filter(|_| self.alt && !self.ctrl && !self.shift)
    }

    fn number(self) -> Option<usize> {
        self.code.parse().ok().filter(|number| *number > 0)
    }

    fn joined(self, code: &'static str) -> String {
        held(self.ctrl, self.alt, self.shift).chain([code]).collect::<Vec<_>>().join("+")
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.joined(self.code))
    }
}

impl FromStr for Combo {
    type Err = UnknownCombo;

    fn from_str(text: &str) -> Result<Self, UnknownCombo> {
        let (modifiers, code) = text.rsplit_once('+').map_or((None, text), |(modifiers, code)| (Some(modifiers), code));
        let mut combo = Self { ctrl: false, alt: false, shift: false, code: known(code).ok_or(UnknownCombo)? };
        for modifier in modifiers.into_iter().flat_map(|modifiers| modifiers.split('+')) {
            let down = match modifier {
                "Ctrl" => &mut combo.ctrl,
                "Alt" => &mut combo.alt,
                "Shift" => &mut combo.shift,
                _ => return Err(UnknownCombo),
            };
            if std::mem::replace(down, true) {
                return Err(UnknownCombo);
            }
        }
        Ok(combo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(text: &str) -> Combo {
        text.parse().unwrap()
    }

    fn pressed(code: &str) -> Option<String> {
        Press { code, ctrl: true, ..Press::default() }.combo().map(|combo| combo.to_string())
    }

    #[test]
    fn a_press_becomes_the_text_of_the_settings() {
        assert_eq!(pressed("KeyT").as_deref(), Some("Ctrl+T"));
        assert_eq!(pressed("Digit0").as_deref(), Some("Ctrl+0"));
        assert_eq!(pressed("Numpad0").as_deref(), Some("Ctrl+0"));
        assert_eq!(pressed("NumpadAdd").as_deref(), Some("Ctrl+Add"));
        assert_eq!(pressed("NumpadEnter").as_deref(), Some("Ctrl+NumpadEnter"));
        let all = Press { code: "ArrowLeft", ctrl: true, alt: true, shift: true, win: false };
        assert_eq!(all.combo().unwrap().to_string(), "Ctrl+Alt+Shift+ArrowLeft");
    }

    #[test]
    fn modifiers_unknown_keys_and_the_windows_key_make_no_combo() {
        for code in ["", "Key", "Numpad", "ControlLeft", "AltRight", "ShiftLeft", "MetaLeft", "Unidentified", "KeyЖ", "F25", "+"] {
            assert_eq!(pressed(code), None, "{code}");
        }
        assert_eq!(Press { code: "KeyT", ctrl: true, win: true, ..Press::default() }.combo(), None);
    }

    #[test]
    fn text_is_read_strictly() {
        for text in ["Ctrl+Shift+T", "Ctrl+Alt+ArrowRight", "F6", "Shift+F1", "Ctrl+Add"] {
            assert_eq!(combo(text).to_string(), text);
        }
        assert_eq!(combo("Shift+Ctrl+T").to_string(), "Ctrl+Shift+T");
        let huge = "Ctrl+".repeat(100_000);
        for text in ["", "+", "Ctrl", "Ctrl+", "+T", "Ctrl++T", "Ctrl+Ctrl+T", "ctrl+T", "Ctrl+KeyT", "Ctrl+t", "Ctrl+T ", "Win+T", &huge] {
            assert_eq!(text.parse::<Combo>(), Err(UnknownCombo));
        }
    }

    #[test]
    fn keys_are_shown_with_their_signs() {
        assert_eq!(combo("Ctrl+Comma").pretty(), "Ctrl+,");
        assert_eq!(combo("Ctrl+Shift+Equal").pretty(), "Ctrl+Shift++");
        assert_eq!(combo("Ctrl+Subtract").pretty(), "Ctrl+Num -");
        assert_eq!(combo("Alt+ArrowLeft").pretty(), "Alt+←");
        assert_eq!(combo("Ctrl+Shift+Delete").pretty(), "Ctrl+Shift+Delete");
    }

    #[test]
    fn keys_that_type_edit_or_are_fixed_are_refused() {
        let cases = [
            (NEEDS_MODIFIER, &["T", "Shift+T", "Escape", "Enter", "Shift+Delete", "5"][..]),
            (TAB_NUMBER, &["Ctrl+1", "Ctrl+9"]),
            (WORKSPACE_NUMBER, &["Alt+1", "Alt+9"]),
            (EDITING, &["Ctrl+A", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+Y", "Ctrl+Z"]),
            (CLOSES_WINDOW, &["Alt+F4"]),
        ];
        for (why, texts) in cases {
            for text in texts {
                assert_eq!(combo(text).why_not(), Some(why), "{text}");
            }
        }
        for text in ["Ctrl+0", "Alt+0", "Ctrl+Shift+1", "Ctrl+Alt+1", "Ctrl+Shift+Z", "Alt+A", "F1", "F4", "Ctrl+F4", "Shift+F24"] {
            assert!(combo(text).is_allowed(), "{text}");
        }
    }
}
