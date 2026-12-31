use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::choices::{Backdrop, SoundPack, Wallpaper};
use crate::color::Rgb;
use crate::look::Colors;
use crate::outfit::Worn;
use crate::picture::Picture;
use crate::settings::{Json, LookPatch, LookSettings, camel_keys, cut_css};

const FORMAT: u64 = 1;
const MAX_FILE: u64 = 15_000_000;
const MAX_ID: usize = 41;
const MAX_NAME: usize = 40;
const MAX_DESCRIPTION: usize = 240;
const MAX_VERSION: usize = 16;

pub const EXTENSION: &str = "odinmod";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    TooLarge,
    NotAMod,
    OtherVersion,
    Gone,
    ReadyMade,
    TooMany,
    Unreadable,
    Unwritable,
}

impl Trouble {
    pub fn text(self) -> &'static str {
        match self {
            Self::TooLarge => "This file is too large for a mod.",
            Self::NotAMod => "This file is not a mod of Odin.",
            Self::OtherVersion => "This mod was made for another version of Odin.",
            Self::Gone => "This mod is not here any more.",
            Self::ReadyMade => "A ready-made mod cannot be changed.",
            Self::TooMany => "There are too many mods. Delete some first.",
            Self::Unreadable => "This file could not be read.",
            Self::Unwritable => "The file could not be written.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Wallpaper,
    Backdrop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words<'a> {
    Key(&'static str),
    Own(&'a str),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub author: String,
    pub description: String,
}

impl About {
    fn cleaned(&self) -> Self {
        Self {
            name: one_line(&self.name, MAX_NAME),
            author: one_line(&self.author, MAX_NAME),
            description: one_line(&self.description, MAX_DESCRIPTION),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReadyWords {
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub id: String,
    pub about: About,
    pub version: String,
    pub look: LookPatch,
    pub sounds: Option<SoundPack>,
    pub interface_css: String,
    pub wallpaper_size: usize,
    pub backdrop_size: usize,
    pub(crate) ready: Option<ReadyWords>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Key(&'static str),
    Pixels(u16),
    Bytes(usize),
    Colors([Rgb; 4]),
}

impl Mod {
    pub fn is_ready_made(&self) -> bool {
        self.ready.is_some()
    }

    pub fn ignores_css(&self) -> bool {
        !self.interface_css.is_empty()
    }

    pub fn title(&self) -> Words<'_> {
        match self.ready {
            Some(ready) => Words::Key(ready.name),
            None if self.about.name.is_empty() => Words::Key("Mod without a name"),
            None => Words::Own(&self.about.name),
        }
    }

    pub fn description(&self) -> Words<'_> {
        self.ready.map_or(Words::Own(&self.about.description), |ready| Words::Key(ready.description))
    }

    pub fn changes(&self, now: &LookSettings, sounds: SoundPack, system_dark: bool) -> Vec<(&'static str, Shown)> {
        let mut next = now.clone();
        self.look.apply(&mut next);
        let choice = |differs: bool, name: &'static str, label| differs.then_some((name, Shown::Key(label)));
        let switch = |old: bool, new: bool, name| choice(old != new, name, if new { "Shown" } else { "Hidden" });
        let pixels = |old: u16, new: u16, name: &'static str| (old != new).then_some((name, Shown::Pixels(new)));
        let picture = |size: usize, name: &'static str| (size > 0).then_some((name, Shown::Bytes(size)));
        let seeds = |look: &LookSettings| (look.theme, look.follow_system, look.custom_base, look.custom_accent, look.custom_ink, look.custom_deep);
        let colors = Colors::new(&next, system_dark, false);
        [
            (seeds(now) != seeds(&next)).then_some(("Colours", Shown::Colors([colors.base, colors.ink, colors.accent, colors.deep]))),
            choice(now.tab_layout != next.tab_layout, "Tabs", next.tab_layout.label()),
            choice(now.tab_style != next.tab_style, "Shape of tabs", next.tab_style.label()),
            pixels(now.tab_width, next.tab_width, "Width of a tab"),
            choice(now.toolbar_place != next.toolbar_place, "Toolbar", next.toolbar_place.label()),
            choice(now.marks_place != next.marks_place, "Place of the bookmarks bar", next.marks_place.label()),
            choice(now.sidebar_side != next.sidebar_side, "Side of the sidebar", next.sidebar_side.label()),
            switch(now.sidebar_visible, next.sidebar_visible, "Sidebar"),
            switch(now.bookmarks_bar, next.bookmarks_bar, "Bookmarks bar"),
            choice(now.density != next.density, "Density", next.density.label()),
            pixels(now.corners, next.corners, "Corner rounding"),
            pixels(now.gap, next.gap, "Space around the page"),
            choice(now.font != next.font, "Font", next.font.label()),
            pixels(now.font_size, next.font_size, "Size of text"),
            choice(now.backdrop != next.backdrop, "Behind the window", next.backdrop.label()),
            choice(now.wallpaper != next.wallpaper, "Start page background", next.wallpaper.label()),
            switch(now.show_clock, next.show_clock, "Clock"),
            switch(now.show_search, next.show_search, "Search field"),
            choice(now.dial_size != next.dial_size, "Site tiles", next.dial_size.label()),
            choice((now.toolbar, &now.toolbar_order) != (next.toolbar, &next.toolbar_order), "Pieces of the toolbar", "Another set or order"),
            choice((now.sidebar_items, &now.sidebar_order) != (next.sidebar_items, &next.sidebar_order), "Pieces of the sidebar", "Another set or order"),
            self.sounds.and_then(|pack| choice(pack != sounds, "Character of sounds", pack.label())),
            picture(self.backdrop_size, "Picture behind the window"),
            picture(self.wallpaper_size, "Picture of the start page"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub(crate) fn size_of(&self, place: Place) -> usize {
        match place {
            Place::Wallpaper => self.wallpaper_size,
            Place::Backdrop => self.backdrop_size,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub(crate) info: Mod,
    pub(crate) wallpaper: Option<Picture>,
    pub(crate) backdrop: Option<Picture>,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self, Trouble> {
        let file = File::open(path).map_err(|_| Trouble::Unreadable)?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| Trouble::Unreadable)?;
        Self::read(&bytes)
    }

    pub fn read(bytes: &[u8]) -> Result<Self, Trouble> {
        if bytes.len() as u64 > MAX_FILE {
            return Err(Trouble::TooLarge);
        }
        let raw: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).map_err(|_| Trouble::NotAMod)?;
        let Some(look) = raw.get("look").filter(|look| look.is_object()) else {
            return Err(Trouble::NotAMod);
        };
        if raw.get("format").and_then(Value::as_f64) != Some(FORMAT as f64) {
            return Err(Trouble::OtherVersion);
        }
        let text = |name: &str| raw.get(name).and_then(Value::as_str).unwrap_or_default();
        let picture = |name: &str| Picture::from_data_url(text(name));
        let version = one_line(text("version"), MAX_VERSION);
        let info = Mod {
            id: Some(text("id")).filter(|id| is_mod_id(id)).unwrap_or_default().to_owned(),
            about: About { name: text("name").into(), author: text("author").into(), description: text("description").into() }.cleaned(),
            version: if version.is_empty() { "1.0".into() } else { version },
            look: LookPatch::read(look),
            sounds: SoundPack::from_id(text("sounds")),
            interface_css: cut_css(text("css").trim()),
            wallpaper_size: 0,
            backdrop_size: 0,
            ready: None,
        };
        Ok(Self::with_pictures(info, || picture("wallpaper"), || picture("backdrop")))
    }

    pub fn from_look(about: &About, worn: &Worn, sounds: SoundPack, wallpaper: Option<Picture>, backdrop: Option<Picture>) -> Self {
        let info = Mod {
            id: String::new(),
            about: about.cleaned(),
            version: "1.0".into(),
            look: (&worn.look).into(),
            sounds: Some(worn.sounds.unwrap_or(sounds)),
            interface_css: String::new(),
            wallpaper_size: 0,
            backdrop_size: 0,
            ready: None,
        };
        Self::with_pictures(info, || wallpaper, || backdrop)
    }

    fn with_pictures(mut info: Mod, wallpaper: impl FnOnce() -> Option<Picture>, backdrop: impl FnOnce() -> Option<Picture>) -> Self {
        let wallpaper = if info.look.wallpaper == Some(Wallpaper::Image) { wallpaper() } else { None };
        let backdrop = if info.look.backdrop == Some(Backdrop::Image) { backdrop() } else { None };
        if wallpaper.is_none() {
            info.look.wallpaper = info.look.wallpaper.filter(|kind| *kind != Wallpaper::Image);
        }
        if backdrop.is_none() {
            info.look.backdrop = info.look.backdrop.filter(|kind| *kind != Backdrop::Image);
        }
        info.wallpaper_size = wallpaper.as_ref().map_or(0, |picture| picture.bytes().len());
        info.backdrop_size = backdrop.as_ref().map_or(0, |picture| picture.bytes().len());
        Self { info, wallpaper, backdrop }
    }

    pub fn info(&self) -> &Mod {
        &self.info
    }

    pub fn picture(&self, place: Place) -> Option<&Picture> {
        match place {
            Place::Wallpaper => self.wallpaper.as_ref(),
            Place::Backdrop => self.backdrop.as_ref(),
        }
    }

    pub(crate) fn describe(&mut self, about: &About) {
        let old = std::mem::replace(&mut self.info.about, about.cleaned());
        if self.info.about.name.is_empty() {
            self.info.about.name = old.name;
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), Trouble> {
        let text = serde_json::to_vec_pretty(&self.json()).map_err(|_| Trouble::Unwritable)?;
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{}.new", now_as_text()));
        let fresh = Path::new(&name);
        let mut file = File::create_new(fresh).map_err(|_| Trouble::Unwritable)?;
        let written = file.write_all(&text).and_then(|()| file.sync_all());
        drop(file);
        written.and_then(|()| std::fs::rename(fresh, path)).map_err(|_| {
            let _ = std::fs::remove_file(fresh);
            Trouble::Unwritable
        })
    }
}

pub(crate) fn now_as_text() -> String {
    let mut left = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let mut digits = Vec::new();
    while left > 0 || digits.is_empty() {
        digits.extend(char::from_digit((left % 36) as u32, 36));
        left /= 36;
    }
    digits.iter().rev().collect()
}

impl Json for Package {
    fn json(&self) -> Value {
        let Mod { id, about, version, look, sounds, interface_css, .. } = &self.info;
        let mut map = Map::new();
        let mut put = |name: &str, value: Value| map.insert(name.into(), value);
        put("format", FORMAT.into());
        put("id", id.json());
        put("name", about.name.json());
        put("author", about.author.json());
        put("description", about.description.json());
        put("version", version.json());
        put("look", camel_keys(look.json()));
        if !interface_css.is_empty() {
            put("css", interface_css.json());
        }
        if let Some(pack) = sounds {
            put("sounds", pack.json());
        }
        for (name, picture) in [("wallpaper", &self.wallpaper), ("backdrop", &self.backdrop)] {
            if let Some(picture) = picture {
                put(name, picture.data_url().into());
            }
        }
        map.into()
    }
}

pub fn file_name(title: &str) -> String {
    let name: String = one_line(title, MAX_NAME).chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c)).collect();
    let name = name.trim_end_matches(['.', ' ']);
    format!("{}.{EXTENSION}", if name.is_empty() { "mod" } else { name })
}

pub(crate) fn is_mod_id(id: &str) -> bool {
    id.len() <= MAX_ID && !id.starts_with('-') && !id.is_empty() && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

fn is_unseen(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e007f}')
}

fn one_line(text: &str, max: usize) -> String {
    let visible = text.split(|c: char| c.is_whitespace() || is_unseen(c)).filter(|word| !word.is_empty());
    let mut out = String::new();
    let mut length = 0;
    for word in visible {
        for c in (length > 0).then_some(' ').into_iter().chain(word.chars()) {
            if length == max {
                return out.trim_end().to_owned();
            }
            out.push(c);
            length += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::picture::tests::png;

    fn refused(text: &str) -> Trouble {
        Package::read(text.as_bytes()).unwrap_err()
    }

    #[test]
    fn a_hostile_file_is_reduced_to_what_a_mod_may_do() {
        let wallpaper = Picture::from_bytes(png(1, 1, 255)).unwrap();
        let evil = json!({
            "format": 1, "id": "../ragnarok", "name": "Free\u{202e}\u{0} gold  <img src=x onerror=alert(1)>", "author": 5, "version": "9".repeat(50),
            "look": {
                "corners": 900, "theme": "x", "tabLayout": "left", "customBase": "red", "customAccent": "#ABCDEF", "toolbar": { "back": 1, "reload": false, "evil": true },
                "toolbarOrder": ["menu", "evil", "menu"], "shield": false, "dns": "quad9", "mods": ["a"], "clock24h": false, "fontSize": null, "backdrop": "image", "wallpaper": "image",
            },
            "backdrop": "data:image/png;base64,PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+", "wallpaper": wallpaper.data_url(), "script": "alert(1)", "sounds": "loud",
            "css": " @import url(https://x.test); ",
        });
        let package = Package::read(evil.to_string().as_bytes()).unwrap();
        let info = package.info();
        let Value::Object(look) = info.look.json() else { panic!() };
        assert_eq!(look.keys().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>(), ["corners", "custom_accent", "toolbar", "toolbar_order", "wallpaper"]);
        assert_eq!((info.look.corners, info.sounds, info.id.as_str(), info.version.len()), (Some(18), None, "", 16));
        assert_eq!((info.about.name.as_str(), info.about.author.as_str()), ("Free gold <img src=x onerror=alert(1)>", ""));
        assert_eq!((package.picture(Place::Wallpaper), package.picture(Place::Backdrop)), (Some(&wallpaper), None));
        assert!(info.ignores_css());
        assert_eq!(Package::read(package.json().to_string().as_bytes()), Ok(package));
    }

    #[test]
    fn what_is_not_a_mod_is_refused() {
        for bad in ["", "[]", "5", "{}", r#"{"format":1}"#, r#"{"format":1,"look":[]}"#, r#"{"format":1,"look":{}"#, &"[".repeat(100_000)] {
            assert_eq!(refused(bad), Trouble::NotAMod);
        }
        for bad in [r#"{"look":{}}"#, r#"{"format":2,"look":{}}"#, r#"{"format":"1","look":{}}"#] {
            assert_eq!(refused(bad), Trouble::OtherVersion);
        }
        assert_eq!(refused(&" ".repeat(MAX_FILE as usize + 1)), Trouble::TooLarge);
        assert_eq!(Package::read(b"{\"format\":1,\"look\":{},\"name\":\"\xff\"}"), Err(Trouble::NotAMod));
        assert_eq!(Package::open(Path::new("no such file")), Err(Trouble::Unreadable));
    }

    #[test]
    fn a_mod_without_words_still_has_a_title() {
        let package = Package::read(b"\xef\xbb\xbf{\"format\":1,\"look\":{}}").unwrap();
        assert_eq!(package.info().title(), Words::Key("Mod without a name"));
        assert_eq!(package.info().version, "1.0");
        assert!(package.info().changes(&LookSettings::default(), SoundPack::Raven, true).is_empty());
    }

    #[test]
    fn names_become_one_safe_line() {
        assert_eq!(one_line(" a\n\tb \u{200b}\u{2066}c ", 40), "a b c");
        assert_eq!(one_line("\u{43c}\u{43e}\u{434} abc", 4), "\u{43c}\u{43e}\u{434}");
        assert_eq!(file_name("a/b: \"c\"?. ."), "ab c.odinmod");
        assert_eq!(file_name("..."), "mod.odinmod");
        assert!(is_mod_id("own-1") && !is_mod_id("-a") && !is_mod_id("") && !is_mod_id("A") && !is_mod_id(&"a".repeat(42)));
    }
}
