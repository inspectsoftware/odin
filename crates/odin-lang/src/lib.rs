use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Deserialize;

pub const LANGUAGES: [(&str, &str); 13] = [
    ("en", "English"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("fr", "Français"),
    ("pl", "Polski"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("tr", "Türkçe"),
    ("zh", "简体中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];

const SOURCES: [&str; 13] = [
    "{}",
    include_str!("../lang/ru.json"),
    include_str!("../lang/uk.json"),
    include_str!("../lang/de.json"),
    include_str!("../lang/es.json"),
    include_str!("../lang/fr.json"),
    include_str!("../lang/pl.json"),
    include_str!("../lang/it.json"),
    include_str!("../lang/pt.json"),
    include_str!("../lang/tr.json"),
    include_str!("../lang/zh.json"),
    include_str!("../lang/ja.json"),
    include_str!("../lang/ko.json"),
];

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Entry {
    Text(String),
    Forms(HashMap<String, String>),
}

pub type Dictionary = HashMap<String, Entry>;

static DICTIONARIES: [OnceLock<Dictionary>; 13] = [const { OnceLock::new() }; 13];
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn index_of(code: &str) -> Option<usize> {
    LANGUAGES.iter().position(|(known, _)| *known == code)
}

fn dictionary_at(index: usize) -> &'static Dictionary {
    DICTIONARIES[index].get_or_init(|| serde_json::from_str(SOURCES[index]).unwrap_or_default())
}

pub fn dictionary(code: &str) -> Option<&'static Dictionary> {
    index_of(code).map(dictionary_at)
}

pub fn set_language(code: &str) {
    CURRENT.store(index_of(code).unwrap_or(0), Ordering::Relaxed);
}

pub fn language() -> &'static str {
    LANGUAGES[CURRENT.load(Ordering::Relaxed)].0
}

pub fn pick<'a>(setting: &str, system: impl IntoIterator<Item = &'a str>) -> &'static str {
    let known = |code: &str| index_of(code).map(|index| LANGUAGES[index].0);
    known(setting)
        .or_else(|| {
            system.into_iter().find_map(|tag| {
                let code = tag.split(['-', '_']).next()?.to_ascii_lowercase();
                known(&code)
            })
        })
        .unwrap_or("en")
}

pub fn t(text: &'static str) -> &'static str {
    match dictionary_at(CURRENT.load(Ordering::Relaxed)).get(text) {
        Some(Entry::Text(found)) => found,
        _ => text,
    }
}

fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        let key = &rest[start + 1..start + length];
        match values.iter().find(|(name, _)| *name == key) {
            Some((_, value)) => out.push_str(value),
            None => out.push_str(&rest[start..=start + length]),
        }
        rest = &rest[start + length + 1..];
    }
    out.push_str(rest);
    out
}

pub fn tf(text: &'static str, values: &[(&str, &str)]) -> String {
    fill(t(text), values)
}

fn plural_form(code: &str, count: u64) -> &'static str {
    let (ten, hundred) = (count % 10, count % 100);
    match code {
        "zh" | "ja" | "ko" => "other",
        "fr" | "pt" => {
            if count < 2 {
                "one"
            } else {
                "other"
            }
        }
        "ru" | "uk" => match (ten, hundred) {
            (1, h) if h != 11 => "one",
            (2..=4, h) if !(12..=14).contains(&h) => "few",
            _ => "many",
        },
        "pl" => match (ten, hundred) {
            _ if count == 1 => "one",
            (2..=4, h) if !(12..=14).contains(&h) => "few",
            _ => "many",
        },
        _ => {
            if count == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

pub fn n(count: u64, one: &'static str, many: &'static str) -> String {
    let own = match dictionary_at(CURRENT.load(Ordering::Relaxed)).get(many) {
        Some(Entry::Forms(forms)) => forms
            .get(plural_form(language(), count))
            .or_else(|| forms.get("other"))
            .or_else(|| forms.get("many"))
            .map(String::as_str),
        _ => None,
    };
    let text = own.unwrap_or(if count == 1 { one } else { many });
    fill(text, &[("n", &count.to_string())])
}
