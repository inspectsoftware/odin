mod data;
mod disk;
mod downloads;
mod gate;
mod http;
mod job;
mod kept;
mod name;
mod permissions;
mod record;
mod site;
#[cfg(test)]
mod testing;
mod transfer;

pub use data::contents_of;
pub use disk::{Trouble, open_file, open_link, show_in_folder};
pub use downloads::{Downloads, Event, ForeignState, Headers, Only, Order, Place, Report, Request, Summary};
pub use gate::{Admission, Gate};
pub use name::{is_dangerous, name_for, safe_name};
pub use permissions::{Answer, Choice, Decision, EXTERNAL, Permission, Permissions, SILENT, WANTS, external_target, wishes};
pub use record::{Action, Failure, Id, Record, State};
pub use site::{SiteInfo, site_info};

pub const CANNOT_SAVE: &str = "Odin cannot save your changes. Another program may be holding its files, or the disk may be full.";
pub const PROGRESS: &str = "{done} of {total}";
pub const SPEED: &str = "{speed}/s";
pub const EMPTY: &str = "Files you download will appear here.";
pub const CLEAR: &str = "Clear list";

pub const TEXTS: &[&str] = &[
    CANNOT_SAVE,
    PROGRESS,
    SPEED,
    EMPTY,
    CLEAR,
    "paused",
    "Cancelled",
    "Failed",
    "File not found",
    "Cannot find this site",
    "Check your internet connection and try again.",
    "This connection is not safe",
    "The file could not be written.",
    "Cannot open the file",
    "Pause",
    "Resume",
    "Cancel",
    "Save",
    "Try again",
    "Open",
    "Show in folder",
    "Remove from list",
    WANTS,
    EXTERNAL,
    "use your camera and microphone",
    "use your camera",
    "use your microphone",
    "know your location",
    "show notifications",
    "read your clipboard",
    "use MIDI devices",
    "control MIDI devices",
    "know when you are away",
    "download several files",
    "camera",
    "microphone",
    "location",
    "notifications",
    "clipboard",
    "MIDI devices",
    "control of MIDI devices",
    "your absence",
    "several downloads",
    "Camera",
    "Microphone",
    "Location",
    "Notifications",
    "Several downloads",
    "Allow",
    "Allow once",
    "Block",
    "Ask",
    "allowed",
    "blocked",
    "Encrypted connection",
    "Not encrypted. Do not enter passwords here.",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_is_listed_once() {
        let states = [State::Paused, State::Cancelled, State::Interrupted].into_iter().filter_map(State::text);
        let failures = [Failure::NoSite, Failure::Network, Failure::Unsafe, Failure::Missing, Failure::Server, Failure::Disk].map(Failure::text);
        let actions = [
            Action::Pause,
            Action::Resume,
            Action::Cancel,
            Action::Confirm,
            Action::Retry,
            Action::Open,
            Action::Show,
            Action::Remove,
        ]
        .map(Action::text);
        let permissions = Permission::ALL.into_iter().flat_map(|permission| [permission.wish(), permission.name()]);
        let choices = [Choice::Allow, Choice::Deny].into_iter().flat_map(|choice| [choice.text(), Choice::label(Some(choice))]);
        let troubles = [Trouble::Missing, Trouble::CannotOpen].map(Trouble::text);
        let handed_out = states.chain(failures).chain(actions).chain(permissions).chain(choices).chain(troubles);
        for text in handed_out.chain(Answer::ALL.map(Answer::text)).chain([Choice::label(None)]) {
            assert!(TEXTS.contains(&text), "{text}");
        }
        let mut sorted = TEXTS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), TEXTS.len());
    }

    #[test]
    fn the_list_can_be_used_from_every_thread() {
        fn check<T: Send + Sync>() {}
        check::<Downloads>();
        check::<Event>();
        check::<Permissions>();
    }
}
