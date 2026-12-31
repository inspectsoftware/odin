pub use odin_keys::{Action, Command, Keys, Press};
use odin_link::Edit;
use servo::{Code, Key, KeyState, KeyboardEvent, Location, Modifiers, NamedKey};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key as WinitKey, KeyCode, KeyLocation, ModifiersState, PhysicalKey};

pub fn modifiers(state: ModifiersState) -> Modifiers {
    let mut out = Modifiers::empty();
    out.set(Modifiers::CONTROL, state.control_key());
    out.set(Modifiers::SHIFT, state.shift_key());
    out.set(Modifiers::ALT, state.alt_key());
    out.set(Modifiers::META, state.super_key());
    out
}

pub fn code(key: PhysicalKey) -> Code {
    match key {
        PhysicalKey::Code(KeyCode::SuperLeft) => Code::MetaLeft,
        PhysicalKey::Code(KeyCode::SuperRight) => Code::MetaRight,
        PhysicalKey::Code(code) => format!("{code:?}").parse().unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    }
}

pub fn key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(winit::keyboard::NamedKey::Space) => Key::Character(" ".into()),
        WinitKey::Named(winit::keyboard::NamedKey::Super) => Key::Named(NamedKey::Meta),
        WinitKey::Named(named) => format!("{named:?}").parse().map(Key::Named).unwrap_or(Key::Named(NamedKey::Unidentified)),
        WinitKey::Dead(_) => Key::Named(NamedKey::Dead),
        WinitKey::Unidentified(_) => Key::Named(NamedKey::Unidentified),
    }
}

pub fn event(event: &KeyEvent, held: Modifiers) -> KeyboardEvent {
    let state = match event.state {
        ElementState::Pressed => KeyState::Down,
        ElementState::Released => KeyState::Up,
    };
    let location = match event.location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    };
    KeyboardEvent::new_without_event(state, key(&event.logical_key), code(event.physical_key), location, held, event.repeat, false)
}

pub fn meaning(code: Code, key: &Key) -> Code {
    let Key::Character(text) = key else {
        return code;
    };
    let mut characters = text.chars();
    let (Some(c), None) = (characters.next(), characters.next()) else {
        return code;
    };
    match c.to_ascii_lowercase() {
        letter @ 'a'..='z' => format!("Key{}", letter.to_ascii_uppercase()).parse().unwrap_or(code),
        '+' | '=' => Code::Equal,
        '-' => Code::Minus,
        ',' => Code::Comma,
        _ if format!("{code:?}").starts_with("Digit") || format!("{code:?}").starts_with("Numpad") => code,
        '_' if code == Code::Minus => code,
        '<' if code == Code::Comma => code,
        other if (other as u32) < 0x250 && other != ' ' && has_a_printed_twin(code) => Code::Unidentified,
        _ => code,
    }
}

fn has_a_printed_twin(code: Code) -> bool {
    matches!(code, Code::Minus | Code::Equal | Code::Comma) || format!("{code:?}").starts_with("Key")
}

pub fn name(code: Code) -> String {
    match code {
        Code::NumpadAdd => "Equal".to_owned(),
        Code::NumpadSubtract => "Minus".to_owned(),
        Code::Numpad0 => "Digit0".to_owned(),
        code => format!("{code:?}"),
    }
}

pub fn action(keys: &Keys, code: Code, held: Modifiers) -> Option<Action> {
    keys.action(press(&name(code), held).combo()?)
}

pub fn press(code: &str, held: Modifiers) -> Press<'_> {
    Press {
        code,
        ctrl: held.contains(Modifiers::CONTROL),
        alt: held.contains(Modifiers::ALT),
        shift: held.contains(Modifiers::SHIFT),
        win: held.contains(Modifiers::META),
    }
}

pub fn edit(code: Code, held: Modifiers) -> Option<Edit> {
    if held != Modifiers::CONTROL {
        return None;
    }
    match code {
        Code::KeyC => Some(Edit::Copy),
        Code::KeyX => Some(Edit::Cut),
        Code::KeyV => Some(Edit::Paste),
        _ => None,
    }
}

pub fn parse(text: &str) -> Option<(Code, Modifiers)> {
    let mut held = Modifiers::empty();
    let mut code = None;
    for part in text.split('+') {
        match part {
            "ctrl" => held |= Modifiers::CONTROL,
            "shift" => held |= Modifiers::SHIFT,
            "alt" => held |= Modifiers::ALT,
            name => code = name.parse().ok(),
        }
    }
    Some((code?, held))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_commands() {
        let run = |text| parse(text).and_then(|(code, held)| action(&Keys::default(), code, held));
        assert_eq!(run("ctrl+KeyT"), Some(Action::Run(Command::NewTab)));
        assert_eq!(run("ctrl+shift+KeyT"), Some(Action::Run(Command::ReopenTab)));
        assert_eq!(run("ctrl+shift+Equal"), Some(Action::Run(Command::ZoomIn)));
        assert_eq!(run("ctrl+NumpadAdd"), Some(Action::Run(Command::ZoomIn)));
        assert_eq!(run("ctrl+alt+Equal"), None);
        assert_eq!(run("KeyT"), None);
        assert_eq!(run("ctrl+Digit9"), Some(Action::LastTab));
        assert_eq!(run("alt+Digit2"), Some(Action::Workspace(1)));
        assert_eq!(run("F5"), Some(Action::Run(Command::Reload)));
    }

    #[test]
    fn shortcuts_follow_the_printed_letters() {
        let press = |code, c: &str| meaning(code, &Key::Character(c.into()));
        assert_eq!(press(Code::KeyW, "z"), Code::KeyZ);
        assert_eq!(press(Code::KeyZ, "W"), Code::KeyW);
        assert_eq!(press(Code::Slash, "-"), Code::Minus);
        assert_eq!(press(Code::Minus, "ß"), Code::Unidentified);
        assert_eq!(press(Code::Digit2, "é"), Code::Digit2);
        assert_eq!(press(Code::Digit6, "-"), Code::Minus);
        assert_eq!(press(Code::KeyT, "е"), Code::KeyT);
        assert_eq!(press(Code::Comma, "б"), Code::Comma);
        assert_eq!(press(Code::Slash, "/"), Code::Slash);
        assert_eq!(press(Code::Semicolon, "m"), Code::KeyM);
        assert_eq!(press(Code::Comma, ";"), Code::Unidentified);
        assert_eq!(press(Code::Minus, "_"), Code::Minus);
        assert_eq!(meaning(Code::F5, &Key::Named(NamedKey::F5)), Code::F5);
    }

    #[test]
    fn keys_of_the_window_reach_the_page() {
        use winit::keyboard::NamedKey as Winit;
        assert_eq!(code(PhysicalKey::Code(KeyCode::KeyA)), Code::KeyA);
        assert_eq!(code(PhysicalKey::Code(KeyCode::SuperLeft)), Code::MetaLeft);
        assert_eq!(key(&WinitKey::Named(Winit::ArrowDown)), Key::Named(NamedKey::ArrowDown));
        assert_eq!(key(&WinitKey::Named(Winit::Space)), Key::Character(" ".into()));
    }
}
