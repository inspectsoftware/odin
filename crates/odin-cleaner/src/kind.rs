const MINUTE: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Cache,
    Sites,
    Cookies,
    History,
    List,
    Files,
    Icons,
    Sessions,
    Logs,
    Tabs,
    Panels,
}

impl Kind {
    pub const ALL: [Self; 11] = [
        Self::Cache,
        Self::Sites,
        Self::Cookies,
        Self::History,
        Self::List,
        Self::Files,
        Self::Icons,
        Self::Sessions,
        Self::Logs,
        Self::Tabs,
        Self::Panels,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cache => "Cached files",
            Self::Sites => "Site data",
            Self::Cookies => "Cookies",
            Self::History => "History",
            Self::List => "List of downloads",
            Self::Files => "Downloaded files",
            Self::Icons => "Site icons",
            Self::Sessions => "Earlier sessions",
            Self::Logs => "Crash reports",
            Self::Tabs => "Open tabs",
            Self::Panels => "Sites in the sidebar",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    Quarter,
    Hour,
    Day,
    Week,
    #[default]
    All,
}

impl Period {
    pub const ALL: [Self; 5] = [Self::Quarter, Self::Hour, Self::Day, Self::Week, Self::All];

    pub fn name(self) -> &'static str {
        match self {
            Self::Quarter => "15 minutes",
            Self::Hour => "Hour",
            Self::Day => "Day",
            Self::Week => "Week",
            Self::All => "All time",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Quarter => "15 min",
            Self::All => "All",
            _ => self.name(),
        }
    }

    pub fn since(self, now: i64) -> Option<i64> {
        let length = match self {
            Self::Quarter => 15 * MINUTE,
            Self::Hour => 60 * MINUTE,
            Self::Day => 1440 * MINUTE,
            Self::Week => 7 * 1440 * MINUTE,
            Self::All => return None,
        };
        Some(now.saturating_sub(length))
    }
}

pub(crate) fn is_since(time: i64, since: Option<i64>) -> bool {
    since.is_none_or(|start| time >= start)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Light,
    Medium,
    Everything,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Light, Self::Medium, Self::Everything];

    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Medium => "Medium",
            Self::Everything => "Everything",
        }
    }

    pub fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Light => &[Kind::Cache, Kind::Icons],
            Self::Medium => &[Kind::Cache, Kind::Icons, Kind::History, Kind::Sessions, Kind::List, Kind::Logs],
            Self::Everything => &Kind::ALL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_never_reaches_further_than_it_says() {
        assert_eq!(Period::Quarter.since(10_000), Some(9_100));
        assert_eq!(Period::Week.since(1_000_000), Some(395_200));
        assert_eq!(Period::All.since(10_000), None);
        assert_eq!(Period::Day.since(i64::MIN), Some(i64::MIN));
        assert!(is_since(9_100, Some(9_100)) && !is_since(9_099, Some(9_100)) && is_since(i64::MIN, None));
    }
}
