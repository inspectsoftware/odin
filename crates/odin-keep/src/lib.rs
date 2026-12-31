mod address;
mod bookmarks;
mod clock;
mod crashes;
pub mod file;
mod sets;
mod spaces;
mod tabs;
mod transfer;
mod updates;

pub use bookmarks::read_bookmarks;
pub use clock::{Words, day_name, day_title, now, when};
pub use crashes::{About, Ending, Gone, Incident, Journal, Kind, Reason, Report, TabsAfter, install_panic_hook, unexpected_end};
pub use sets::{Group, Kept, KeptTab, KeptWindow, Opened, Scope, Search, Space, TabSet, Trouble};
pub use spaces::{Next, Removal, Workspace, Workspaces};
pub use tabs::{
    Tab, after_closing, duplicates, following, in_workspace, move_before, nth, others, pinned_first, sort_by_site, step, toggle_pin,
};
pub use updates::{EVERY, FEED, FIRST_CHECK, Feed, Info, READY_NOTICE, Status, Updates, from_hex};

pub const TEXTS: &[&str] = &[
    "A page crashed",
    "A page ran out of memory",
    "A page stopped responding",
    "A part of Odin stopped",
    "An error inside Odin",
    "Loading version {version}: {percent}",
    "Looking for a new version…",
    "Odin closed unexpectedly",
    "Odin closed unexpectedly last time.",
    "Odin closed unexpectedly last time. Your tabs are open again.",
    "Odin {version} is ready. It installs itself when you close the browser.",
    "Personal",
    "The check did not work. Odin will try again later.",
    "The file could not be written.",
    "The list of saved tabs could not be opened, so changes to it will not be kept.",
    "The list of saved tabs could not be read. Odin opened its last copy.",
    "The list of saved tabs was damaged. Odin kept the damaged file and started a new list.",
    "There are more than {n} tabs in this file.",
    "There are no web pages in this file.",
    "There is nothing to save: open a page first.",
    "This file could not be read.",
    "This file is too big to be a list of tabs.",
    "This file was not exported from Odin.",
    "This version has no update address yet, so new versions have to be installed by hand.",
    "Today, {time}",
    "Version {version} is ready.",
    "Work",
    "Workspace",
    "Yesterday, {time}",
    "You have the latest version.",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_is_announced() {
        let handed_out = Kind::ALL
            .into_iter()
            .map(Kind::text)
            .chain(Trouble::ALL.into_iter().map(Trouble::text))
            .chain(Opened::ALL.into_iter().filter_map(Opened::text))
            .chain(Status::ALL.into_iter().filter_map(Status::text))
            .chain([true, false].map(unexpected_end))
            .chain(clock::TEXTS)
            .chain(spaces::TEXTS)
            .chain([READY_NOTICE]);
        let mut found: Vec<&str> = handed_out.collect();
        found.sort_unstable();
        found.dedup();
        assert_eq!(found, TEXTS);
    }

    #[test]
    fn everything_can_be_handed_to_a_worker() {
        fn send<T: Send>() {}
        fn shared<T: Send + Sync>() {}
        send::<Kept>();
        send::<Workspaces>();
        shared::<Journal>();
        shared::<Updates>();
    }
}
