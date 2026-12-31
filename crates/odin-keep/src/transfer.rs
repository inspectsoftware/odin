use std::borrow::Cow;
use std::io::ErrorKind;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::clock::{Words, from_iso, iso, now};
use crate::file;
use crate::sets::{KeptTab, KeptWindow, Scope, Space, TITLE, TabSet, Trouble, named, within};
use crate::spaces::{UNNAMED, cut, icon_or_plain, name_or};

const FORMAT: &str = "odin-tabs";
const BYTES: u64 = 5_000_000;
const WINDOWS: usize = 20;
const WORKSPACES: usize = 40;
const ADDRESS: usize = 8000;
pub const TABS: usize = 1000;
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

#[derive(Serialize)]
struct Export<'a> {
    format: &'a str,
    version: u32,
    name: &'a str,
    saved: String,
    windows: &'a [KeptWindow],
}

pub fn export(set: &TabSet) -> Vec<u8> {
    let export = Export { format: FORMAT, version: 1, name: &set.name, saved: iso(set.time), windows: &set.windows };
    let mut bytes = serde_json::to_vec_pretty(&export).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

pub fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches(['.', ' ']);
    let stem = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    let is_device = RESERVED.contains(&stem.as_str())
        || ["com", "lpt"].iter().any(|port| stem.strip_prefix(port).is_some_and(|rest| rest.chars().count() == 1));
    if clean.is_empty() || is_device { "Odin.json".into() } else { format!("{clean}.json") }
}

pub fn import(path: &Path, words: Words) -> Result<TabSet, Trouble> {
    let bytes = file::read(path, BYTES).map_err(|error| match error.kind() {
        ErrorKind::FileTooLarge => Trouble::TooBig,
        _ => Trouble::Unreadable,
    })?;
    read(&bytes, words)
}

fn read(bytes: &[u8], words: Words) -> Result<TabSet, Trouble> {
    let text = String::from_utf8_lossy(bytes);
    let raw: Value = serde_json::from_str(&whole_letters(text.trim_start_matches('\u{feff}'))).map_err(|_| Trouble::Unreadable)?;
    let windows = raw["windows"].as_array().filter(|_| raw["format"] == FORMAT).ok_or(Trouble::Foreign)?;
    let windows: Vec<KeptWindow> =
        windows.iter().take(WINDOWS).map(|window| read_window(window, words)).filter(|window| !window.tabs.is_empty()).collect();
    if windows.is_empty() {
        return Err(Trouble::NoPages);
    }
    if windows.iter().map(|window| window.tabs.len()).sum::<usize>() > TABS {
        return Err(Trouble::TooManyTabs);
    }
    let now = now();
    Ok(TabSet {
        id: 0,
        name: named(raw["name"].as_str().unwrap_or_default(), now, words),
        time: raw["saved"].as_str().and_then(from_iso).filter(|time| *time < now).unwrap_or(now),
        scope: if windows.len() > 1 { Scope::All } else { Scope::Window },
        windows,
    })
}

fn place(raw: &Value, length: usize) -> usize {
    raw.as_u64().and_then(|place| usize::try_from(place).ok()).map_or(0, |place| within(place, length))
}

fn read_window(raw: &Value, words: Words) -> KeptWindow {
    let list = |name: &str| raw[name].as_array().map(Vec::as_slice).unwrap_or_default();
    let space = |raw: &Value| Space {
        name: name_or(raw["name"].as_str().unwrap_or_default(), (words.t)(UNNAMED)),
        icon: icon_or_plain(raw["icon"].as_str().unwrap_or_default()),
    };
    let mut workspaces: Vec<Space> = list("workspaces").iter().take(WORKSPACES).map(space).collect();
    if workspaces.is_empty() {
        workspaces.push(space(&Value::Null));
    }
    let tabs: Vec<KeptTab> = list("tabs").iter().filter_map(|tab| read_tab(tab, workspaces.len())).collect();
    KeptWindow { workspace: place(&raw["workspace"], workspaces.len()), active: place(&raw["active"], tabs.len()), workspaces, tabs }
}

fn read_tab(raw: &Value, workspaces: usize) -> Option<KeptTab> {
    let address = raw["url"].as_str().filter(|address| address.encode_utf16().take(ADDRESS + 1).count() <= ADDRESS)?;
    let url = Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
    Some(KeptTab {
        url: url.into(),
        title: cut(raw["title"].as_str().unwrap_or_default(), TITLE),
        pinned: raw["pinned"] == true,
        workspace: place(&raw["workspace"], workspaces),
    })
}

fn unit(text: &[u8]) -> Option<u16> {
    let digits = text.get(..6)?.strip_prefix(b"\\u")?;
    let digits = std::str::from_utf8(digits).ok().filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u16::from_str_radix(digits, 16).ok()
}

// Odin 0.1 cut long titles in the middle of an emoji, and serde_json refuses a whole file for half a letter.
fn whole_letters(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(next) = bytes[at..].iter().position(|b| *b == b'\\') {
        at += next;
        at += match (unit(&bytes[at..]), bytes.get(at + 6..).and_then(unit)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                out.push_str(&text[copied..at]);
                out.push_str("\\ufffd");
                copied = at + 6;
                6
            }
            (Some(_), _) => 6,
            _ => 2,
        };
        at = at.min(bytes.len());
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Folder;
    use crate::sets::Kept;
    use crate::sets::tests::{WORDS, window};
    use std::fs;

    fn import_text(text: &str) -> Result<TabSet, Trouble> {
        read(text.as_bytes(), WORDS)
    }

    fn with_tabs(tabs: &str) -> String {
        format!(r#"{{"format":"odin-tabs","windows":[{{"tabs":[{tabs}]}}]}}"#)
    }

    #[test]
    fn what_goes_out_comes_back() {
        let folder = Folder::new("transfer");
        let (mut kept, _) = Kept::open(&folder.0);
        let id = kept.save(window(&["https://a.example/", "https://b.example/ж"]), "Trip", Scope::Window, WORDS).unwrap();
        let set = kept.get(id).unwrap().clone();
        let path = folder.0.join(set.export_name(WORDS));
        assert!(path.ends_with("Trip.json"));
        set.export(&path).unwrap();
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend(fs::read(&path).unwrap());
        fs::write(&path, bytes).unwrap();
        let new = kept.import(&path, WORDS).unwrap();
        let new = kept.get(new).unwrap();
        assert_ne!(new.id, set.id);
        assert_eq!((&new.name, new.time, new.scope), (&set.name, set.time, set.scope));
        assert_eq!(new.windows[0].tabs[1].url, "https://b.example/%D0%B6");
        assert_eq!(new.windows[0].workspaces, set.windows[0].workspaces);
        assert_eq!(set.export(&folder.0), Err(Trouble::NotWritten));
    }

    #[test]
    fn a_file_of_the_old_odin_is_read() {
        let set = import_text(
            r#"{"format":"odin-tabs","version":1,"name":"From a file","saved":"2026-01-02T03:04:05.006Z","windows":[{"workspaces":[{"name":"Personal","icon":"house"},{"name":"Work","icon":"briefcase"}],"workspace":1,"active":1,"tabs":[
            {"url":"https://a.example/","title":"half \ud83d","pinned":true,"workspace":0},{"url":"https://b.example/","title":"\ud83d\ude00 \\ud83d","pinned":false,"workspace":1}]}]}"#,
        )
        .unwrap();
        assert_eq!((set.name.as_str(), iso(set.time).as_str()), ("From a file", "2026-01-02T03:04:05.006Z"));
        let window = &set.windows[0];
        assert_eq!((window.workspace, window.active, window.tabs[0].pinned), (1, 1, true));
        assert_eq!((window.tabs[0].title.as_str(), window.tabs[1].title.as_str()), ("half \u{fffd}", "😀 \\ud83d"));
    }

    #[test]
    fn only_web_pages_come_in() {
        let long = format!(r#"{{"url":"https://a.example/{}"}}"#, "x".repeat(ADDRESS));
        let tabs = [
            r#"{"url":"HTTPS://A.example","title":7,"pinned":"yes","workspace":-1}"#,
            r#"{"url":"javascript:alert(1)"},{"url":"odin://settings/"},{"url":"file:///C:/x.html"},{"url":7},null,[],{"url":"https://"}"#,
            &long,
        ]
        .join(",");
        let set = import_text(&with_tabs(&tabs)).unwrap();
        assert_eq!(set.windows[0].tabs, [KeptTab { url: "https://a.example/".into(), title: String::new(), pinned: false, workspace: 0 }]);
        assert_eq!(set.windows[0].workspaces, [Space { name: "Workspace".into(), icon: "folder".into() }]);
        assert!(!set.name.is_empty() && set.time <= now());
    }

    #[test]
    fn bad_files_are_refused_with_a_reason() {
        let tab = r#"{"url":"https://a.example/"}"#;
        let many = |count| with_tabs(&vec![tab; count].join(","));
        assert!(import_text(&many(TABS)).is_ok());
        assert_eq!(import_text(&many(TABS + 1)), Err(Trouble::TooManyTabs));
        for (text, trouble) in [
            ("", Trouble::Unreadable),
            ("{", Trouble::Unreadable),
            (&"[".repeat(100_000), Trouble::Unreadable),
            (r#"{"a":"\ud8"#, Trouble::Unreadable),
            (r#"{"a":"\"#, Trouble::Unreadable),
            ("[]", Trouble::Foreign),
            ("null", Trouble::Foreign),
            (r#"{"format":"odin-tabs","windows":{}}"#, Trouble::Foreign),
            (r#"{"format":"other","windows":[]}"#, Trouble::Foreign),
            (r#"{"format":"odin-tabs","windows":[null,3,{"tabs":[{"url":"about:blank"}]}]}"#, Trouble::NoPages),
        ] {
            assert_eq!(import_text(text), Err(trouble), "{}", &text[..text.len().min(60)]);
        }
        assert_eq!(Trouble::TooManyTabs.message(|text| text), "There are more than 1000 tabs in this file.");
        let folder = Folder::new("big");
        let path = folder.0.join("big.json");
        fs::write(&path, vec![b' '; BYTES as usize + 1]).unwrap();
        assert_eq!(import(&path, WORDS), Err(Trouble::TooBig));
        assert_eq!(import(&folder.0.join("none.json"), WORDS), Err(Trouble::Unreadable));
        assert_eq!(import(&folder.0, WORDS), Err(Trouble::Unreadable));
    }

    #[test]
    fn a_name_becomes_a_name_of_a_file() {
        for (name, file) in [
            (r"a/b\c: 12:30?", "a b c 12 30.json"),
            ("..", "Odin.json"),
            ("Con", "Odin.json"),
            ("com1.x", "Odin.json"),
            ("Common", "Common.json"),
            ("Поездка\u{0}", "Поездка.json"),
        ] {
            assert_eq!(file_name(name), file);
        }
    }
}
