use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use url::Url;

const LONGEST_ID: usize = 64;

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Id(pub(crate) String);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Progressing,
    Paused,
    Completed,
    Cancelled,
    Interrupted,
    Unconfirmed,
}

impl State {
    pub fn is_live(self) -> bool {
        matches!(self, Self::Progressing | Self::Paused)
    }

    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::Paused => Some("paused"),
            Self::Cancelled => Some("Cancelled"),
            Self::Interrupted => Some("Failed"),
            Self::Progressing | Self::Completed | Self::Unconfirmed => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Failure {
    NoSite,
    Network,
    Unsafe,
    Missing,
    Server,
    Disk,
}

impl Failure {
    pub fn text(self) -> &'static str {
        match self {
            Self::NoSite => "Cannot find this site",
            Self::Network => "Check your internet connection and try again.",
            Self::Unsafe => "This connection is not safe",
            Self::Missing => "File not found",
            Self::Server => "Failed",
            Self::Disk => "The file could not be written.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Pause,
    Resume,
    Cancel,
    Confirm,
    Retry,
    Open,
    Show,
    Remove,
}

impl Action {
    pub fn text(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Cancel => "Cancel",
            Self::Confirm => "Save",
            Self::Retry => "Try again",
            Self::Open => "Open",
            Self::Show => "Show in folder",
            Self::Remove => "Remove from list",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Part {
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    pub identity: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Record {
    pub id: Id,
    pub name: String,
    #[serde(serialize_with = "lossy")]
    pub file: PathBuf,
    pub url: String,
    pub state: State,
    pub received: u64,
    pub total: u64,
    pub time: u64,
    #[serde(skip)]
    pub speed: u64,
    #[serde(default)]
    pub dangerous: bool,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) stamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) part: Option<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) modified: Option<String>,
}

impl Record {
    pub fn host(&self) -> Option<String> {
        Url::parse(&self.url).ok()?.host_str().map(str::to_owned)
    }

    pub fn progress(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.received as f64 / self.total as f64).min(1.0) as f32)
    }

    pub fn actions(&self) -> &'static [Action] {
        match self.state {
            State::Progressing => &[Action::Pause, Action::Cancel],
            State::Paused => &[Action::Resume, Action::Cancel],
            State::Completed => &[Action::Open, Action::Show, Action::Remove],
            State::Unconfirmed => &[Action::Confirm, Action::Cancel],
            State::Cancelled | State::Interrupted if self.address().is_some() => &[Action::Retry, Action::Remove],
            State::Cancelled | State::Interrupted => &[Action::Remove],
        }
    }

    pub(crate) fn address(&self) -> Option<Url> {
        Url::parse(&self.url).ok().filter(is_web)
    }

    pub(crate) fn validator(&self) -> Option<&str> {
        self.etag.as_deref().filter(|tag| tag.starts_with('"')).or(self.modified.as_deref())
    }

    pub(crate) fn is_sane(&self) -> bool {
        let safe_part = self.part.as_ref().is_none_or(|part| part.path.is_absolute() && ends_with_part(&part.path));
        !self.id.0.is_empty() && self.id.0.len() <= LONGEST_ID && !self.name.is_empty() && self.file.is_absolute() && safe_part
    }
}

pub(crate) fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.has_host()
}

fn ends_with_part(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "part")
}

fn lossy<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.to_string_lossy())
}

fn lenient<'de, D: Deserializer<'de>>(source: D) -> Result<Option<Failure>, D::Error> {
    let value = serde_json::Value::deserialize(source)?;
    Ok(serde_json::from_value(value).ok())
}
