use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::route::Choices;

const DIALS: [(&str, &str, &str); 6] = [
    ("youtube", "YouTube", "https://www.youtube.com/"),
    ("wikipedia", "Wikipedia", "https://www.wikipedia.org/"),
    ("github", "GitHub", "https://github.com/"),
    ("reddit", "Reddit", "https://www.reddit.com/"),
    ("twitch", "Twitch", "https://www.twitch.tv/"),
    ("steam", "Steam", "https://store.steampowered.com/"),
];

pub const PANELS: [(&str, &str, &str, &str); 19] = [
    ("telegram", "Telegram", "https://web.telegram.org/", "telegram"),
    ("whatsapp", "WhatsApp", "https://web.whatsapp.com/", "whatsapp"),
    ("discord", "Discord", "https://discord.com/app", "discord"),
    ("messenger", "Messenger", "https://www.messenger.com/", "messenger"),
    ("instagram", "Instagram", "https://www.instagram.com/", "instagram"),
    ("x", "X", "https://x.com/", "x"),
    ("reddit", "Reddit", "https://www.reddit.com/", "reddit"),
    ("youtubemusic", "YouTube Music", "https://music.youtube.com/", "youtubemusic"),
    ("soundcloud", "SoundCloud", "https://soundcloud.com/", "soundcloud"),
    ("spotify", "Spotify", "https://open.spotify.com/", "spotify"),
    ("applemusic", "Apple Music", "https://music.apple.com/", "applemusic"),
    ("deezer", "Deezer", "https://www.deezer.com/", "deezer"),
    ("bandcamp", "Bandcamp", "https://bandcamp.com/", "bandcamp"),
    ("yandexmusic", "Yandex Music", "https://music.yandex.ru/", ""),
    ("tidal", "Tidal", "https://tidal.com/", "tidal"),
    ("vkmusic", "VK Music", "https://vk.com/audio", "vk"),
    ("claude", "Claude", "https://claude.ai/", "claude"),
    ("gmail", "Gmail", "https://mail.google.com/", "gmail"),
    ("twitch", "Twitch", "https://www.twitch.tv/", "twitch"),
];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Dial {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Panel {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl Panel {
    pub fn ready(id: &str) -> Option<Self> {
        let (id, name, url, icon) = PANELS.iter().find(|panel| panel.0 == id)?;
        Some(Self { id: (*id).into(), name: (*name).into(), url: (*url).into(), icon: (!icon.is_empty()).then(|| (*icon).into()) })
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Graphics {
    #[default]
    Full,
    Capped,
    Light,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PopoutMode {
    Never,
    #[default]
    Except,
    Only,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Popout {
    pub mode: PopoutMode,
    pub apps: Vec<String>,
    pub opacity: u8,
    pub corner: bool,
    pub place: Option<[i32; 4]>,
    pub film_width: Option<f32>,
    pub tab_size: Option<[f32; 2]>,
}

impl Default for Popout {
    fn default() -> Self {
        Self { mode: PopoutMode::Except, apps: Vec::new(), opacity: 100, corner: true, place: None, film_width: None, tab_size: None }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ClearOnExit {
    pub history: bool,
    pub cookies: bool,
    pub cache: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub engine: String,
    pub custom_search: String,
    pub restore: bool,
    pub intro: bool,
    pub appearance: odin_mods::Appearance,
    pub wallpaper_stamp: u64,
    pub backdrop_stamp: u64,
    pub dials: Vec<Dial>,
    pub panels: Vec<Panel>,
    pub panel_width: f32,
    pub shortcuts: odin_keys::Keys,
    pub remember_history: bool,
    pub engines: Choices,
    pub shield: odin_shield::Settings,
    pub block_popups: bool,
    pub clear_on_exit: ClearOnExit,
    pub keep_cookies: Vec<String>,
    pub ask_where_to_save: bool,
    pub downloads_folder: String,
    pub snooze_minutes: u32,
    pub never_sleep: Vec<String>,
    pub keep_sessions: u32,
    pub limits: odin_control::Limits,
    pub graphics: Graphics,
    pub quiet_background: bool,
    pub background_quality: bool,
    pub storage: odin_cleaner::Storage,
    pub sounds: odin_sounds::SoundSettings,
    pub own_sounds: std::collections::BTreeMap<String, String>,
    pub player: odin_sounds::PlayerSettings,
    pub popout: Popout,
    pub auto_update: bool,
    pub zooms: std::collections::BTreeMap<String, f32>,
}

impl Settings {
    pub fn zoom_of(&self, url: &str, before: f32) -> f32 {
        crate::address::site(url).map_or(before, |site| self.zooms.get(&site).copied().unwrap_or(1.0))
    }

    pub fn own_search(&self) -> Option<String> {
        let address = self.custom_search.trim();
        let web = address.starts_with("https://") || address.starts_with("http://");
        (web && address.contains("%s") && url::Url::parse(&address.replace("%s", "odin")).is_ok()).then(|| address.to_owned())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            engine: "duckduckgo".into(),
            custom_search: String::new(),
            restore: true,
            intro: true,
            appearance: odin_mods::Appearance::default(),
            wallpaper_stamp: 0,
            backdrop_stamp: 0,
            dials: DIALS
                .iter()
                .map(|(icon, name, url)| Dial { name: (*name).into(), url: (*url).into(), icon: Some((*icon).into()) })
                .collect(),
            panels: ["telegram", "whatsapp", "discord", "youtubemusic"].into_iter().filter_map(Panel::ready).collect(),
            panel_width: 400.0,
            shortcuts: odin_keys::Keys::default(),
            remember_history: true,
            engines: Choices::new(),
            shield: odin_shield::Settings::default(),
            block_popups: true,
            clear_on_exit: ClearOnExit::default(),
            keep_cookies: Vec::new(),
            ask_where_to_save: false,
            downloads_folder: String::new(),
            snooze_minutes: 60,
            never_sleep: Vec::new(),
            keep_sessions: 10,
            limits: odin_control::Limits::default(),
            graphics: Graphics::Full,
            quiet_background: true,
            background_quality: true,
            storage: odin_cleaner::Storage::default(),
            sounds: odin_sounds::SoundSettings::default(),
            own_sounds: std::collections::BTreeMap::new(),
            player: odin_sounds::PlayerSettings::default(),
            popout: Popout::default(),
            auto_update: true,
            zooms: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub workspaces: odin_keep::Workspaces,
    pub time: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<SavedTab>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub workspace: u32,
    pub pinned: bool,
    pub muted: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub behind: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ahead: Vec<String>,
}

pub fn read<T: Default + DeserializeOwned + Serialize>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_else(|_| {
        let saved = serde_json::from_str(text).unwrap_or_default();
        let usual = serde_json::to_value(T::default()).unwrap_or_default();
        let known = known_part(&saved, Some(&usual), &|value| T::deserialize(value).is_ok());
        known.and_then(|known| serde_json::from_value(known).ok()).unwrap_or_default()
    })
}

fn known_part(saved: &Value, usual: Option<&Value>, fits: &dyn Fn(&Value) -> bool) -> Option<Value> {
    if fits(saved) {
        return Some(saved.clone());
    }
    let known = match saved {
        Value::Object(saved) => {
            let mut known = usual.and_then(Value::as_object).cloned().unwrap_or_default();
            for (name, value) in saved {
                let with = |value: &Value| {
                    let mut whole: Map<String, Value> = known.clone();
                    whole.insert(name.clone(), value.clone());
                    fits(&Value::Object(whole))
                };
                if let Some(value) = known_part(value, known.get(name), &with) {
                    known.insert(name.clone(), value);
                }
            }
            Value::Object(known)
        }
        Value::Array(saved) => {
            let alone = |one: &Value| fits(&Value::Array(vec![one.clone()]));
            Value::Array(saved.iter().filter_map(|one| known_part(one, None, &alone)).collect())
        }
        _ => return None,
    };
    fits(&known).then_some(known)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_unknown_settings_are_fine() {
        let settings: Settings = serde_json::from_str(r#"{"appearance":{"own":{"theme":"bone"}},"from_the_future":1}"#).unwrap();
        assert_eq!(settings.appearance.own.theme, odin_mods::Theme::Bone);
        assert_eq!(settings.engine, "duckduckgo");
    }

    #[test]
    fn an_own_search_engine_needs_a_web_address_with_a_place_for_the_words() {
        let own = |address: &str| Settings { custom_search: address.to_owned(), ..Settings::default() }.own_search();
        assert_eq!(own(" https://find.example/?q=%s ").as_deref(), Some("https://find.example/?q=%s"));
        assert_eq!(own("https://%s.find.example/").as_deref(), Some("https://%s.find.example/"));
        for bad in ["", "https://find.example/", "find.example/?q=%s", "file:///%s", "javascript:%s", "https://?%s"] {
            assert_eq!(own(bad), None, "{bad}");
        }
    }

    #[test]
    fn one_unknown_value_does_not_cost_the_other_settings() {
        let settings: Settings = read(
            r#"{"engine":"brave","graphics":"from_the_future","popout":{"opacity":900,"corner":false},"engines":{"a.example":"chromium","b.example":"third"},
            "dials":[{"name":"Mine","url":"https://mine.example/"},{"name":5}],"appearance":{"own":{"theme":"aurora","clock_24h":false}}}"#,
        );
        assert_eq!((settings.engine.as_str(), settings.graphics), ("brave", Graphics::Full));
        assert_eq!((settings.popout.opacity, settings.popout.corner), (100, false));
        assert_eq!(settings.engines.len(), 1);
        assert_eq!(settings.dials.len(), 1);
        assert!(!settings.appearance.own.clock_24h);
        assert_eq!(read::<Settings>(r#"{"engine":"bra"#), Settings::default());
        assert_eq!(read::<Settings>("[]"), Settings::default());
    }

    #[test]
    fn a_site_keeps_its_zoom() {
        let settings: Settings = read(r#"{"zooms":{"example.com":1.5}}"#);
        assert_eq!(settings.zoom_of("https://www.example.com/a?b", 1.0), 1.5);
        assert_eq!(settings.zoom_of("https://other.example/", 1.5), 1.0);
        assert_eq!(settings.zoom_of("about:blank", 1.25), 1.25);
    }

    #[test]
    fn a_session_keeps_the_tabs_it_can_read() {
        let session: Session = read(r#"{"tabs":[{"url":"https://a.example/","muted":"maybe"},"x",{"url":"https://b.example/","workspace":2}],"active":-1,"time":7}"#);
        let urls: Vec<&str> = session.tabs.iter().map(|tab| tab.url.as_str()).filter(|url| !url.is_empty()).collect();
        assert_eq!(urls, ["https://a.example/", "https://b.example/"]);
        assert_eq!((session.active, session.time), (0, 7));
    }
}
