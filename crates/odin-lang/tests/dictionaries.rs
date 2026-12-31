use std::collections::BTreeSet;
use std::path::Path;

use odin_lang::{Entry, LANGUAGES, dictionary, n, pick, set_language, t, tf};

fn placeholders(text: &str) -> BTreeSet<String> {
    text.split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_owned()))
        .collect()
}

#[test]
fn every_dictionary_has_every_text() {
    let reference: BTreeSet<_> = dictionary("ru").unwrap().keys().collect();
    assert!(reference.len() > 900);
    for (code, _) in &LANGUAGES[1..] {
        let words = dictionary(code).unwrap();
        assert_eq!(words.keys().collect::<BTreeSet<_>>(), reference, "{code}");
        for (key, entry) in words {
            if let Entry::Text(text) = entry {
                assert_eq!(placeholders(text), placeholders(key), "{code}: {key}");
            }
        }
    }
}

#[test]
fn every_text_of_the_interface_is_translated() {
    let words = dictionary("ru").unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../odin-app/src");
    let mut found = 0;
    for file in std::fs::read_dir(source).unwrap() {
        let code = std::fs::read_to_string(file.unwrap().path()).unwrap();
        for call in [" t(\"", "(t(\"", "!t(\"", "&t(\"", "[t(\"", "tf(\"", "label(\""] {
            for part in code.split(call).skip(1) {
                let text = part.split('"').next().unwrap();
                assert!(words.contains_key(text), "not translated: {text}");
                found += 1;
            }
        }
    }
    assert!(found > 30, "only {found} texts found");
}

#[test]
fn every_text_of_the_parts_is_translated() {
    let words = dictionary("ru").unwrap();
    let parts: [&[&str]; 8] = [
        odin_cleaner::TEXTS,
        odin_control::TEXTS,
        odin_downloads::TEXTS,
        odin_keep::TEXTS,
        odin_keys::TEXTS,
        odin_mods::TEXTS,
        odin_shield::TEXTS,
        odin_sounds::TEXTS,
    ];
    for text in parts.into_iter().flatten() {
        assert!(words.contains_key(*text), "not translated: {text}");
    }
}

#[test]
fn languages_are_picked_and_spoken() {
    assert_eq!(pick("system", ["ru-RU", "en-US"]), "ru");
    assert_eq!(pick("system", ["cs-CZ", "de"]), "de");
    assert_eq!(pick("system", ["cs-CZ"]), "en");
    assert_eq!(pick("ja", ["ru-RU"]), "ja");

    set_language("ru");
    assert_eq!(t("New tab"), "Новая вкладка");
    assert_eq!(n(1, "{n} tab", "{n} tabs"), "1 вкладка");
    assert_eq!(n(3, "{n} tab", "{n} tabs"), "3 вкладки");
    assert_eq!(n(11, "{n} tab", "{n} tabs"), "11 вкладок");
    assert!(tf("Version {version}", &[("version", "0.1.0")]).ends_with("0.1.0"));
    set_language("en");
    assert_eq!(n(1, "{n} tab", "{n} tabs"), "1 tab");
    assert_eq!(t("Not a known text"), "Not a known text");
}
