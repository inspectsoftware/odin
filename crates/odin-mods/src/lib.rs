mod choices;
mod color;
mod history;
mod look;
mod outfit;
mod package;
mod picture;
mod ready;
mod settings;
mod shelf;

pub use choices::{Backdrop, Density, DialSize, Edge, Font, Seeds, Side, SideItem, SoundPack, TabLayout, TabStyle, Theme, Tool, Wallpaper};
pub use color::{Rgb, color_text, contrast, mix, mix_oklab, parse_color, readable};
pub use history::History;
pub use look::{Colors, Fill, Look, Readability, Shape, TabMark, TabPaint, TabState};
pub use outfit::{Appearance, Outfit, Worn};
pub use package::{About, EXTENSION, Mod, Package, Place, Shown, Trouble, Words, file_name};
pub use picture::Picture;
pub use settings::{ColorPart, LookPatch, LookSettings, SidebarItems, Toolbar};
pub use shelf::Shelf;

pub const TEXTS: &[&str] = &[
    "A clear morning over the fields. Light green-grey, narrow tabs on the left, no sidebar.",
    "A hall of bone and gold in daylight. Light, soft and golden, with bookmarks at hand.",
    "A leather binding by the hearth. Serif letters, the address first, tabs under the page.",
    "A ready-made mod cannot be changed.",
    "Accent",
    "Address bar",
    "Another set or order",
    "Ash and silence. No sidebar, no colour, no more buttons than needed.",
    "Back",
    "Background",
    "Behind the window",
    "Berserk",
    "Birch",
    "Bone",
    "Bookmarks",
    "Bookmarks bar",
    "Bottom",
    "Box",
    "Character of sounds",
    "Cleaner",
    "Clear history",
    "Clock",
    "Cold grey mist. Round shapes, a lot of air, the toolbar below and the sidebar on the right.",
    "Colours",
    "Compact",
    "Control",
    "Corner rounding",
    "Deep shade",
    "Dense and fast. Blood red on soot, all bars at the bottom, every button on deck.",
    "Density",
    "Downloads",
    "Ember",
    "Empty space",
    "Extensions",
    "Eye",
    "Font",
    "For reading. Old paper, a serif face and larger letters, nothing beside the page.",
    "Forge",
    "Forged iron with brass fittings. Tabs and sidebar on the right, everything else stays clear.",
    "Forward",
    "Glow",
    "Gradient",
    "Hard to read.",
    "Helheim",
    "Hidden",
    "History",
    "Iron",
    "Keys",
    "Large",
    "Left",
    "Line",
    "Mead",
    "Medium",
    "Menu",
    "Midgard",
    "Mimir",
    "Mjolnir",
    "Mod without a name",
    "Mono",
    "Moss on old wood. The tabs grow down the left side.",
    "My colours",
    "Niflheim",
    "None",
    "Normal",
    "On top",
    "Picture",
    "Picture behind the window",
    "Picture of the start page",
    "Pieces of the sidebar",
    "Pieces of the toolbar",
    "Pill",
    "Place of the bookmarks bar",
    "Plain",
    "Player",
    "Quiet",
    "Ragnarok",
    "Raven",
    "Readable.",
    "Reload",
    "Ridges",
    "Right",
    "Roomy",
    "Runestone",
    "Search field",
    "Serif",
    "Settings",
    "Shape of tabs",
    "Shown",
    "Side of the sidebar",
    "Sidebar",
    "Site tiles",
    "Sites",
    "Size of text",
    "Skald",
    "Small",
    "Soft",
    "Space around the page",
    "Start page",
    "Start page background",
    "System",
    "Tabs",
    "Technical",
    "Text",
    "The file could not be written.",
    "The last evening. Hard corners, glowing coal, mountains on fire.",
    "There are too many mods. Delete some first.",
    "This file could not be read.",
    "This file is not a mod of Odin.",
    "This file is too large for a mod.",
    "This mod is not here any more.",
    "This mod was made for another version of Odin.",
    "Toolbar",
    "Valhalla",
    "Very easy to read.",
    "Width of a tab",
    "Workspace name",
    "Workspaces",
    "Yggdrasil",
    "Your accent is too close to the background, so Odin moves it to a shade that can be read.",
    "Your text colour is too faint on this background, so Odin uses its own.",
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn labels() -> Vec<&'static str> {
        macro_rules! all {
            ($($name:ident)+) => {
                [$($name::ALL.iter().map(|choice| choice.label()).collect::<Vec<_>>(),)+].concat()
            };
        }
        all! { Backdrop ColorPart Density DialSize Edge Font Side SideItem SoundPack TabLayout TabStyle Theme Tool Wallpaper }
    }

    fn key(words: Words<'_>) -> &'static str {
        match words {
            Words::Key(key) => key,
            Words::Own(text) => panic!("{text} is not a key"),
        }
    }

    #[test]
    fn every_text_is_announced_once() {
        let known: HashSet<&str> = TEXTS.iter().copied().collect();
        assert_eq!(known.len(), TEXTS.len());
        let shelf = Shelf::open("");
        let mut used = labels();
        for one in shelf.ready_made() {
            used.extend([key(one.title()), key(one.description())]);
            for (name, shown) in one.changes(&LookSettings::default(), SoundPack::Raven, true) {
                used.push(name);
                if let Shown::Key(text) = shown {
                    used.push(text);
                }
            }
        }
        use Trouble::*;
        used.extend([TooLarge, NotAMod, OtherVersion, Gone, ReadyMade, TooMany, Unreadable, Unwritable].map(Trouble::text));
        for text in used {
            assert!(known.contains(text), "{text}");
        }
    }

    #[test]
    fn everything_can_go_to_another_thread() {
        fn sent<T: Send + 'static>() {}
        sent::<(Shelf, Package, Picture, Appearance, Worn, Look, History<Appearance>)>();
    }
}
