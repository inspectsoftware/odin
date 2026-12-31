#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Bytes(u64),
    Name(String),
    Text(Box<Text>),
    List(Vec<Value>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Plain(&'static str),
    Filled(&'static str, Vec<(&'static str, Value)>),
    Count(u64, &'static str, &'static str),
}

impl Text {
    pub(crate) fn sized(key: &'static str, bytes: u64) -> Self {
        Self::Filled(key, vec![("size", Value::Bytes(bytes))])
    }

    pub fn key(&self) -> &'static str {
        match self {
            Self::Plain(key) | Self::Filled(key, _) | Self::Count(_, _, key) => key,
        }
    }
}

impl From<Text> for Value {
    fn from(text: Text) -> Self {
        Self::Text(Box::new(text))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: Text,
    pub text: Text,
    pub names: Vec<String>,
    pub more: Option<Text>,
    pub yes: &'static str,
}

impl Question {
    pub(crate) fn listing(mut self, names: Vec<String>, all: u64) -> Self {
        let more = all.saturating_sub(names.len() as u64);
        self.more = (more > 0).then_some(Text::Count(more, "and {n} more", "and {n} more"));
        self.names = names;
        self
    }
}

pub fn size_parts(bytes: u64) -> (f64, usize, &'static str) {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let unit = (bytes.checked_ilog2().unwrap_or(0) / 10).min(4);
    (bytes as f64 / 1024_f64.powi(unit as i32), usize::from(unit > 1), UNITS[unit as usize])
}

pub const TEXTS: &[&str] = &[
    "15 min",
    "15 minutes",
    "All",
    "All time",
    "Always cleaned whole",
    "B",
    "Cached files",
    "Choose the ones to remove.",
    "Clean",
    "Clean, frees about {size}",
    "Cleaned",
    "Cleared: {what}.",
    "Clear history",
    "Clear private data",
    "Closes {n} tabs. Pinned tabs and the one in front stay.",
    "Closing the tabs gives back about {size} of memory.",
    "Cookies",
    "Cookies and site data",
    "Crash reports",
    "Databases, saved state and offline copies of sites.",
    "Day",
    "Delete {n} files for good now?",
    "Done",
    "Downloaded files",
    "Earlier sessions",
    "Empty the cache now?",
    "Everything",
    "Forget the {n} oldest pages now?",
    "Freed {size}",
    "From {min} to {max}",
    "GB",
    "History",
    "Hour",
    "How much the site data takes is known only afterwards.",
    "It takes {size}, more than {limit}. Sites you visit often will load a little slower the first time.",
    "KB",
    "Light",
    "List of downloads",
    "MB",
    "Medium",
    "Move and clean",
    "Move {n} downloaded files to the Recycle Bin?",
    "Move {n} files to the Recycle Bin now?",
    "Now {size}.",
    "Now {size}. Applies fully after a restart of Odin; until then an overfull cache is emptied.",
    "Now {size}. The oldest pages are forgotten first.",
    "Odin does not remember your history now, so it may not know all the sites you visited.",
    "Of private windows only",
    "Of the sites you visited in this period",
    "Of {n} sites you visited in this period.",
    "Of {n} sites. They come back when you visit them.",
    "Only of open sites, because history is off",
    "Only what private windows hold. Your normal windows are not touched.",
    "Open tabs",
    "Pages, closed tabs and earlier sessions",
    "Pictures and scripts kept so that sites open faster. Always cleaned whole.",
    "Records of crashes, kept only on this computer.",
    "Set the limit",
    "Signs you out of sites, except those you keep",
    "Site data",
    "Site icons",
    "Sites in the sidebar",
    "TB",
    "The downloaded files have changed in the meantime, so nothing was cleaned. Please look again.",
    "The files themselves stay",
    "The oldest files from the list of downloads are deleted for good. The newest one always stays.",
    "The oldest files from the list of downloads go to the Recycle Bin. The newest one always stays.",
    "The period applies to history, downloads, cookies and site data.",
    "Week",
    "Your downloads take more than {limit}. The oldest go first, {size} in total.",
    "Your history takes more than {limit}. This cannot be undone.",
    "and {n} more",
    "{count} of sites you visited in this period.",
    "{count}. You will be signed out, except on sites you keep.",
    "{n} cookies",
    "{n} cookies deleted",
    "{n} entries of the list",
    "{n} entries. The files stay.",
    "{n} files could not be moved",
    "{n} files go to the Recycle Bin and leave the list.",
    "{n} files moved to the Recycle Bin",
    "{n} pages",
    "{n} pages forgotten",
    "{n} pages, and the tabs you closed.",
    "{n} sessions forgotten",
    "{n} sets of tabs you could bring back. Tabs you saved yourself stay.",
    "{n} sites removed from the sidebar",
    "{n} tabs closed",
    "{size} in total. You can bring files back from the Recycle Bin until you empty it.",
    "{size} of cached files",
    "{size} of downloads go to the Recycle Bin. That space is free once you empty it.",
    "{size} of memory",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_have_the_right_unit() {
        assert_eq!(size_parts(0), (0.0, 0, "B"));
        assert_eq!(size_parts(1023), (1023.0, 0, "B"));
        assert_eq!(size_parts(1024), (1.0, 0, "KB"));
        assert_eq!(size_parts(3 << 19), (1.5, 1, "MB"));
        assert_eq!(size_parts(u64::MAX).2, "TB");
    }

    #[test]
    fn every_text_in_the_code_is_listed() {
        let sources = [
            include_str!("kind.rs"),
            include_str!("limits.rs"),
            include_str!("overview.rs"),
            include_str!("plan.rs"),
            include_str!("quick.rs"),
        ];
        let code: String = sources.iter().map(|source| source.split("#[cfg(test)]").next().unwrap()).collect();
        let is_text = |text: &&str| *text != "Json" && !text.starts_with(|first: char| first.is_ascii_lowercase());
        let texts: Vec<_> = code.split('"').skip(1).step_by(2).filter(is_text).collect();
        let is_singular = |text: &str| {
            let rest = |(at, found): (usize, &str)| code[at + found.len()..].trim_start_matches([',', ' ', '\n']).starts_with('"');
            code.match_indices(&format!("\"{text}\"")).all(rest)
        };
        for text in &texts {
            assert!(TEXTS.contains(text) || is_singular(text), "{text}");
        }
        for text in TEXTS {
            assert!(texts.contains(text) || ["B", "KB", "MB", "GB", "TB", "and {n} more"].contains(text), "{text}");
        }
    }
}
