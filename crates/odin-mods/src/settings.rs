use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::choices::{Backdrop, Density, DialSize, Edge, Font, Side, SideItem, TabLayout, TabStyle, Theme, Tool, Wallpaper};
use crate::color::{Rgb, color_text, parse_color};
use crate::look::Colors;
use crate::package::is_mod_id;

const MAX_CSS: usize = 50_000;
pub(crate) const MAX_MODS: usize = 200;

pub(crate) trait Json {
    fn json(&self) -> Value;
}

impl Json for bool {
    fn json(&self) -> Value {
        (*self).into()
    }
}

impl Json for u16 {
    fn json(&self) -> Value {
        (*self).into()
    }
}

impl Json for String {
    fn json(&self) -> Value {
        self.as_str().into()
    }
}

impl Json for Rgb {
    fn json(&self) -> Value {
        color_text(*self).into()
    }
}

impl Json for Option<Rgb> {
    fn json(&self) -> Value {
        self.map(color_text).unwrap_or_default().into()
    }
}

impl Json for Option<u16> {
    fn json(&self) -> Value {
        (*self).into()
    }
}

impl<T: Json> Json for Vec<T> {
    fn json(&self) -> Value {
        self.iter().map(T::json).collect()
    }
}

fn camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut raise = false;
    for c in name.chars() {
        if c == '_' {
            raise = true;
        } else {
            out.push(if raise { c.to_ascii_uppercase() } else { c });
            raise = false;
        }
    }
    out
}

pub(crate) fn camel_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => map.into_iter().map(|(key, value)| (camel(&key), camel_keys(value))).collect(),
        other => other,
    }
}

pub(crate) fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).or_else(|| value.get(camel(name)))
}

pub(crate) fn cut_css(text: &str) -> String {
    text.chars().take(MAX_CSS).collect()
}

fn within(value: &Value, min: u16, max: u16) -> Option<u16> {
    let number = value.as_f64()?;
    Some(number.clamp(min.into(), max.into()).round() as u16)
}

fn color(value: &Value) -> Option<Rgb> {
    value.as_str().and_then(parse_color)
}

fn color_or_none(value: &Value) -> Option<Option<Rgb>> {
    match value {
        Value::Null => Some(None),
        Value::String(text) if text.is_empty() => Some(None),
        other => color(other).map(Some),
    }
}

fn corners_or_none(value: &Value) -> Option<Option<u16>> {
    if value.is_null() { Some(None) } else { within(value, 0, 18).map(Some) }
}

fn unique<T: PartialEq>(values: impl IntoIterator<Item = T>) -> Vec<T> {
    values.into_iter().fold(Vec::new(), |mut all, value| {
        if !all.contains(&value) {
            all.push(value);
        }
        all
    })
}

fn order<T: Copy + PartialEq>(value: &Value, known: &[T], read: fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    Some(unique(value.as_array()?.iter().filter_map(read).chain(known.iter().copied())))
}

fn mod_ids(value: &Value) -> Option<Vec<String>> {
    let ids = value.as_array()?.iter().filter_map(Value::as_str).filter(|id| is_mod_id(id));
    Some(unique(ids.take(MAX_MODS).map(str::to_owned)))
}

macro_rules! switches {
    ($name:ident { $($switch:ident: $default:literal,)+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name { $(pub $switch: bool,)+ }

        impl Default for $name {
            fn default() -> Self {
                Self { $($switch: $default,)+ }
            }
        }

        impl $name {
            fn read(value: &Value) -> Option<Self> {
                value.is_object().then(|| Self {
                    $($switch: field(value, stringify!($switch)).and_then(Value::as_bool).unwrap_or($default),)+
                })
            }
        }

        impl Json for $name {
            fn json(&self) -> Value {
                let mut map = Map::new();
                $(map.insert(stringify!($switch).into(), self.$switch.into());)+
                map.into()
            }
        }
    };
}

switches! {
    Toolbar {
        home: false,
        reload: true,
        shield: true,
        bookmark: true,
        downloads: true,
        workspace_name: false,
        player: true,
        extensions: true,
        cleaner: false,
        menu: false,
    }
}

switches! {
    SidebarItems {
        workspaces: true,
        panels: true,
        player: true,
        bookmarks: true,
        history: true,
        downloads: true,
        control: true,
        cleaner: true,
        settings: true,
    }
}

macro_rules! tolerant {
    ($($name:ident)+) => {$(
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                self.json().serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Value::deserialize(deserializer).map(|value| Self::read(&value))
            }
        }
    )+};
}
pub(crate) use tolerant;

macro_rules! settings {
    (
        shared { $($field:ident: $kind:ty = $default:expr, $read:expr;)+ }
        own { $($own:ident: $own_kind:ty = $own_default:expr, $own_read:expr;)+ }
    ) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct LookSettings {
            $(pub $field: $kind,)+
            $(pub $own: $own_kind,)+
        }

        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct LookPatch {
            $(pub $field: Option<$kind>,)+
        }

        impl Default for LookSettings {
            fn default() -> Self {
                Self { $($field: $default,)+ $($own: $own_default,)+ }
            }
        }

        impl LookSettings {
            pub(crate) fn read(value: &Value) -> Self {
                let mut settings = Self::default();
                LookPatch::read(value).apply(&mut settings);
                $(if let Some(read) = field(value, stringify!($own)).and_then($own_read) {
                    settings.$own = read;
                })+
                settings
            }

            pub fn changed(&self, other: &Self) -> Vec<&'static str> {
                let mut names = Vec::new();
                $(if self.$field != other.$field {
                    names.push(stringify!($field));
                })+
                $(if self.$own != other.$own {
                    names.push(stringify!($own));
                })+
                names
            }
        }

        impl Json for LookSettings {
            fn json(&self) -> Value {
                let mut map = Map::new();
                $(map.insert(stringify!($field).into(), self.$field.json());)+
                $(map.insert(stringify!($own).into(), self.$own.json());)+
                map.into()
            }
        }

        impl LookPatch {
            pub(crate) fn read(value: &Value) -> Self {
                Self { $($field: field(value, stringify!($field)).and_then($read),)+ }
            }

            pub fn apply(&self, settings: &mut LookSettings) {
                $(if let Some(value) = &self.$field {
                    settings.$field = value.clone();
                })+
            }

            pub fn cover(&mut self, later: &Self) {
                $(if later.$field.is_some() {
                    self.$field = later.$field.clone();
                })+
            }

            pub(crate) fn take_change(&mut self, mods: &Self, own: &mut LookSettings, now: &LookSettings, next: LookSettings) {
                $(if now.$field != next.$field {
                    match &mods.$field {
                        Some(value) => self.$field = (*value != next.$field).then_some(next.$field),
                        None => own.$field = next.$field,
                    }
                })+
                $(own.$own = next.$own;)+
            }
        }

        impl From<&LookSettings> for LookPatch {
            fn from(settings: &LookSettings) -> Self {
                Self { $($field: Some(settings.$field.clone()),)+ }
            }
        }

        impl Json for LookPatch {
            fn json(&self) -> Value {
                let mut map = Map::new();
                $(if let Some(value) = &self.$field {
                    map.insert(stringify!($field).into(), value.json());
                })+
                map.into()
            }
        }
    };
}

settings! {
    shared {
        theme: Theme = Theme::Raven, Theme::read;
        follow_system: bool = false, Value::as_bool;
        custom_base: Rgb = [0x14, 0x10, 0x13], color;
        custom_accent: Rgb = [0xc9, 0xa2, 0x7a], color;
        custom_ink: Option<Rgb> = None, color_or_none;
        custom_deep: Option<Rgb> = None, color_or_none;
        corners: u16 = 10, |v| within(v, 0, 18);
        gap: u16 = 6, |v| within(v, 0, 20);
        density: Density = Density::Normal, Density::read;
        font: Font = Font::System, Font::read;
        font_size: u16 = 13, |v| within(v, 11, 17);
        tab_style: TabStyle = TabStyle::Soft, TabStyle::read;
        tab_width: u16 = 210, |v| within(v, 90, 320);
        tab_gap: u16 = 3, |v| within(v, 0, 12);
        tab_corners: Option<u16> = None, corners_or_none;
        tab_spacing: u16 = 0, |v| within(v, 0, 10);
        tab_opacity: u16 = 100, |v| within(v, 50, 100);
        bold_tab: bool = false, Value::as_bool;
        address_line: u16 = 0, |v| within(v, 0, 3);
        backdrop: Backdrop = Backdrop::None, Backdrop::read;
        backdrop_dim: u16 = 40, |v| within(v, 0, 90);
        tab_layout: TabLayout = TabLayout::Top, TabLayout::read;
        toolbar_place: Edge = Edge::Top, Edge::read;
        marks_place: Edge = Edge::Top, Edge::read;
        sidebar_side: Side = Side::Left, Side::read;
        sidebar_visible: bool = true, Value::as_bool;
        bookmarks_bar: bool = false, Value::as_bool;
        toolbar: Toolbar = Toolbar::default(), Toolbar::read;
        toolbar_order: Vec<Tool> = Tool::ALL.to_vec(), |v| order(v, Tool::ALL, Tool::read);
        sidebar_items: SidebarItems = SidebarItems::default(), SidebarItems::read;
        sidebar_order: Vec<SideItem> = SideItem::ALL.to_vec(), |v| order(v, SideItem::ALL, SideItem::read);
        wallpaper: Wallpaper = Wallpaper::Eye, Wallpaper::read;
        wallpaper_dim: u16 = 25, |v| within(v, 0, 90);
        wallpaper_motion: bool = true, Value::as_bool;
        show_clock: bool = true, Value::as_bool;
        show_search: bool = true, Value::as_bool;
        dial_size: DialSize = DialSize::Medium, DialSize::read;
    }
    own {
        clock_24h: bool = true, Value::as_bool;
        custom_css: String = String::new(), |v| v.as_str().map(cut_css);
        mods: Vec<String> = Vec::new(), mod_ids;
    }
}

tolerant! { LookSettings LookPatch }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPart {
    Background,
    Text,
    Accent,
    Deep,
}

impl ColorPart {
    pub const ALL: [Self; 4] = [Self::Background, Self::Text, Self::Accent, Self::Deep];

    pub fn label(self) -> &'static str {
        match self {
            Self::Background => "Background",
            Self::Text => "Text",
            Self::Accent => "Accent",
            Self::Deep => "Deep shade",
        }
    }
}

impl LookSettings {
    fn has_own_colors(&self) -> bool {
        self.theme == Theme::Custom && !self.follow_system
    }

    pub fn picked_color(&self, part: ColorPart, system_dark: bool) -> Rgb {
        let shown = Colors::new(self, system_dark, false);
        let own = self.has_own_colors();
        match part {
            ColorPart::Background if own => self.custom_base,
            ColorPart::Background => shown.base,
            ColorPart::Accent if own => self.custom_accent,
            ColorPart::Accent if self.follow_system => shown.accent,
            ColorPart::Accent => self.theme.seeds().map_or(shown.accent, |seeds| seeds.accent),
            ColorPart::Text => self.custom_ink.filter(|_| own).unwrap_or(shown.ink),
            ColorPart::Deep => self.custom_deep.filter(|_| own).unwrap_or(shown.deep),
        }
    }

    pub fn pick_color(&mut self, part: ColorPart, color: Rgb, system_dark: bool) {
        if !self.has_own_colors() {
            self.custom_base = self.picked_color(ColorPart::Background, system_dark);
            self.custom_accent = self.picked_color(ColorPart::Accent, system_dark);
            self.custom_ink = None;
            self.custom_deep = None;
            self.theme = Theme::Custom;
            self.follow_system = false;
        }
        match part {
            ColorPart::Background => self.custom_base = color,
            ColorPart::Accent => self.custom_accent = color,
            ColorPart::Text => self.custom_ink = Some(color),
            ColorPart::Deep => self.custom_deep = Some(color),
        }
    }

    pub fn shows_tool(&self, tool: Tool) -> bool {
        let on = &self.toolbar;
        match tool {
            Tool::Back | Tool::Forward | Tool::Address => true,
            Tool::Reload => on.reload,
            Tool::Home => on.home,
            Tool::Workspace => on.workspace_name,
            Tool::Player => on.player,
            Tool::Extensions => on.extensions,
            Tool::Downloads => on.downloads,
            Tool::Cleaner => on.cleaner,
            Tool::Menu => on.menu || !self.sidebar_visible,
        }
    }

    pub fn shows_side_item(&self, item: SideItem) -> bool {
        let on = &self.sidebar_items;
        match item {
            SideItem::Space => true,
            SideItem::Workspaces => on.workspaces,
            SideItem::Panels => on.panels,
            SideItem::Player => on.player,
            SideItem::Bookmarks => on.bookmarks,
            SideItem::History => on.history,
            SideItem::Downloads => on.downloads,
            SideItem::Control => on.control,
            SideItem::Cleaner => on.cleaner,
            SideItem::Settings => on.settings,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(value: Value) -> LookSettings {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn wrong_values_fall_back_one_by_one() {
        let settings = read(json!({
            "theme": 5, "corners": "9", "gap": 900, "font_size": -3, "tab_width": 150.4, "density": "compact", "custom_base": "red", "custom_ink": "#zz0000",
            "toolbar": { "home": true, "reload": "no", "evil": true }, "sidebar_items": [], "mods": ["mimir", 5, "../evil", "mimir", "CON", "own-1"], "junk": { "a": 1 },
        }));
        let expected = LookSettings {
            gap: 20,
            font_size: 11,
            tab_width: 150,
            density: Density::Compact,
            toolbar: Toolbar { home: true, ..Toolbar::default() },
            mods: vec!["mimir".into(), "own-1".into()],
            ..LookSettings::default()
        };
        assert_eq!(settings, expected);
        for odd in [json!(null), json!([1]), json!("x"), json!({})] {
            assert_eq!(read(odd), LookSettings::default());
        }
    }

    #[test]
    fn orders_are_completed() {
        let settings = read(json!({ "toolbar_order": ["menu", "evil", "menu", 7, "back"], "sidebar_order": "x" }));
        assert_eq!(settings.toolbar_order[..3], [Tool::Menu, Tool::Back, Tool::Forward]);
        assert_eq!(settings.toolbar_order.len(), Tool::ALL.len());
        assert_eq!(settings.sidebar_order, SideItem::ALL);
    }

    #[test]
    fn settings_survive_saving_and_old_names_are_read() {
        let settings = read(json!({
            "theme": "fjord", "clock24h": false, "customInk": "#010203", "customDeep": "", "tabLayout": "side", "toolbar": { "workspaceName": true }, "tabCorners": 4,
        }));
        assert_eq!((settings.theme, settings.clock_24h, settings.custom_ink), (Theme::Iron, false, Some([1, 2, 3])));
        assert!(settings.toolbar.workspace_name);
        let text = serde_json::to_string(&settings).unwrap();
        assert!(text.contains("\"clock_24h\":false") && text.contains("\"workspace_name\":true"), "{text}");
        assert_eq!(serde_json::from_str::<LookSettings>(&text).unwrap(), settings);
    }

    #[test]
    fn the_first_own_color_keeps_the_theme_it_was_picked_on() {
        let mut settings = LookSettings { theme: Theme::Bone, custom_ink: Some([1; 3]), ..LookSettings::default() };
        settings.pick_color(ColorPart::Accent, [0x55, 0x6b, 0x2f], true);
        assert_eq!((settings.theme, settings.custom_base, settings.custom_ink), (Theme::Custom, [0xe4, 0xdf, 0xd4], None));
        settings.pick_color(ColorPart::Text, [9; 3], true);
        assert_eq!((settings.custom_accent, settings.custom_ink), ([0x55, 0x6b, 0x2f], Some([9; 3])));
        assert_eq!(settings.picked_color(ColorPart::Text, true), [9; 3]);
    }

    #[test]
    fn without_a_sidebar_the_menu_button_stays() {
        let mut settings = LookSettings::default();
        assert!(!settings.shows_tool(Tool::Menu));
        settings.sidebar_visible = false;
        assert!(settings.shows_tool(Tool::Menu));
        assert!(!settings.shows_tool(Tool::Home));
        assert!(settings.shows_side_item(SideItem::Space));
    }
}
