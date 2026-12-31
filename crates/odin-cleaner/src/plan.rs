use std::collections::BTreeSet;

use crate::downloads::{DownloadedFile, Removed};
use crate::kind::{Kind, is_since};
use crate::overview::{Choice, Overview};
use crate::sites::Scope;
use crate::text::{Text, Value};
use crate::total;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    RemoveDownloads(Vec<DownloadedFile>),
    CloseTabs,
    RemovePanels(Vec<String>),
    ForgetSites { cookies: bool, storage: bool, scope: Scope },
    ForgetSessions { since: Option<i64> },
    ForgetHistory { since: Option<i64> },
    ForgetList { since: Option<i64> },
    ForgetIcons,
    EmptyCache,
    DeleteLogs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changed;

impl Changed {
    pub fn text(self) -> &'static str {
        "The downloaded files have changed in the meantime, so nothing was cleaned. Please look again."
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub parts: Vec<Value>,
    pub failed: Option<Text>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub freed: u64,
    pub lines: Vec<Line>,
}

impl Order {
    pub fn forget_site(site: &str) -> Option<Self> {
        let site = crate::sites::site_of(site)?;
        Some(Self::ForgetSites { cookies: true, storage: true, scope: Scope::Only(BTreeSet::from([site])) })
    }

    pub fn kinds(&self) -> &'static [Kind] {
        match self {
            Self::RemoveDownloads(_) => &[Kind::Files],
            Self::CloseTabs => &[Kind::Tabs],
            Self::RemovePanels(_) => &[Kind::Panels],
            Self::ForgetSites { cookies: true, storage: true, .. } => &[Kind::Sites, Kind::Cookies],
            Self::ForgetSites { cookies: true, .. } => &[Kind::Cookies],
            Self::ForgetSites { storage: true, .. } => &[Kind::Sites],
            Self::ForgetSites { .. } => &[],
            Self::ForgetSessions { .. } => &[Kind::Sessions],
            Self::ForgetHistory { .. } => &[Kind::History],
            Self::ForgetList { .. } => &[Kind::List],
            Self::ForgetIcons => &[Kind::Icons],
            Self::EmptyCache => &[Kind::Cache],
            Self::DeleteLogs => &[Kind::Logs],
        }
    }
}

impl Overview {
    pub fn plan(&self, choice: &Choice, fresh: &Self) -> Result<Vec<Order>, Changed> {
        let since = choice.period.since(fresh.facts.now);
        let (shown, own) = (self.during(choice.period), fresh.during(choice.period));
        let has = |kind| choice.has(kind, self);
        let mut orders = Vec::new();
        if has(Kind::Files) && shown.files.n > 0 {
            if shown.files != own.files {
                return Err(Changed);
            }
            orders.push(Order::RemoveDownloads(fresh.facts.files.iter().filter(|file| is_since(file.time, since)).cloned().collect()));
        }
        if has(Kind::Tabs) {
            orders.push(Order::CloseTabs);
        }
        if has(Kind::Panels) {
            orders.push(Order::RemovePanels(choice.panels(self)));
        }
        let (cookies, storage) = (has(Kind::Cookies), has(Kind::Sites));
        if (cookies || storage) && !own.scope.is_empty() {
            orders.push(Order::ForgetSites { cookies, storage, scope: own.scope.clone() });
        }
        let rest = [
            (Kind::Sessions, Order::ForgetSessions { since }),
            (Kind::History, Order::ForgetHistory { since }),
            (Kind::List, Order::ForgetList { since }),
            (Kind::Icons, Order::ForgetIcons),
            (Kind::Cache, Order::EmptyCache),
            (Kind::Logs, Order::DeleteLogs),
        ];
        let goes = |kind| has(kind) || (kind == Kind::Sessions && has(Kind::History));
        orders.extend(rest.into_iter().filter(|(kind, _)| goes(*kind)).map(|(_, order)| order));
        Ok(orders)
    }

    fn count(&self, kind: Kind) -> u64 {
        let all = self.during(crate::kind::Period::All);
        match kind {
            Kind::History => all.history.n,
            Kind::Sessions => all.sessions.n,
            Kind::Cookies => total(self.facts.cookie_sites.iter().map(|site| site.n)),
            Kind::Tabs => self.facts.tabs.all,
            Kind::Panels => self.facts.panels.len() as u64,
            _ => 0,
        }
    }
}

impl Line {
    fn new(kind: Kind, removed: &Removed, before: &Overview, after: &Overview) -> Self {
        let n = before.count(kind).saturating_sub(after.count(kind));
        let bytes = before.bytes(kind).saturating_sub(after.bytes(kind));
        let mut parts = Vec::new();
        let mut failed = None;
        match kind {
            Kind::Files => {
                parts.push(Text::Count(removed.gone.len() as u64, "{n} file moved to the Recycle Bin", "{n} files moved to the Recycle Bin").into());
                parts.push(Value::Bytes(removed.bytes()));
                failed = (removed.failed > 0).then_some(Text::Count(removed.failed, "{n} file could not be moved", "{n} files could not be moved"));
            }
            Kind::Tabs => {
                parts.push(Text::Count(n, "{n} tab closed", "{n} tabs closed").into());
                let memory = before.facts.tabs.memory.saturating_sub(after.facts.tabs.memory);
                if memory > 0 {
                    parts.push(Text::sized("{size} of memory", memory).into());
                }
            }
            Kind::Panels => parts.push(Text::Count(n, "{n} site removed from the sidebar", "{n} sites removed from the sidebar").into()),
            Kind::Cookies => parts.push(Text::Count(n, "{n} cookie deleted", "{n} cookies deleted").into()),
            Kind::History => parts.push(Text::Count(n, "{n} page forgotten", "{n} pages forgotten").into()),
            Kind::Sessions => parts.push(Text::Count(n, "{n} session forgotten", "{n} sessions forgotten").into()),
            Kind::Cache | Kind::Sites | Kind::List | Kind::Icons | Kind::Logs => {}
        }
        if bytes > 0 && kind != Kind::Files {
            parts.push(Value::Bytes(bytes));
        }
        if parts.is_empty() {
            parts.push(Text::Plain("Cleaned").into());
        }
        Self { kind, parts, failed }
    }
}

impl Report {
    pub fn new(orders: &[Order], removed: &Removed, before: &Overview, after: &Overview) -> Self {
        let done: BTreeSet<Kind> = orders.iter().flat_map(Order::kinds).copied().collect();
        let measured = done.iter().filter(|kind| **kind != Kind::Files);
        Self {
            freed: total(measured.map(|kind| before.bytes(*kind).saturating_sub(after.bytes(*kind)))),
            lines: done.iter().map(|kind| Line::new(*kind, removed, before, after)).collect(),
        }
    }

    pub fn title(&self) -> Text {
        if self.freed > 0 { Text::sized("Freed {size}", self.freed) } else { Text::Plain("Done") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::{Period, Preset};
    use crate::overview::{Facts, Panel, Tabs, Weight};
    use crate::sites::CookieSite;
    use crate::testing::{file, visit};

    const NOW: i64 = 1_000_000;

    fn facts() -> Facts {
        Facts {
            now: NOW,
            cache: 1000,
            sites: 100,
            icons: 10,
            logs: 5,
            history: vec![visit("https://a.com/", NOW, 10), visit("https://b.com/", 0, 10)],
            sessions: vec![Weight { time: NOW, bytes: 4 }],
            files: vec![file(1, NOW, 70), file(2, 0, 80)],
            cookie_sites: vec![CookieSite { site: "a.com".into(), n: 4 }],
            tabs: Tabs { all: 3, loose: 2, memory: 50, frees: 40 },
            panels: vec![Panel { id: "x".into(), name: "X".into(), memory: 1 }],
            ..Facts::default()
        }
    }

    fn everything(overview: &Overview, period: Period) -> Choice {
        let mut choice = Choice::default();
        choice.use_preset(Preset::Everything, overview);
        choice.period = period;
        choice
    }

    #[test]
    fn everything_is_ordered_in_a_safe_order() {
        let overview = Overview::new(facts());
        let orders = overview.plan(&everything(&overview, Period::Hour), &overview).unwrap();
        let since = Some(NOW - 3600);
        assert_eq!(
            orders,
            [
                Order::RemoveDownloads(vec![file(1, NOW, 70)]),
                Order::CloseTabs,
                Order::RemovePanels(vec!["x".into()]),
                Order::ForgetSites { cookies: true, storage: true, scope: Scope::Only(BTreeSet::from(["a.com".into()])) },
                Order::ForgetSessions { since },
                Order::ForgetHistory { since },
                Order::ForgetList { since },
                Order::ForgetIcons,
                Order::EmptyCache,
                Order::DeleteLogs,
            ]
        );
    }

    #[test]
    fn changed_downloads_stop_the_whole_cleaning() {
        let overview = Overview::new(facts());
        let choice = everything(&overview, Period::All);
        let mut now = facts();
        now.files.pop();
        assert_eq!(overview.plan(&choice, &Overview::new(now)), Err(Changed));
        let mut later = facts();
        later.files.push(file(3, NOW, 1));
        let mut light = Choice::default();
        assert_eq!(overview.plan(&light, &Overview::new(later.clone())).unwrap(), [Order::ForgetIcons, Order::EmptyCache]);
        light.pick(Kind::Files, true, &overview);
        let none = Overview::new(Facts { files: Vec::new(), ..facts() });
        let orders = none.plan(&light, &Overview::new(later)).unwrap();
        assert!(!orders.iter().any(|order| matches!(order, Order::RemoveDownloads(_))));
    }

    #[test]
    fn a_site_kept_a_moment_ago_is_already_safe() {
        let overview = Overview::new(facts());
        let mut choice = Choice::default();
        choice.pick(Kind::Cookies, true, &overview);
        choice.pick(Kind::Cache, false, &overview);
        choice.pick(Kind::Icons, false, &overview);
        let fresh = Overview::new(Facts { kept: vec!["a.com".into()], ..facts() });
        let orders = overview.plan(&choice, &fresh).unwrap();
        let [Order::ForgetSites { cookies: true, storage: false, scope }] = orders.as_slice() else { panic!("{orders:?}") };
        assert!(!scope.takes("www.a.com") && scope.takes("b.com"));
        choice.period = Period::Hour;
        assert!(overview.plan(&choice, &fresh).unwrap().is_empty());
        assert_eq!(Order::forget_site("odin://start"), None);
        let Some(Order::ForgetSites { scope, .. }) = Order::forget_site("a.com") else { panic!() };
        assert!(scope.takes("x.a.com") && !scope.takes("b.com"));
    }

    #[test]
    fn the_report_says_what_really_went() {
        let before = Overview::new(facts());
        let orders = before.plan(&everything(&before, Period::All), &before).unwrap();
        let after = Overview::new(Facts { cache: 200, sites: 300, now: NOW, tabs: Tabs { all: 1, memory: 20, ..Tabs::default() }, ..Facts::default() });
        let removed = Removed { gone: vec![file(1, NOW, 70)], failed: 1 };
        let report = Report::new(&orders, &removed, &before, &after);
        assert_eq!(report.freed, 800 + 20 + 4 + 5 + 10);
        assert_eq!(report.title(), Text::sized("Freed {size}", 839));
        let line = |kind| report.lines.iter().find(|line| line.kind == kind).unwrap();
        assert_eq!(line(Kind::Cookies).parts, [Text::Count(4, "{n} cookie deleted", "{n} cookies deleted").into()]);
        assert_eq!(line(Kind::Sites).parts, [Text::Plain("Cleaned").into()]);
        assert_eq!(line(Kind::Cache).parts, [Value::Bytes(800)]);
        assert_eq!(line(Kind::Files).parts[1], Value::Bytes(70));
        assert!(line(Kind::Files).failed.is_some());
        assert_eq!(line(Kind::Tabs).parts.len(), 2);
        assert_eq!(Report::new(&[], &Removed::default(), &before, &after).title(), Text::Plain("Done"));
    }
}
