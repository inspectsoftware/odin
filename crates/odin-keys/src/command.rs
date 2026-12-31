use std::sync::LazyLock;

use crate::combo::{CLOSES_WINDOW, Combo, EDITING, NEEDS_MODIFIER, TAB_NUMBER, WORKSPACE_NUMBER};
use crate::keys::{ALREADY_HERE, WINDOWS_KEY};

const CHOOSE_TAB: &str = "Choose a tab, 9 is the last one";
const CHOOSE_WORKSPACE: &str = "Choose a workspace";
const CLOSE_MENU: &str = "Close a menu or the search in the page";
const CLOSE_WINDOW: &str = "Close the window";

pub const FIXED_KEYS: [(&str, &str); 4] =
    [(CHOOSE_TAB, "Ctrl+1 … Ctrl+9"), (CHOOSE_WORKSPACE, "Alt+1 … Alt+9"), (CLOSE_MENU, "Esc"), (CLOSE_WINDOW, "Alt+F4")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Tabs,
    Page,
    Browser,
    Look,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Tabs, Self::Page, Self::Browser, Self::Look];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Tabs => "Tabs",
            Self::Page => "Page",
            Self::Browser => "Browser",
            Self::Look => "Look",
        }
    }
}

struct Details {
    id: &'static str,
    name: &'static str,
    group: Group,
    keys: &'static [&'static str],
}

macro_rules! commands {
    ($($command:ident $id:literal $name:literal $group:ident [$($key:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Command {
            $($command),*
        }

        impl Command {
            pub const ALL: &'static [Self] = &[$(Self::$command),*];

            const fn details(self) -> Details {
                match self {
                    $(Self::$command => Details { id: $id, name: $name, group: Group::$group, keys: &[$($key),*] }),*
                }
            }
        }

        pub const TEXTS: &[&str] = &[
            $($name,)*
            Group::Tabs.name(),
            Group::Page.name(),
            Group::Browser.name(),
            Group::Look.name(),
            CHOOSE_TAB,
            CHOOSE_WORKSPACE,
            CLOSE_MENU,
            CLOSE_WINDOW,
            TAB_NUMBER,
            WORKSPACE_NUMBER,
            EDITING,
            CLOSES_WINDOW,
            NEEDS_MODIFIER,
            ALREADY_HERE,
            WINDOWS_KEY,
        ];
    };
}

commands! {
    NewTab "newTab" "New tab" Tabs ["Ctrl+T"];
    CloseTab "closeTab" "Close tab" Tabs ["Ctrl+W", "Ctrl+F4"];
    ReopenTab "reopenTab" "Reopen closed tab" Tabs ["Ctrl+Shift+T"];
    NextTab "nextTab" "Next tab" Tabs ["Ctrl+Tab", "Ctrl+PageDown"];
    PreviousTab "previousTab" "Previous tab" Tabs ["Ctrl+Shift+Tab", "Ctrl+PageUp"];
    DuplicateTab "duplicateTab" "Duplicate tab" Tabs ["Ctrl+Shift+K"];
    PinTab "pinTab" "Pin or unpin tab" Tabs ["Alt+P"];
    MuteTab "muteTab" "Mute or unmute tab" Tabs ["Ctrl+M"];
    MuteOthers "muteOthers" "Mute all other tabs" Tabs ["Ctrl+Shift+M"];
    CloseOthers "closeOthers" "Close other tabs" Tabs [];
    ReloadAll "reloadAll" "Reload all tabs" Tabs ["Ctrl+Shift+F5"];
    SleepOthers "sleepOthers" "Put other tabs to sleep" Tabs [];
    CloseDuplicates "closeDuplicates" "Close duplicate tabs" Tabs [];
    SortTabs "sortTabs" "Sort tabs by site" Tabs [];
    NextWorkspace "nextWorkspace" "Next workspace" Tabs ["Ctrl+Alt+ArrowRight"];
    PreviousWorkspace "previousWorkspace" "Previous workspace" Tabs ["Ctrl+Alt+ArrowLeft"];
    SaveTabs "saveTabs" "Save these tabs" Tabs [];
    SavedTabs "savedTabs" "Saved tabs" Tabs [];

    Address "address" "Address bar" Page ["Ctrl+L", "Alt+D", "F6"];
    Back "back" "Back" Page ["Alt+ArrowLeft"];
    Forward "forward" "Forward" Page ["Alt+ArrowRight"];
    Reload "reload" "Reload" Page ["Ctrl+R", "F5"];
    HardReload "hardReload" "Reload without cache" Page ["Ctrl+Shift+R", "Ctrl+F5"];
    Home "home" "Start page" Page ["Alt+Home"];
    Bookmark "bookmark" "Bookmark page" Page ["Ctrl+D"];
    Find "find" "Find in page" Page ["Ctrl+F"];
    ZoomIn "zoomIn" "Zoom in" Page ["Ctrl+Equal", "Ctrl+Shift+Equal", "Ctrl+Add"];
    ZoomOut "zoomOut" "Zoom out" Page ["Ctrl+Minus", "Ctrl+Subtract"];
    ZoomReset "zoomReset" "Reset zoom" Page ["Ctrl+0"];
    Print "print" "Print" Page ["Ctrl+P"];
    Source "source" "View page source" Page ["Ctrl+U"];
    Devtools "devtools" "Developer tools" Page ["F12", "Ctrl+Shift+I"];
    PopVideo "popVideo" "Pop out the video" Page ["Alt+V"];
    PopPiece "popPiece" "Pop out a piece of the page" Page [];
    PopTab "popTab" "Pop out the tab" Page [];
    BringBack "bringBack" "Bring the small window back" Page [];

    Commands "commands" "Quick commands" Browser ["Ctrl+Shift+P", "Ctrl+K"];
    NewWindow "newWindow" "New window" Browser ["Ctrl+N"];
    PrivateWindow "privateWindow" "New private window" Browser ["Ctrl+Shift+N"];
    History "history" "History" Browser ["Ctrl+H"];
    Downloads "downloads" "Downloads" Browser ["Ctrl+J"];
    Bookmarks "bookmarks" "Bookmarks" Browser ["Ctrl+Shift+O"];
    Settings "settings" "Settings" Browser ["Ctrl+Comma"];
    Quit "quit" "Quit Odin" Browser ["Ctrl+Shift+Q"];
    CleanNow "cleanNow" "Clear history" Browser ["Ctrl+Shift+Delete"];
    Cleaner "cleaner" "Cleaner" Browser [];
    Crashes "crashes" "Crash reports" Browser [];
    Control "control" "Control" Browser [];
    Player "player" "Player" Browser [];
    PlayPause "playPause" "Play or pause" Browser [];
    NextTrack "nextTrack" "Next track" Browser [];
    PreviousTrack "previousTrack" "Previous track" Browser [];
    Extensions "extensions" "Extensions" Browser [];

    Fullscreen "fullscreen" "Full screen" Look ["F11"];
    Sidebar "sidebar" "Show or hide the sidebar" Look ["Ctrl+B"];
    BookmarksBar "bookmarksBar" "Show or hide the bookmarks bar" Look ["Ctrl+Shift+B"];
    Studio "studio" "Builder and mods" Look [];
    ModOff "modOff" "Turn off the mod" Look ["Ctrl+Shift+F12"];
}

static DEFAULTS: LazyLock<Vec<Vec<Combo>>> = LazyLock::new(|| {
    let parsed = |command: &Command| command.details().keys.iter().filter_map(|key| key.parse().ok()).collect();
    Command::ALL.iter().map(parsed).collect()
});

impl Command {
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|command| command.id() == id)
    }

    pub const fn id(self) -> &'static str {
        self.details().id
    }

    pub const fn name(self) -> &'static str {
        self.details().name
    }

    pub const fn group(self) -> Group {
        self.details().group
    }

    pub const fn repeats(self) -> bool {
        matches!(self, Self::NextTab | Self::PreviousTab | Self::ZoomIn | Self::ZoomOut)
    }

    pub fn default_keys(self) -> &'static [Combo] {
        &DEFAULTS[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_default_key_is_valid_and_belongs_to_one_command() {
        let mut taken = HashSet::new();
        for command in Command::ALL {
            let written: Vec<_> = command.details().keys.iter().map(|key| key.to_string()).collect();
            let read: Vec<_> = command.default_keys().iter().map(|combo| combo.to_string()).collect();
            assert_eq!(read, written);
            for combo in command.default_keys() {
                assert!(combo.is_allowed(), "{combo}");
                assert!(taken.insert(*combo), "{combo}");
            }
        }
    }

    #[test]
    fn ids_and_texts_are_unique() {
        assert_eq!(Command::ALL.len(), 58);
        for command in Command::ALL {
            assert_eq!(Command::from_id(command.id()), Some(*command));
        }
        assert_eq!(Command::from_id("nothing"), None);
        assert_eq!(TEXTS.iter().collect::<HashSet<_>>().len(), TEXTS.len());
    }
}
