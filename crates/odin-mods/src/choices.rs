use serde_json::Value;

use crate::color::{Rgb, hex};
use crate::settings::Json;

macro_rules! choices {
    ($($name:ident { $($variant:ident $id:literal $(or $old:literal)? $label:literal,)+ })+) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant,)+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub fn id(self) -> &'static str {
                match self { $(Self::$variant => $id,)+ }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)+ }
            }

            pub fn from_id(id: &str) -> Option<Self> {
                match id {
                    $($id $(| $old)? => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub(crate) fn read(value: &Value) -> Option<Self> {
                value.as_str().and_then(Self::from_id)
            }
        }

        impl Json for $name {
            fn json(&self) -> Value {
                self.id().into()
            }
        }
    )+};
}

choices! {
    Theme {
        Raven "raven" "Raven",
        Runestone "runestone" "Runestone",
        Mead "mead" "Mead",
        Ember "ember" "Ember",
        Yggdrasil "yggdrasil" "Yggdrasil",
        Iron "iron" or "fjord" "Iron",
        Bone "bone" "Bone",
        Birch "birch" or "frost" "Birch",
        Custom "custom" "My colours",
    }
    Density {
        Compact "compact" "Compact",
        Normal "normal" "Normal",
        Roomy "roomy" "Roomy",
    }
    Font {
        System "system" "System",
        Serif "serif" "Serif",
        Mono "mono" "Mono",
        Round "round" "Technical",
    }
    TabStyle {
        Soft "soft" "Soft",
        Line "line" "Line",
        Pill "pill" "Pill",
        Block "block" "Box",
    }
    Backdrop {
        None "none" "None",
        Glow "glow" "Glow",
        Gradient "gradient" "Gradient",
        Image "image" "Picture",
    }
    TabLayout {
        Top "top" "On top",
        Left "side" "Left",
        Right "right" "Right",
        Bottom "bottom" "Bottom",
    }
    Edge {
        Top "top" "On top",
        Bottom "bottom" "Bottom",
    }
    Side {
        Left "left" "Left",
        Right "right" "Right",
    }
    Wallpaper {
        Eye "eye" "Eye",
        Ridges "ridges" "Ridges",
        Plain "plain" "Plain",
        Image "image" "Picture",
    }
    DialSize {
        Small "small" "Small",
        Medium "medium" "Medium",
        Large "large" "Large",
    }
    Tool {
        Back "back" "Back",
        Forward "forward" "Forward",
        Reload "reload" "Reload",
        Home "home" "Start page",
        Workspace "workspace" "Workspace name",
        Address "address" "Address bar",
        Player "player" "Player",
        Extensions "extensions" "Extensions",
        Downloads "downloads" "Downloads",
        Cleaner "cleaner" "Clear history",
        Menu "menu" "Menu",
    }
    SideItem {
        Workspaces "workspaces" "Workspaces",
        Panels "panels" "Sites",
        Space "space" "Empty space",
        Player "player" "Player",
        Bookmarks "bookmarks" "Bookmarks",
        History "history" "History",
        Downloads "downloads" "Downloads",
        Control "control" "Control",
        Cleaner "cleaner" "Cleaner",
        Settings "settings" "Settings",
    }
    SoundPack {
        Raven "raven" "Raven",
        Forge "forge" "Forge",
        Keys "keys" "Keys",
        Quiet "quiet" "Quiet",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seeds {
    pub base: Rgb,
    pub accent: Rgb,
    pub ink: Option<Rgb>,
    pub deep: Option<Rgb>,
}

const fn seeds(base: u32, accent: u32, ink: u32, deep: u32) -> Seeds {
    Seeds { base: hex(base), accent: hex(accent), ink: Some(hex(ink)), deep: Some(hex(deep)) }
}

pub(crate) const RAVEN: Seeds = seeds(0x0d0c0b, 0xe8a95c, 0xf0e9dd, 0xb0501a);
pub(crate) const BONE: Seeds = seeds(0xe4dfd4, 0x94520f, 0x1d1812, 0xc98a3c);
pub(crate) const PRIVATE: Seeds = seeds(0x101113, 0xbcc3cc, 0xe8eaed, 0x5d646e);

impl Theme {
    pub fn seeds(self) -> Option<Seeds> {
        Some(match self {
            Self::Raven => RAVEN,
            Self::Runestone => seeds(0x151615, 0xd5d1c6, 0xecebe6, 0x6f6d66),
            Self::Mead => seeds(0x1f1710, 0xdfa43f, 0xf3e8d6, 0x8f5a17),
            Self::Ember => seeds(0x1a0f0e, 0xea7350, 0xf4e6df, 0x8f2a1c),
            Self::Yggdrasil => seeds(0x0f1713, 0x9dbf86, 0xe8ede2, 0x47683f),
            Self::Iron => seeds(0x262727, 0xcfcfcc, 0xeeeeec, 0x76756f),
            Self::Bone => BONE,
            Self::Birch => seeds(0xf0e9dc, 0x8a3a1c, 0x211912, 0xc07a4a),
            Self::Custom => return None,
        })
    }
}

impl Font {
    pub fn families(self) -> &'static [&'static str] {
        match self {
            Self::System => &["Segoe UI Variable Text", "Segoe UI"],
            Self::Serif => &["Sitka Text", "Cambria", "Georgia"],
            Self::Mono => &["Cascadia Mono", "Consolas"],
            Self::Round => &["Bahnschrift", "Segoe UI Variable Text", "Segoe UI"],
        }
    }
}

impl Density {
    pub fn factor(self) -> f32 {
        match self {
            Self::Compact => 0.86,
            Self::Normal => 1.0,
            Self::Roomy => 1.14,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_old_browser_still_work() {
        assert_eq!(Theme::from_id("fjord"), Some(Theme::Iron));
        assert_eq!(Theme::from_id("frost"), Some(Theme::Birch));
        assert_eq!(TabLayout::from_id("side"), Some(TabLayout::Left));
        assert_eq!(TabLayout::from_id("left"), None);
        assert!(Theme::ALL.iter().all(|theme| Theme::from_id(theme.id()) == Some(*theme)));
    }

    #[test]
    fn no_ready_theme_is_blue_or_pink() {
        for theme in Theme::ALL {
            let Some(seeds) = theme.seeds() else { continue };
            for [r, g, b] in [Some(seeds.base), Some(seeds.accent), seeds.ink, seeds.deep].into_iter().flatten() {
                let (r, g, b) = (f64::from(r), f64::from(g), f64::from(b));
                let (max, min) = (r.max(g).max(b), r.min(g).min(b));
                if max - min < 14.0 {
                    continue;
                }
                let hue = 60.0
                    * if max == r {
                        ((g - b) / (max - min)).rem_euclid(6.0)
                    } else if max == g {
                        (b - r) / (max - min) + 2.0
                    } else {
                        (r - g) / (max - min) + 4.0
                    };
                assert!(!(170.0..=345.0).contains(&hue), "{theme:?}: {hue}");
            }
        }
    }
}
