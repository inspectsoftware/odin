use std::collections::BTreeSet;

use crate::downloads::DownloadedFile;
use crate::kind::{Kind, Period, Preset, is_since};
use crate::sites::{CookieSite, Scope, kept_sites};
use crate::text::{Question, Text, Value};
use crate::total;

const SHOWN_FILES: usize = 6;
const SHOWN_SITES: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub url: String,
    pub time: i64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Weight {
    pub time: i64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    pub time: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    pub id: String,
    pub name: String,
    pub memory: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tabs {
    pub all: u64,
    pub loose: u64,
    pub memory: u64,
    pub frees: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub now: i64,
    pub remembers_history: bool,
    pub cache: u64,
    pub sites: u64,
    pub cookies: u64,
    pub icons: u64,
    pub logs: u64,
    pub icon_count: u64,
    pub history: Vec<Visit>,
    pub list: Vec<Weight>,
    pub sessions: Vec<Weight>,
    pub files: Vec<DownloadedFile>,
    pub open: Vec<Page>,
    pub cookie_sites: Vec<CookieSite>,
    pub kept: Vec<String>,
    pub tabs: Tabs,
    pub panels: Vec<Panel>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub n: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct InPeriod {
    pub history: Part,
    pub list: Part,
    pub sessions: Part,
    pub files: Part,
    pub cookies: u64,
    pub scope: Scope,
}

#[derive(Clone, Debug)]
pub struct Overview {
    pub(crate) facts: Facts,
    periods: [InPeriod; 5],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub period: Period,
    kinds: BTreeSet<Kind>,
    panels: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    pub picked: bool,
    pub partly: bool,
    pub fixed: bool,
    pub text: Text,
    pub amount: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub kind: Kind,
    pub bytes: u64,
    pub share: f32,
    pub picked: f32,
}

fn part_since<T>(items: &[T], since: Option<i64>, weigh: impl Fn(&T) -> (i64, u64)) -> Part {
    let own = items.iter().map(weigh).filter(|(time, _)| is_since(*time, since));
    own.fold(Part::default(), |sum, (_, bytes)| Part { n: sum.n + 1, bytes: sum.bytes.saturating_add(bytes) })
}

impl InPeriod {
    fn new(facts: &Facts, since: Option<i64>) -> Self {
        let visited = facts.history.iter().map(|visit| (visit.url.as_str(), visit.time));
        let open = facts.open.iter().map(|page| (page.url.as_str(), page.time));
        let scope = Scope::new(since, &facts.kept, visited.chain(open));
        Self {
            history: part_since(&facts.history, since, |visit| (visit.time, visit.bytes)),
            list: part_since(&facts.list, since, |row| (row.time, row.bytes)),
            sessions: part_since(&facts.sessions, since, |set| (set.time, set.bytes)),
            files: part_since(&facts.files, since, |file| (file.time, file.bytes)),
            cookies: total(facts.cookie_sites.iter().filter(|site| scope.takes(&site.site)).map(|site| site.n)),
            scope,
        }
    }
}

impl Default for Choice {
    fn default() -> Self {
        Self { period: Period::All, kinds: Preset::Light.kinds().iter().copied().collect(), panels: BTreeSet::new() }
    }
}

impl Choice {
    pub fn has(&self, kind: Kind, overview: &Overview) -> bool {
        overview.exists(kind)
            && match kind {
                Kind::Panels => !self.panels(overview).is_empty(),
                Kind::Sessions => self.kinds.contains(&kind) || self.kinds.contains(&Kind::History),
                _ => self.kinds.contains(&kind),
            }
    }

    pub fn kinds(&self, overview: &Overview) -> Vec<Kind> {
        Kind::ALL.into_iter().filter(|kind| self.has(*kind, overview)).collect()
    }

    pub fn pick(&mut self, kind: Kind, on: bool, overview: &Overview) {
        if kind == Kind::Panels {
            self.panels = if on { overview.panel_ids().collect() } else { BTreeSet::new() };
        } else if on {
            self.kinds.insert(kind);
        } else {
            self.kinds.remove(&kind);
        }
    }

    pub fn pick_panel(&mut self, id: &str, on: bool) {
        if on {
            self.panels.insert(id.to_owned());
        } else {
            self.panels.remove(id);
        }
    }

    pub fn has_panel(&self, id: &str) -> bool {
        self.panels.contains(id)
    }

    pub fn panels(&self, overview: &Overview) -> Vec<String> {
        overview.panel_ids().filter(|id| self.panels.contains(id)).collect()
    }

    pub fn use_preset(&mut self, preset: Preset, overview: &Overview) {
        for kind in Kind::ALL {
            self.pick(kind, preset.kinds().contains(&kind), overview);
        }
    }

    pub fn preset(&self, overview: &Overview) -> Option<Preset> {
        let same = |preset: &Preset| Kind::ALL.iter().filter(|kind| overview.exists(**kind)).all(|kind| self.has(*kind, overview) == preset.kinds().contains(kind));
        Preset::ALL.into_iter().find(same)
    }
}

impl Overview {
    pub fn new(mut facts: Facts) -> Self {
        facts.kept = kept_sites(&facts.kept);
        let periods = Period::ALL.map(|period| InPeriod::new(&facts, period.since(facts.now)));
        Self { facts, periods }
    }

    pub(crate) fn during(&self, period: Period) -> &InPeriod {
        &self.periods[period as usize]
    }

    fn panel_ids(&self) -> impl Iterator<Item = String> {
        self.facts.panels.iter().map(|panel| panel.id.clone())
    }

    pub fn panels(&self) -> &[Panel] {
        &self.facts.panels
    }

    pub fn bytes(&self, kind: Kind) -> u64 {
        let all = self.during(Period::All);
        match kind {
            Kind::Cache => self.facts.cache,
            Kind::Sites => self.facts.sites,
            Kind::Cookies => self.facts.cookies,
            Kind::Icons => self.facts.icons,
            Kind::Logs => self.facts.logs,
            Kind::History => all.history.bytes,
            Kind::List => all.list.bytes,
            Kind::Sessions => all.sessions.bytes,
            Kind::Files => all.files.bytes,
            Kind::Tabs | Kind::Panels => 0,
        }
    }

    pub fn total(&self) -> u64 {
        total(Kind::ALL.into_iter().map(|kind| self.bytes(kind)))
    }

    pub fn exists(&self, kind: Kind) -> bool {
        match kind {
            Kind::Panels => !self.facts.panels.is_empty(),
            Kind::Sessions | Kind::Logs | Kind::Icons => self.bytes(kind) > 0,
            _ => true,
        }
    }

    fn bytes_in(&self, kind: Kind, period: Period) -> Option<u64> {
        let own = self.during(period);
        match kind {
            Kind::History => Some(own.history.bytes),
            Kind::List => Some(own.list.bytes),
            Kind::Files => Some(own.files.bytes),
            Kind::Sessions => Some(own.sessions.bytes),
            Kind::Cookies | Kind::Sites if period != Period::All => None,
            _ => Some(self.bytes(kind)),
        }
    }

    fn frees_of(&self, kind: Kind, period: Period) -> u64 {
        match kind {
            Kind::Sites if !self.facts.kept.is_empty() => 0,
            Kind::Cookies | Kind::Files | Kind::Tabs | Kind::Panels => 0,
            _ => self.bytes_in(kind, period).unwrap_or(0),
        }
    }

    pub fn frees(&self, choice: &Choice) -> u64 {
        total(choice.kinds(self).into_iter().map(|kind| self.frees_of(kind, choice.period)))
    }

    pub fn bar(&self, choice: &Choice) -> Vec<Segment> {
        let all = self.total() as f64;
        let mut segments: Vec<_> = Kind::ALL
            .into_iter()
            .filter(|kind| self.bytes(*kind) > 0)
            .map(|kind| {
                let bytes = self.bytes(kind);
                let picked = if choice.has(kind, self) { self.bytes_in(kind, choice.period).unwrap_or(0) } else { 0 };
                Segment { kind, bytes, share: (bytes as f64 / all) as f32, picked: (picked as f64 / bytes as f64).min(1.0) as f32 }
            })
            .collect();
        segments.sort_by_key(|segment| std::cmp::Reverse(segment.bytes));
        segments
    }

    fn describe(&self, kind: Kind, period: Period) -> Text {
        let own = self.during(period);
        let whole = period == Period::All;
        match kind {
            Kind::Cache => Text::Plain("Pictures and scripts kept so that sites open faster. Always cleaned whole."),
            Kind::Sites => match &own.scope {
                Scope::Only(sites) => {
                    Text::Count(sites.len() as u64, "Of {n} site you visited in this period.", "Of {n} sites you visited in this period.")
                }
                _ => Text::Plain("Databases, saved state and offline copies of sites."),
            },
            Kind::Cookies => {
                let count = Text::Count(own.cookies, "{n} cookie", "{n} cookies");
                let key = if whole { "{count}. You will be signed out, except on sites you keep." } else { "{count} of sites you visited in this period." };
                Text::Filled(key, vec![("count", count.into())])
            }
            Kind::History => Text::Count(own.history.n, "{n} page, and the tabs you closed.", "{n} pages, and the tabs you closed."),
            Kind::List => Text::Count(own.list.n, "{n} entry. The files stay.", "{n} entries. The files stay."),
            Kind::Files => Text::Count(
                own.files.n,
                "{n} file goes to the Recycle Bin and leaves the list.",
                "{n} files go to the Recycle Bin and leave the list.",
            ),
            Kind::Icons => Text::Count(
                self.facts.icon_count,
                "Of {n} site. They come back when you visit it.",
                "Of {n} sites. They come back when you visit them.",
            ),
            Kind::Sessions => Text::Count(
                own.sessions.n,
                "{n} set of tabs you could bring back. Tabs you saved yourself stay.",
                "{n} sets of tabs you could bring back. Tabs you saved yourself stay.",
            ),
            Kind::Logs => Text::Plain("Records of crashes, kept only on this computer."),
            Kind::Tabs => Text::Count(
                self.facts.tabs.loose,
                "Closes {n} tab. Pinned tabs and the one in front stay.",
                "Closes {n} tabs. Pinned tabs and the one in front stay.",
            ),
            Kind::Panels => Text::Plain("Choose the ones to remove."),
        }
    }

    fn amount(&self, kind: Kind, period: Period) -> Option<Value> {
        let memory = |bytes| Value::from(Text::sized("{size} of memory", bytes));
        match kind {
            Kind::Tabs => Some(memory(self.facts.tabs.memory)),
            Kind::Panels => Some(total(self.facts.panels.iter().map(|panel| panel.memory))).filter(|bytes| *bytes > 0).map(memory),
            _ => self.bytes_in(kind, period).map(Value::Bytes),
        }
    }

    pub fn rows(&self, choice: &Choice) -> Vec<Row> {
        let row = |kind| Row {
            kind,
            picked: choice.has(kind, self),
            partly: kind == Kind::Panels && (1..self.facts.panels.len()).contains(&choice.panels(self).len()),
            fixed: kind == Kind::Sessions && choice.kinds.contains(&Kind::History),
            text: self.describe(kind, choice.period),
            amount: self.amount(kind, choice.period),
        };
        Kind::ALL.into_iter().filter(|kind| self.exists(*kind)).map(row).collect()
    }

    pub fn period_notes(&self, period: Period) -> Vec<Text> {
        let mut notes = Vec::new();
        if period != Period::All {
            notes.push(Text::Plain("The period applies to history, downloads, cookies and site data."));
            if !self.facts.remembers_history {
                notes.push(Text::Plain("Odin does not remember your history now, so it may not know all the sites you visited."));
            }
        }
        notes
    }

    pub fn button(&self, choice: &Choice) -> Text {
        match self.frees(choice) {
            0 => Text::Plain("Clean"),
            bytes => Text::sized("Clean, frees about {size}", bytes),
        }
    }

    pub fn notes(&self, choice: &Choice) -> Vec<Text> {
        let files = self.during(choice.period).files;
        let mut notes = Vec::new();
        if choice.has(Kind::Files, self) && files.n > 0 {
            notes.push(Text::sized("{size} of downloads go to the Recycle Bin. That space is free once you empty it.", files.bytes));
        }
        if choice.has(Kind::Sites, self) && self.facts.sites > 0 && self.frees_of(Kind::Sites, choice.period) == 0 {
            notes.push(Text::Plain("How much the site data takes is known only afterwards."));
        }
        if choice.has(Kind::Tabs, self) && self.facts.tabs.frees > 0 {
            notes.push(Text::sized("Closing the tabs gives back about {size} of memory.", self.facts.tabs.frees));
        }
        notes
    }

    pub fn question(&self, choice: &Choice) -> Option<Question> {
        let files = self.during(choice.period).files;
        if !choice.has(Kind::Files, self) || files.n == 0 {
            return None;
        }
        let since = choice.period.since(self.facts.now);
        let names = self.facts.files.iter().filter(|file| is_since(file.time, since)).take(SHOWN_FILES).map(DownloadedFile::name);
        let question = Question {
            title: Text::Count(files.n, "Move {n} downloaded file to the Recycle Bin?", "Move {n} downloaded files to the Recycle Bin?"),
            text: Text::sized("{size} in total. You can bring files back from the Recycle Bin until you empty it.", files.bytes),
            names: Vec::new(),
            more: None,
            yes: "Move and clean",
        };
        Some(question.listing(names.collect(), files.n))
    }

    pub fn is_kept(&self, site: &str) -> bool {
        self.facts.kept.iter().any(|kept| kept == site)
    }

    pub fn cookie_sites(&self, search: &str, all: bool) -> (Vec<CookieSite>, usize) {
        let words = search.trim().to_lowercase();
        let has_cookies = |site: &String| self.facts.cookie_sites.iter().any(|other| other.site == *site);
        let empty = self.facts.kept.iter().filter(|site| !has_cookies(site)).map(|site| CookieSite { site: site.clone(), n: 0 });
        let mut found: Vec<_> = self.facts.cookie_sites.iter().cloned().chain(empty).filter(|site| site.site.contains(&words)).collect();
        found.sort_by_key(|site| !self.is_kept(&site.site));
        let count = found.len();
        if !all && words.is_empty() {
            found.truncate(SHOWN_SITES);
        }
        (found, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{file, visit};

    const DAY: i64 = 86_400;
    const NOW: i64 = 100 * DAY;

    fn facts() -> Facts {
        let site = |site: &str, n| CookieSite { site: site.into(), n };
        Facts {
            now: NOW,
            remembers_history: true,
            cache: 1000,
            sites: 500,
            cookies: 50,
            icons: 10,
            icon_count: 3,
            history: vec![visit("https://www.new.com/", NOW - 60, 100), visit("https://old.com/", NOW - 2 * DAY, 100)],
            list: vec![Weight { time: NOW - 60, bytes: 30 }, Weight { time: 0, bytes: 30 }],
            files: vec![file(1, NOW - 60, 4000), file(2, NOW - 2 * DAY, 5000)],
            open: vec![Page { url: "https://kept.com/".into(), time: NOW }],
            cookie_sites: vec![site("old.com", 5), site("new.com", 3), site("kept.com", 2)],
            kept: vec!["kept.com".into(), "empty.com".into(), "../damaged".into()],
            tabs: Tabs { all: 4, loose: 2, memory: 900, frees: 400 },
            panels: ["a", "b"].map(|id| Panel { id: id.into(), name: id.into(), memory: 0 }).to_vec(),
            ..Facts::default()
        }
    }

    #[test]
    fn a_period_counts_only_what_is_inside() {
        let overview = Overview::new(facts());
        let day = overview.during(Period::Day);
        assert_eq!((day.history, day.files, day.cookies), (Part { n: 1, bytes: 100 }, Part { n: 1, bytes: 4000 }, 3));
        assert_eq!(day.scope, Scope::Only(BTreeSet::from(["new.com".into()])));
        let all = overview.during(Period::All);
        assert_eq!((all.history.n, all.files.n, all.cookies), (2, 2, 8));
        assert_eq!(overview.total(), 1000 + 500 + 50 + 200 + 60 + 9000 + 10);
        assert_eq!(overview.period_notes(Period::Day).len(), 1);
        assert_eq!(Overview::new(Facts { remembers_history: false, ..facts() }).period_notes(Period::Day).len(), 2);
        assert!(overview.period_notes(Period::All).is_empty());
    }

    #[test]
    fn the_choice_follows_the_presets() {
        let overview = Overview::new(facts());
        let mut choice = Choice::default();
        assert_eq!(choice.kinds(&overview), [Kind::Cache, Kind::Icons]);
        for preset in Preset::ALL {
            choice.use_preset(preset, &overview);
            assert_eq!(choice.preset(&overview), Some(preset));
        }
        assert!(choice.has_panel("a") && !choice.has(Kind::Logs, &overview));
        choice.pick_panel("a", false);
        let row = overview.rows(&choice).into_iter().find(|row| row.kind == Kind::Panels).unwrap();
        assert!(row.picked && row.partly && row.amount.is_none());
        choice.pick_panel("gone", true);
        assert_eq!(choice.panels(&overview), ["b"]);
        choice.pick_panel("b", false);
        assert_eq!((choice.preset(&overview), choice.has(Kind::Panels, &overview)), (None, false));
    }

    #[test]
    fn history_takes_the_earlier_sessions_with_it() {
        let overview = Overview::new(Facts { sessions: vec![Weight { time: NOW, bytes: 7 }], ..facts() });
        let mut choice = Choice::default();
        choice.pick(Kind::History, true, &overview);
        assert!(choice.has(Kind::Sessions, &overview));
        assert!(overview.rows(&choice).iter().any(|row| row.kind == Kind::Sessions && row.fixed && row.picked));
    }

    #[test]
    fn the_button_promises_only_what_is_known() {
        let overview = Overview::new(facts());
        let mut choice = Choice::default();
        choice.use_preset(Preset::Everything, &overview);
        assert_eq!(overview.frees(&choice), 1000 + 200 + 60 + 10);
        assert_eq!(overview.notes(&choice).len(), 3);
        let free = Overview::new(Facts { kept: Vec::new(), ..facts() });
        assert_eq!(free.frees(&choice), 1000 + 500 + 200 + 60 + 10);
        choice.period = Period::Day;
        assert_eq!(free.frees(&choice), 1000 + 100 + 30 + 10);
        choice.use_preset(Preset::Light, &overview);
        choice.pick(Kind::Cache, false, &overview);
        choice.pick(Kind::Icons, false, &overview);
        assert_eq!(overview.button(&choice), Text::Plain("Clean"));
        let segments = overview.bar(&choice);
        assert!(segments[0].kind == Kind::Files && segments.iter().all(|segment| segment.picked == 0.0));
        assert!((segments.iter().map(|segment| segment.share).sum::<f32>() - 1.0).abs() < 0.001);
    }

    #[test]
    fn moving_files_is_asked_first() {
        let overview = Overview::new(Facts { files: (1..=9).map(|n| file(n, NOW, 1)).collect(), ..facts() });
        let mut choice = Choice::default();
        assert_eq!(overview.question(&choice), None);
        choice.pick(Kind::Files, true, &overview);
        let question = overview.question(&choice).unwrap();
        assert_eq!((question.names.len(), question.names[0].as_str()), (6, "1.bin"));
        assert_eq!(question.more, Some(Text::Count(3, "and {n} more", "and {n} more")));
        assert_eq!(Overview::new(Facts { files: Vec::new(), ..facts() }).question(&choice), None);
    }

    #[test]
    fn kept_sites_come_first_even_without_cookies() {
        let overview = Overview::new(facts());
        let names = |sites: Vec<CookieSite>| sites.into_iter().map(|site| site.site).collect::<Vec<_>>();
        assert_eq!(names(overview.cookie_sites("", false).0), ["kept.com", "empty.com", "old.com", "new.com"]);
        assert_eq!(names(overview.cookie_sites(" NEW ", false).0), ["new.com"]);
        let cookie_sites = (0..20).map(|n| CookieSite { site: format!("s{n}.com"), n: 1 }).collect();
        let many = Overview::new(Facts { cookie_sites, ..facts() });
        let (shown, count) = many.cookie_sites("", false);
        assert_eq!((shown.len(), count, many.cookie_sites("", true).0.len()), (8, 22, 22));
    }

    #[test]
    fn hostile_numbers_do_not_overflow() {
        let huge = Facts {
            now: i64::MIN,
            cache: u64::MAX,
            history: vec![visit("::", i64::MIN, u64::MAX), visit("", i64::MAX, u64::MAX)],
            cookie_sites: vec![CookieSite { site: "a.com".into(), n: u64::MAX }, CookieSite { site: "b.com".into(), n: 1 }],
            ..facts()
        };
        let overview = Overview::new(huge);
        assert_eq!((overview.total(), overview.frees(&Choice::default())), (u64::MAX, u64::MAX));
    }
}
