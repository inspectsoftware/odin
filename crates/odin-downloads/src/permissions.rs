use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::http::is_this_computer;
use crate::kept::Kept;

pub const WANTS: &str = "wants to {what}";
pub const EXTERNAL: &str = "wants to open another app: {target}";
pub const SILENT: [&str; 6] = ["fullscreen", "pointerLock", "keyboardLock", "clipboard-sanitized-write", "mediaKeySystem", "speaker-selection"];

const FILE: &str = "permissions.json";
const MOST_SITES: usize = 5_000;
const LONGEST_TARGET: usize = 200;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Permission {
    #[serde(rename = "camera")]
    Camera,
    #[serde(rename = "microphone")]
    Microphone,
    #[serde(rename = "geolocation")]
    Geolocation,
    #[serde(rename = "notifications")]
    Notifications,
    #[serde(rename = "clipboard-read")]
    ClipboardRead,
    #[serde(rename = "midi")]
    Midi,
    #[serde(rename = "midiSysex")]
    MidiSysex,
    #[serde(rename = "idle-detection")]
    IdleDetection,
    #[serde(rename = "downloads")]
    Downloads,
}

impl Permission {
    pub const ALL: [Self; 9] = [
        Self::Camera,
        Self::Microphone,
        Self::Geolocation,
        Self::Notifications,
        Self::ClipboardRead,
        Self::Midi,
        Self::MidiSysex,
        Self::IdleDetection,
        Self::Downloads,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Geolocation => "geolocation",
            Self::Notifications => "notifications",
            Self::ClipboardRead => "clipboard-read",
            Self::Midi => "midi",
            Self::MidiSysex => "midiSysex",
            Self::IdleDetection => "idle-detection",
            Self::Downloads => "downloads",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.id() == id)
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "mic",
            Self::Geolocation => "map-pin",
            Self::Notifications => "bell",
            Self::ClipboardRead => "copy",
            Self::Midi | Self::MidiSysex => "music",
            Self::IdleDetection => "clock",
            Self::Downloads => "download",
        }
    }

    pub fn wish(self) -> &'static str {
        match self {
            Self::Camera => "use your camera",
            Self::Microphone => "use your microphone",
            Self::Geolocation => "know your location",
            Self::Notifications => "show notifications",
            Self::ClipboardRead => "read your clipboard",
            Self::Midi => "use MIDI devices",
            Self::MidiSysex => "control MIDI devices",
            Self::IdleDetection => "know when you are away",
            Self::Downloads => "download several files",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Geolocation => "location",
            Self::Notifications => "notifications",
            Self::ClipboardRead => "clipboard",
            Self::Midi => "MIDI devices",
            Self::MidiSysex => "control of MIDI devices",
            Self::IdleDetection => "your absence",
            Self::Downloads => "several downloads",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Allow,
    Deny,
}

impl Choice {
    pub fn text(self) -> &'static str {
        match self {
            Self::Allow => "allowed",
            Self::Deny => "blocked",
        }
    }

    pub fn label(choice: Option<Self>) -> &'static str {
        match choice {
            None => "Ask",
            Some(Self::Allow) => "Allow",
            Some(Self::Deny) => "Block",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Allow,
    Deny,
    Ask,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Block,
    Once,
    Allow,
}

impl Answer {
    pub const ALL: [Self; 3] = [Self::Block, Self::Once, Self::Allow];

    pub fn text(self) -> &'static str {
        match self {
            Self::Block => "Block",
            Self::Once => "Allow once",
            Self::Allow => "Allow",
        }
    }

    pub fn is_yes(self) -> bool {
        self != Self::Block
    }
}

type Rules = BTreeMap<Permission, Choice>;
type Sites = BTreeMap<String, Rules>;

pub struct Permissions {
    file: Option<Kept>,
    kept: Sites,
    private: Sites,
}

pub fn wishes(wanted: &[Permission]) -> Vec<&'static str> {
    match wanted {
        [Permission::Camera, Permission::Microphone] | [Permission::Microphone, Permission::Camera] => vec!["use your camera and microphone"],
        _ => wanted.iter().map(|permission| permission.wish()).collect(),
    }
}

pub fn external_target(address: &str) -> String {
    address.chars().filter(|sign| !sign.is_control()).take(LONGEST_TARGET).collect()
}

pub(crate) fn origin_of(url: &Url) -> Option<String> {
    let origin = url.origin();
    (origin.is_tuple() && matches!(url.scheme(), "http" | "https")).then(|| origin.ascii_serialization())
}

fn site(origin: &str, rules: &Value) -> Option<(String, Rules)> {
    let known = Url::parse(origin).ok().and_then(|url| origin_of(&url))?;
    let rules: Rules = rules
        .as_object()?
        .iter()
        .filter_map(|(id, choice)| Some((Permission::from_id(id)?, Choice::deserialize(choice).ok()?)))
        .collect();
    (known == origin && !rules.is_empty()).then_some((known, rules))
}

impl Permissions {
    pub fn open(folder: Option<&Path>) -> Self {
        let (file, found) = folder.map(|folder| Kept::open::<serde_json::Map<String, Value>>(folder.join(FILE))).unzip();
        let found = found.flatten().unwrap_or_default();
        let kept = found.iter().filter_map(|(origin, rules)| site(origin, rules)).take(MOST_SITES).collect();
        Self { file, kept, private: Sites::new() }
    }

    fn save(&self) -> io::Result<()> {
        self.file.as_ref().map_or(Ok(()), |file| file.save(&self.kept))
    }

    fn sites_of(&self, private: bool) -> &Sites {
        if private { &self.private } else { &self.kept }
    }

    pub fn choice(&self, page: &Url, permission: Permission, private: bool) -> Option<Choice> {
        self.sites_of(private).get(&origin_of(page)?)?.get(&permission).copied()
    }

    pub fn decide(&self, page: &Url, wanted: &[Permission], private: bool) -> Decision {
        let secured = wanted.iter().all(|permission| *permission == Permission::Downloads) || page.scheme() == "https" || is_this_computer(page);
        if wanted.is_empty() || origin_of(page).is_none() || !secured {
            return Decision::Deny;
        }
        let known: Vec<_> = wanted.iter().map(|permission| self.choice(page, *permission, private)).collect();
        if known.contains(&Some(Choice::Deny)) {
            Decision::Deny
        } else if known.contains(&None) {
            Decision::Ask
        } else {
            Decision::Allow
        }
    }

    pub fn answer(&mut self, page: &Url, wanted: &[Permission], answer: Answer, private: bool) -> io::Result<()> {
        let choice = match answer {
            Answer::Once => return Ok(()),
            Answer::Allow => Choice::Allow,
            Answer::Block => Choice::Deny,
        };
        self.change(page, wanted, Some(choice), private)
    }

    pub fn set(&mut self, page: &Url, permission: Permission, choice: Option<Choice>, private: bool) -> io::Result<()> {
        self.change(page, &[permission], choice, private)
    }

    fn change(&mut self, page: &Url, wanted: &[Permission], choice: Option<Choice>, private: bool) -> io::Result<()> {
        let Some(origin) = origin_of(page) else {
            return Ok(());
        };
        let sites = if private { &mut self.private } else { &mut self.kept };
        let rules = sites.entry(origin.clone()).or_default();
        for permission in wanted {
            match choice {
                Some(choice) => rules.insert(*permission, choice),
                None => rules.remove(permission),
            };
        }
        if rules.is_empty() {
            sites.remove(&origin);
        }
        if private { Ok(()) } else { self.save() }
    }

    pub fn sites(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = (Permission, Choice)>)> {
        self.kept.iter().map(|(origin, rules)| (origin.as_str(), rules.iter().map(|(permission, choice)| (*permission, *choice))))
    }

    pub fn forget(&mut self, origin: &str) -> io::Result<()> {
        self.kept.remove(origin);
        self.save()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.kept.clear();
        self.save()
    }

    pub fn end_private(&mut self) {
        self.private.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    const CALL: [Permission; 2] = [Permission::Camera, Permission::Microphone];

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn answers_are_remembered_for_the_whole_site_and_survive_a_restart() {
        let folder = Folder::new("permissions");
        let page = url("https://a.example/room?x#y");
        let mut permissions = Permissions::open(Some(&folder));
        assert_eq!(permissions.decide(&page, &CALL, false), Decision::Ask);
        permissions.answer(&page, &CALL, Answer::Once, false).unwrap();
        assert_eq!(permissions.decide(&page, &CALL, false), Decision::Ask);
        permissions.answer(&page, &CALL, Answer::Allow, false).unwrap();
        let mut permissions = Permissions::open(Some(&folder));
        assert_eq!(permissions.decide(&url("https://a.example/"), &CALL, false), Decision::Allow);
        assert_eq!(permissions.decide(&url("https://a.example:444/"), &CALL, false), Decision::Ask);
        permissions.set(&page, Permission::Camera, Some(Choice::Deny), false).unwrap();
        assert_eq!(permissions.decide(&page, &CALL, false), Decision::Deny);
        assert_eq!(permissions.decide(&page, &[Permission::Microphone], false), Decision::Allow);
        permissions.set(&page, Permission::Camera, None, false).unwrap();
        assert_eq!(permissions.decide(&page, &CALL, false), Decision::Ask);
        permissions.forget("https://a.example").unwrap();
        assert_eq!(Permissions::open(Some(&folder)).sites().count(), 0);
    }

    #[test]
    fn private_answers_stay_in_memory_and_apart() {
        let folder = Folder::new("private-permissions");
        let page = url("https://a.example/");
        let mut permissions = Permissions::open(Some(&folder));
        permissions.answer(&page, &CALL, Answer::Allow, false).unwrap();
        assert_eq!(permissions.decide(&page, &CALL, true), Decision::Ask);
        permissions.answer(&page, &CALL, Answer::Block, true).unwrap();
        assert_eq!(permissions.decide(&page, &CALL, true), Decision::Deny);
        assert_eq!(permissions.decide(&page, &CALL, false), Decision::Allow);
        assert!(!std::fs::read_to_string(folder.join(FILE)).unwrap().contains("deny"));
        permissions.end_private();
        assert_eq!(permissions.decide(&page, &CALL, true), Decision::Ask);
    }

    #[test]
    fn pages_without_an_origin_or_encryption_get_nothing() {
        let permissions = Permissions::open(None);
        for page in ["data:text/html,x", "file:///C:/a.html", "about:blank", "odin://start/", "http://a.example/", "blob:https://a.example/1"] {
            assert_eq!(permissions.decide(&url(page), &CALL, false), Decision::Deny, "{page}");
        }
        assert_eq!(permissions.decide(&url("http://localhost:3000/"), &CALL, false), Decision::Ask);
        assert_eq!(permissions.decide(&url("http://a.example/"), &[Permission::Downloads], false), Decision::Ask);
        assert_eq!(permissions.decide(&url("https://a.example/"), &[], false), Decision::Deny);
    }

    #[test]
    fn a_strange_file_gives_only_what_is_understood() {
        let folder = Folder::new("strange-permissions");
        let file = folder.join(FILE);
        let text = r#"{"https://a.example":{"camera":"allow","telepathy":"allow","midi":7},"https://a.example/path":{"camera":"allow"},"nonsense":{"camera":"allow"},"https://b.example":[],"data:x":{"camera":"allow"}}"#;
        std::fs::write(&file, text).unwrap();
        let permissions = Permissions::open(Some(&folder));
        let found: Vec<_> = permissions.sites().map(|(origin, rules)| (origin.to_owned(), rules.collect::<Vec<_>>())).collect();
        assert_eq!(found, [("https://a.example".to_owned(), vec![(Permission::Camera, Choice::Allow)])]);
        std::fs::write(&file, "{{{{").unwrap();
        assert_eq!(Permissions::open(Some(&folder)).sites().count(), 0);
        assert!(folder.join("permissions.damaged").exists());
    }

    #[test]
    fn questions_name_what_the_site_wants() {
        assert_eq!(wishes(&CALL), ["use your camera and microphone"]);
        assert_eq!(wishes(&[Permission::Midi, Permission::MidiSysex]), ["use MIDI devices", "control MIDI devices"]);
        assert_eq!(external_target(&format!("steam:\r\n{}", "x".repeat(900))).len(), LONGEST_TARGET);
        for permission in Permission::ALL {
            assert_eq!(serde_json::to_value(permission).unwrap(), permission.id());
        }
    }
}
