use crate::kind::Period;
use crate::plan::Order;
use crate::sites::Scope;
use crate::text::{Text, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickPart {
    History,
    Cookies,
    Cache,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickBox {
    pub part: QuickPart,
    pub name: &'static str,
    pub note: &'static str,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quick {
    private: bool,
    pub period: Period,
    history: bool,
    cookies: bool,
    cache: bool,
    list: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleared {
    pub pages: Option<u64>,
    pub cookies: Option<u64>,
    pub cache: Option<u64>,
    pub list: Option<u64>,
}

impl QuickPart {
    const ALL: [Self; 4] = [Self::History, Self::Cookies, Self::Cache, Self::List];

    pub fn name(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Cookies => "Cookies and site data",
            Self::Cache => "Cached files",
            Self::List => "List of downloads",
        }
    }
}

impl Quick {
    pub fn new(private: bool) -> Self {
        Self { private, period: if private { Period::All } else { Period::Hour }, history: !private, cookies: private, cache: true, list: private }
    }

    pub fn title(&self) -> &'static str {
        if self.private { "Clear private data" } else { "Clear history" }
    }

    pub fn intro(&self) -> Option<&'static str> {
        self.private.then_some("Only what private windows hold. Your normal windows are not touched.")
    }

    pub fn has(&self, part: QuickPart) -> bool {
        match part {
            QuickPart::History => self.history && !self.private,
            QuickPart::Cookies => self.cookies,
            QuickPart::Cache => self.cache,
            QuickPart::List => self.list,
        }
    }

    pub fn pick(&mut self, part: QuickPart, on: bool) {
        match part {
            QuickPart::History => self.history = on,
            QuickPart::Cookies => self.cookies = on,
            QuickPart::Cache => self.cache = on,
            QuickPart::List => self.list = on,
        }
    }

    fn note(&self, part: QuickPart, remembers_history: bool) -> &'static str {
        match part {
            QuickPart::History => "Pages, closed tabs and earlier sessions",
            QuickPart::Cookies if self.private => "Of private windows only",
            QuickPart::Cookies if self.period == Period::All => "Signs you out of sites, except those you keep",
            QuickPart::Cookies if remembers_history => "Of the sites you visited in this period",
            QuickPart::Cookies => "Only of open sites, because history is off",
            QuickPart::Cache => "Always cleaned whole",
            QuickPart::List => "The files themselves stay",
        }
    }

    pub fn boxes(&self, remembers_history: bool) -> Vec<QuickBox> {
        let shown = QuickPart::ALL.into_iter().filter(|part| !self.private || *part != QuickPart::History);
        shown.map(|part| QuickBox { part, name: part.name(), note: self.note(part, remembers_history), on: self.has(part) }).collect()
    }

    pub fn is_ready(&self) -> bool {
        QuickPart::ALL.into_iter().any(|part| self.has(part))
    }

    pub fn orders(&self, now: i64, scope: impl FnOnce(Option<i64>) -> Scope) -> Vec<Order> {
        let since = if self.private { None } else { self.period.since(now) };
        let mut orders = Vec::new();
        if self.has(QuickPart::Cookies) {
            let scope = if self.private { Scope::All } else { scope(since) };
            if !scope.is_empty() {
                orders.push(Order::ForgetSites { cookies: true, storage: true, scope });
            }
        }
        if self.has(QuickPart::Cache) {
            orders.push(Order::EmptyCache);
        }
        if self.has(QuickPart::History) {
            orders.extend([Order::ForgetHistory { since }, Order::ForgetSessions { since }]);
        }
        if self.has(QuickPart::List) {
            orders.push(Order::ForgetList { since });
        }
        orders
    }
}

impl Cleared {
    pub fn text(&self) -> Text {
        let parts = [
            self.pages.map(|n| Text::Count(n, "{n} page", "{n} pages")),
            self.cookies.map(|n| Text::Count(n, "{n} cookie", "{n} cookies")),
            self.cache.map(|bytes| Text::sized("{size} of cached files", bytes)),
            self.list.map(|n| Text::Count(n, "{n} entry of the list", "{n} entries of the list")),
        ];
        Text::Filled("Cleared: {what}.", vec![("what", Value::List(parts.into_iter().flatten().map(Value::from).collect()))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_window_starts_with_the_last_hour() {
        let mut quick = Quick::new(false);
        let since = Some(6_400);
        let orders = quick.orders(10_000, |_| panic!("cookies were not chosen"));
        assert_eq!(orders, [Order::EmptyCache, Order::ForgetHistory { since }, Order::ForgetSessions { since }]);
        quick.pick(QuickPart::Cookies, true);
        assert_eq!(quick.boxes(false)[1].note, "Only of open sites, because history is off");
        assert_eq!(quick.orders(10_000, |start| Scope::new(start, &[], [])).len(), 3);
        let scope = |start| Scope::new(start, &["kept.com".into()], [("https://kept.com/", 10_000), ("https://a.com/", 10_000)]);
        let orders = quick.orders(10_000, scope);
        let Order::ForgetSites { cookies: true, storage: true, scope } = &orders[0] else { panic!("{orders:?}") };
        assert!(scope.takes("a.com") && !scope.takes("kept.com"));
    }

    #[test]
    fn a_private_window_has_no_history_and_no_period() {
        let mut quick = Quick::new(true);
        quick.pick(QuickPart::History, true);
        quick.period = Period::Hour;
        assert_eq!(quick.boxes(true).len(), 3);
        let orders = quick.orders(10_000, |_| panic!("the kept sites belong to normal windows"));
        assert_eq!(orders, [Order::ForgetSites { cookies: true, storage: true, scope: Scope::All }, Order::EmptyCache, Order::ForgetList { since: None }]);
        for part in QuickPart::ALL {
            quick.pick(part, false);
        }
        assert!(!quick.is_ready() && quick.orders(0, |_| Scope::All).is_empty());
    }

    #[test]
    fn the_result_names_only_what_was_chosen() {
        let cleared = Cleared { pages: Some(1), cache: Some(5), ..Cleared::default() };
        let Text::Filled(_, values) = cleared.text() else { panic!() };
        let Value::List(parts) = &values[0].1 else { panic!() };
        assert_eq!(parts.len(), 2);
    }
}
