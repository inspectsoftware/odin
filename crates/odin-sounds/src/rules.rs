use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{Kind, SoundSettings};

pub const FIELD_SCRIPT: &str = include_str!("field.js");

const GAP: Duration = Duration::from_millis(25);
const LATE: Duration = Duration::from_millis(100);
const TOGETHER: Duration = Duration::from_millis(250);
const STILL_CLOSING: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field {
    None,
    Text,
    Secret,
}

impl Field {
    pub fn read(answer: &str) -> Self {
        match answer.trim_matches('"') {
            "text" => Self::Text,
            "secret" => Self::Secret,
            _ => Self::None,
        }
    }

    fn sound(self, kind: Kind) -> Option<Kind> {
        match self {
            Self::None => None,
            Self::Text => Some(kind),
            Self::Secret => Some(Kind::Key),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct KeyPress<'a> {
    pub key: &'a str,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
    pub repeat: bool,
}

impl KeyPress<'_> {
    fn kind(&self) -> Option<Kind> {
        let alt_gr_or_plain = self.control == self.alt && !self.meta;
        match self.key {
            _ if self.repeat => None,
            " " => Some(Kind::Space),
            "Enter" => Some(Kind::Enter),
            "Backspace" => Some(Kind::Back),
            "Process" => Some(Kind::Key),
            key => (alt_gr_or_plain && key.chars().count() == 1).then_some(Kind::Key),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldQuestion {
    page: u64,
    kind: Kind,
    asked: Instant,
    played: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeySound {
    pub play: Option<Kind>,
    pub ask: Option<FieldQuestion>,
}

#[derive(Default)]
pub struct SoundRules {
    started: bool,
    played: HashMap<crate::Switch, Instant>,
    tabs_quiet_until: Option<Instant>,
    fields: HashMap<u64, Field>,
}

impl SoundRules {
    pub fn play(&mut self, settings: &SoundSettings, kind: Kind, now: Instant) -> Option<Kind> {
        let last = self.played.get(&kind.switch());
        if !settings.wants(kind) || last.is_some_and(|last| now.saturating_duration_since(*last) < GAP) {
            return None;
        }
        self.played.insert(kind.switch(), now);
        Some(kind)
    }

    pub fn start(&mut self, settings: &SoundSettings, now: Instant) -> Option<Kind> {
        self.started = true;
        self.play(settings, Kind::Start, now)
    }

    pub fn pointer(&mut self, settings: &SoundSettings, page: Option<u64>, left: bool, now: Instant) -> Option<Kind> {
        if let Some(page) = page {
            self.forget_page(page);
        }
        if left { self.play(settings, Kind::Click, now) } else { None }
    }

    pub fn key_in_page(&mut self, settings: &SoundSettings, page: u64, press: &KeyPress, now: Instant) -> KeySound {
        if press.key == "Tab" {
            self.forget_page(page);
        }
        let Some(kind) = press.kind().filter(|kind| settings.wants(*kind)) else {
            return KeySound::default();
        };
        let known = self.fields.get(&page).and_then(|field| field.sound(kind));
        let question = FieldQuestion { page, kind, asked: now, played: known.is_some() };
        KeySound { play: known.and_then(|kind| self.play(settings, kind, now)), ask: Some(question) }
    }

    pub fn answer(&mut self, settings: &SoundSettings, question: FieldQuestion, field: Field, now: Instant) -> Option<Kind> {
        if question.kind == Kind::Enter {
            self.forget_page(question.page);
        } else {
            self.fields.insert(question.page, field);
        }
        if question.played || now.saturating_duration_since(question.asked) >= LATE {
            return None;
        }
        self.play(settings, field.sound(question.kind)?, now)
    }

    pub fn key_in_interface(&mut self, settings: &SoundSettings, field: Field, press: &KeyPress, now: Instant) -> Option<Kind> {
        self.play(settings, field.sound(press.kind()?)?, now)
    }

    pub fn forget_page(&mut self, page: u64) {
        self.fields.remove(&page);
    }

    pub fn tab_opened(&mut self, settings: &SoundSettings, in_front: bool, now: Instant) -> Option<Kind> {
        self.tab(settings, Kind::TabOpen, in_front, TOGETHER, now)
    }

    pub fn tab_closed(&mut self, settings: &SoundSettings, in_front: bool, more_closing: bool, now: Instant) -> Option<Kind> {
        self.tab(settings, Kind::TabClose, in_front, if more_closing { STILL_CLOSING } else { TOGETHER }, now)
    }

    fn tab(&mut self, settings: &SoundSettings, kind: Kind, in_front: bool, hush: Duration, now: Instant) -> Option<Kind> {
        if !self.started {
            return None;
        }
        let quiet = self.tabs_quiet_until.is_some_and(|until| now < until);
        self.tabs_quiet_until = self.tabs_quiet_until.max(now.checked_add(hush));
        if quiet || !in_front { None } else { self.play(settings, kind, now) }
    }
}

pub fn flipped(before: &Value, after: &Value) -> Option<bool> {
    match (before, after) {
        (Value::Object(old), Value::Object(new)) => new.iter().find_map(|(key, value)| flipped(old.get(key).unwrap_or(&Value::Null), value)),
        (before, Value::Bool(now)) => (before != after).then_some(*now),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn on() -> SoundSettings {
        SoundSettings { on: true, ..Default::default() }
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn press(key: &str) -> KeyPress<'_> {
        KeyPress { key, ..Default::default() }
    }

    #[test]
    fn repeats_of_one_switch_are_dropped() {
        let (mut rules, t) = (SoundRules::default(), Instant::now());
        assert_eq!(rules.play(&on(), Kind::Click, t), Some(Kind::Click));
        assert_eq!(rules.play(&on(), Kind::Click, after(t, 24)), None);
        assert_eq!(rules.play(&on(), Kind::Key, after(t, 24)), Some(Kind::Key));
        assert_eq!(rules.play(&on(), Kind::Click, after(t, 25)), Some(Kind::Click));
        assert_eq!(rules.play(&SoundSettings::default(), Kind::Click, after(t, 99)), None);
        assert_eq!(rules.play(&on(), Kind::Click, t), None);
    }

    #[test]
    fn a_key_waits_for_the_first_answer_of_a_page_and_not_for_later_ones() {
        let (mut rules, t) = (SoundRules::default(), Instant::now());
        let first = rules.key_in_page(&on(), 1, &press("a"), t);
        assert_eq!(first.play, None);
        assert_eq!(rules.answer(&on(), first.ask.unwrap(), Field::Text, after(t, 20)), Some(Kind::Key));
        let second = rules.key_in_page(&on(), 1, &press(" "), after(t, 60));
        assert_eq!(second.play, Some(Kind::Space));
        assert_eq!(rules.answer(&on(), second.ask.unwrap(), Field::None, after(t, 90)), None);
        assert_eq!(rules.key_in_page(&on(), 1, &press("b"), after(t, 200)).play, None);
    }

    #[test]
    fn a_late_answer_and_a_page_without_a_field_stay_silent() {
        let (mut rules, t) = (SoundRules::default(), Instant::now());
        let question = rules.key_in_page(&on(), 1, &press("a"), t).ask.unwrap();
        assert_eq!(rules.answer(&on(), question, Field::Text, after(t, 100)), None);
        let question = rules.key_in_page(&on(), 2, &press("a"), t).ask.unwrap();
        assert_eq!(rules.answer(&on(), question, Field::None, after(t, 1)), None);
    }

    #[test]
    fn clicks_tab_and_enter_forget_the_field() {
        let (mut rules, t) = (SoundRules::default(), Instant::now());
        let fill = |rules: &mut SoundRules| rules.fields.insert(1, Field::Text);
        fill(&mut rules);
        assert_eq!(rules.pointer(&on(), Some(1), false, t), None);
        assert!(rules.fields.is_empty());
        fill(&mut rules);
        assert_eq!(rules.key_in_page(&on(), 1, &press("Tab"), t), KeySound::default());
        assert!(rules.fields.is_empty());
        fill(&mut rules);
        let enter = rules.key_in_page(&on(), 1, &press("Enter"), t);
        assert_eq!(enter.play, Some(Kind::Enter));
        rules.answer(&on(), enter.ask.unwrap(), Field::Text, t);
        assert!(rules.fields.is_empty());
    }

    #[test]
    fn passwords_sound_alike_and_shortcuts_not_at_all() {
        let (mut rules, t) = (SoundRules::default(), Instant::now());
        for (step, key) in ["q", " ", "Backspace", "Enter"].into_iter().enumerate() {
            let now = after(t, step as u64 * 50);
            assert_eq!(rules.key_in_interface(&on(), Field::Secret, &press(key), now), Some(Kind::Key));
        }
        let late = after(t, 1000);
        for silent in [
            press("ArrowLeft"),
            press("F2"),
            press(""),
            KeyPress { control: true, ..press("c") },
            KeyPress { alt: true, ..press("c") },
            KeyPress { meta: true, ..press("c") },
            KeyPress { repeat: true, ..press("a") },
        ] {
            assert_eq!(rules.key_in_interface(&on(), Field::Text, &silent, late), None);
            assert_eq!(rules.key_in_page(&on(), 1, &silent, late), KeySound::default());
        }
        let alt_gr = KeyPress { control: true, alt: true, ..press("ą") };
        assert_eq!(rules.key_in_interface(&on(), Field::Text, &alt_gr, late), Some(Kind::Key));
        assert_eq!(rules.key_in_interface(&on(), Field::None, &press("a"), after(t, 2000)), None);
    }

    #[test]
    fn many_tabs_make_one_sound_and_restored_ones_none() {
        let (mut rules, t) = (SoundRules::default(), Instant::now());
        assert_eq!(rules.tab_opened(&on(), true, t), None);
        assert_eq!(rules.start(&on(), t), Some(Kind::Start));
        assert_eq!(rules.tab_opened(&on(), true, t), Some(Kind::TabOpen));
        assert_eq!(rules.tab_opened(&on(), true, after(t, 200)), None);
        assert_eq!(rules.tab_opened(&on(), true, after(t, 449)), None);
        assert_eq!(rules.tab_closed(&on(), true, true, after(t, 700)), Some(Kind::TabClose));
        assert_eq!(rules.tab_closed(&on(), true, false, after(t, 2100)), None);
        assert_eq!(rules.tab_closed(&on(), false, false, after(t, 2400)), None);
        assert_eq!(rules.tab_closed(&on(), true, false, after(t, 2700)), Some(Kind::TabClose));
    }

    #[test]
    fn a_flipped_switch_is_found_at_the_top_and_one_level_down() {
        let before = json!({"bar": false, "size": 1, "sounds": {"on": false, "volume": 3}, "list": [false]});
        let with = |key: &str, value: Value| {
            let mut after = before.clone();
            after[key] = value;
            flipped(&before, &after)
        };
        assert_eq!(with("bar", json!(true)), Some(true));
        assert_eq!(with("sounds", json!({"on": true, "volume": 3})), Some(true));
        assert_eq!(with("sounds", json!({"on": false, "volume": 9})), None);
        assert_eq!(with("size", json!(2)), None);
        assert_eq!(with("list", json!([true])), None);
        assert_eq!(flipped(&json!({"a": {"b": {"c": true}}}), &json!({"a": {"b": {"c": false}}})), Some(false));
        assert_eq!(flipped(&before, &before), None);
        assert_eq!(flipped(&json!(null), &json!([true])), None);
    }

    #[test]
    fn answers_of_pages_are_read_strictly() {
        assert_eq!(Field::read("text"), Field::Text);
        assert_eq!(Field::read("\"secret\""), Field::Secret);
        for strange in ["", "null", "TEXT", "text secret"] {
            assert_eq!(Field::read(strange), Field::None);
        }
    }
}
