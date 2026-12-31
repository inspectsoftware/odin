#![cfg(windows)]

mod bin;
mod downloads;
mod folders;
mod held;
mod kind;
mod limits;
mod overview;
mod plan;
mod quick;
mod sites;
mod text;
mod watch;

#[cfg(test)]
mod testing;

pub use downloads::{DownloadedFile, Removal, Removed, remove_downloads, stamp_of, untouched};
pub use folders::{Folder, Folders, Swept, is_crash_dump, is_crash_report};
pub use kind::{Kind, Period, Preset};
pub use limits::{Limit, LimitOrder, Preview, Schedule, Storage};
pub use overview::{Choice, Facts, Overview, Page, Panel, Part, Row, Segment, Tabs, Visit, Weight};
pub use plan::{Changed, Line, Order, Report};
pub use quick::{Cleared, Quick, QuickBox, QuickPart};
pub use sites::{CookieSite, Scope, cookie_sites, keep, kept_sites, site_of};
pub use text::{Question, TEXTS, Text, Value, size_parts};
pub use watch::Watch;

fn total(sizes: impl Iterator<Item = u64>) -> u64 {
    sizes.fold(0, u64::saturating_add)
}
