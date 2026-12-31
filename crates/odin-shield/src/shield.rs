use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::address::{https_version, site_of, strip_tracking};
use crate::basic::BASIC;
use crate::cosmetics::{Cosmetics, Names, style_script};
use crate::rules::{Lists, Rules};

const LOOP: Duration = Duration::from_secs(5);
const MOST_UPGRADES: u32 = 3;
const MOST_HOSTS: usize = 1000;
const MOST_KNOWN: usize = 20_000;
const REMEMBER_UPGRADES: Duration = Duration::from_secs(600);
const PRIVACY_SIGNALS: &[(&str, &str)] = &[("Sec-GPC", "1"), ("DNT", "1")];
const LOADING: &str = "Block lists are loading.";
const FAILED: &str = "Block lists could not be downloaded. Only the best-known ads and trackers are blocked right now.";

pub const TEXTS: &[&str] = &[LOADING, FAILED];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub block_third_party_cookies: bool,
    pub https_upgrade: bool,
    pub strip_tracking: bool,
    pub hide_cookie_banners: bool,
    pub send_gpc: bool,
    pub exceptions: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: true,
            block_third_party_cookies: true,
            https_upgrade: true,
            strip_tracking: true,
            hide_cookie_banners: true,
            send_gpc: true,
            exceptions: Vec::new(),
        }
    }
}

impl Settings {
    pub fn lists(&self) -> Lists {
        if self.hide_cookie_banners { Lists::AdsAndCookieBanners } else { Lists::Ads }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    Failed,
}

impl Status {
    pub fn text(self) -> Option<&'static str> {
        match self {
            Self::Loading => Some(LOADING),
            Self::Ready => None,
            Self::Failed => Some(FAILED),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    Frame,
    Script,
    Style,
    Image,
    Font,
    Media,
    Object,
    Fetch,
    Ping,
    WebSocket,
    CspReport,
    Other,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Page => "main_frame",
            Self::Frame => "sub_frame",
            Self::Script => "script",
            Self::Style => "stylesheet",
            Self::Image => "image",
            Self::Font => "font",
            Self::Media => "media",
            Self::Object => "object",
            Self::Fetch => "xmlhttprequest",
            Self::Ping => "ping",
            Self::WebSocket => "websocket",
            Self::CspReport => "csp_report",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub url: &'a str,
    pub page: &'a str,
    pub referrer: Option<&'a str>,
    pub kind: Kind,
    pub method: &'a str,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Block,
    Redirect(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestHeaders {
    pub add: &'static [(&'static str, &'static str)],
    pub strip_cookie: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub count: u64,
    pub hosts: Vec<(String, u64)>,
}

#[derive(Default)]
struct Blocked {
    count: u64,
    hosts: HashMap<String, u64>,
    known: HashSet<u64>,
}

struct Upgrade {
    count: u32,
    time: Instant,
}

pub struct Shield {
    settings: Settings,
    rules: Option<Rules>,
    status: Status,
    tabs: HashMap<u64, Blocked>,
    total: u64,
    private_choices: HashMap<String, bool>,
    http_allowed: HashSet<String>,
    upgraded: HashMap<String, Upgrade>,
}

fn is_web(url: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| url.starts_with(scheme))
}

fn is_network(url: &str) -> bool {
    is_web(url) || ["ws://", "wss://"].iter().any(|scheme| url.starts_with(scheme))
}

fn host_of(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

impl Request<'_> {
    fn page(&self) -> &str {
        if self.kind == Kind::Page || self.page.is_empty() { self.url } else { self.page }
    }

    fn is_third_party(&self) -> bool {
        self.kind != Kind::Page && is_web(self.page()) && site_of(self.page()) != site_of(self.url)
    }

    fn for_engine(&self) -> Option<adblock::request::Request> {
        let source = self.referrer.filter(|referrer| is_web(referrer)).unwrap_or(self.page());
        adblock::request::Request::new(self.url, source, self.kind.name(), self.method).ok()
    }
}

impl Default for Shield {
    fn default() -> Self {
        Self::new(Settings::default(), 0)
    }
}

impl Shield {
    pub fn new(settings: Settings, blocked_so_far: u64) -> Self {
        Self {
            settings,
            rules: None,
            status: Status::Loading,
            tabs: HashMap::new(),
            total: blocked_so_far,
            private_choices: HashMap::new(),
            http_allowed: HashSet::new(),
            upgraded: HashMap::new(),
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn use_rules(&mut self, rules: Rules) {
        self.rules = Some(rules);
        self.status = Status::Ready;
    }

    pub fn use_basic_rules(&mut self) {
        if self.status != Status::Ready {
            self.rules = Some(Rules::from_text(BASIC));
        }
    }

    pub fn lists_failed(&mut self) {
        if self.status != Status::Ready {
            self.status = Status::Failed;
        }
    }

    fn is_excepted(&self, site: &str, private: bool) -> bool {
        let choice = private.then(|| self.private_choices.get(site).copied()).flatten();
        choice.unwrap_or_else(|| self.settings.exceptions.iter().any(|exception| exception == site))
    }

    pub fn is_active_for(&self, page: &str, private: bool) -> bool {
        self.settings.on && !self.is_excepted(&site_of(page), private)
    }

    pub fn toggle_site(&mut self, page: &str, private: bool) {
        let site = site_of(page);
        if site.is_empty() {
            return;
        }
        let excepted = self.is_excepted(&site, private);
        if private {
            self.private_choices.insert(site, !excepted);
        } else if excepted {
            self.settings.exceptions.retain(|exception| *exception != site);
        } else {
            self.settings.exceptions.push(site);
        }
    }

    pub fn exceptions_for(&self, private: bool) -> Vec<String> {
        let own = self.settings.exceptions.iter().filter(|site| self.is_excepted(site, private));
        let chosen = self.private_choices.iter().filter(|(site, excepted)| private && **excepted && !self.settings.exceptions.contains(site));
        own.chain(chosen.map(|(site, _)| site)).cloned().collect()
    }

    pub fn forget_private_choices(&mut self) {
        self.private_choices.clear();
    }

    pub fn count_from(&mut self, total: u64) {
        self.total = total;
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn blocked_in(&self, tab: u64) -> u64 {
        self.tabs.get(&tab).map_or(0, |blocked| blocked.count)
    }

    pub fn report(&self, tab: u64) -> Report {
        let Some(blocked) = self.tabs.get(&tab) else {
            return Report::default();
        };
        let mut hosts: Vec<_> = blocked.hosts.iter().map(|(host, count)| (host.clone(), *count)).collect();
        hosts.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Report { count: blocked.count, hosts }
    }

    pub fn reset_tab(&mut self, tab: u64) {
        self.tabs.remove(&tab);
    }

    pub fn keep_tabs(&mut self, stays: impl Fn(u64) -> bool) {
        self.tabs.retain(|tab, _| stays(*tab));
    }

    pub fn count(&mut self, tab: Option<u64>, url: &str) {
        let Some(tab) = tab else {
            self.total += 1;
            return;
        };
        let blocked = self.tabs.entry(tab).or_default();
        if blocked.known.len() < MOST_KNOWN && !blocked.known.insert(seahash::hash(url.as_bytes())) {
            return;
        }
        self.total += 1;
        blocked.count += 1;
        let host = site_of(url);
        if blocked.hosts.len() < MOST_HOSTS || blocked.hosts.contains_key(&host) {
            *blocked.hosts.entry(host).or_default() += 1;
        }
    }

    pub fn check(&mut self, tab: Option<u64>, request: &Request) -> Decision {
        let decision = self.judge(request);
        if request.kind != Kind::Page && decision != Decision::Allow {
            self.count(tab, request.url);
        }
        decision
    }

    pub fn judge(&mut self, request: &Request) -> Decision {
        if !is_network(request.url) || !self.is_active_for(request.page(), request.private) {
            return Decision::Allow;
        }
        if request.kind == Kind::Page {
            return self.better_address(request, Instant::now()).map_or(Decision::Allow, Decision::Redirect);
        }
        let Some((rules, asked)) = self.rules.as_ref().zip(request.for_engine()) else {
            return Decision::Allow;
        };
        let result = rules.engine.check_network_request(&asked);
        if !result.should_block() {
            return Decision::Allow;
        }
        result.redirect.map_or(Decision::Block, Decision::Redirect)
    }

    fn better_address(&mut self, request: &Request, now: Instant) -> Option<String> {
        if !request.method.eq_ignore_ascii_case("GET") {
            return None;
        }
        let stripped = self.settings.strip_tracking.then(|| strip_tracking(request.url)).flatten();
        let secure = self.settings.https_upgrade.then(|| self.upgrade(stripped.as_deref().unwrap_or(request.url), now)).flatten();
        secure.or(stripped)
    }

    fn upgrade(&mut self, url: &str, now: Instant) -> Option<String> {
        let secure = https_version(url)?;
        let host = host_of(&secure)?;
        if self.http_allowed.contains(&host) {
            return None;
        }
        let last = self.upgraded.get(&host).filter(|last| now.duration_since(last.time) < LOOP);
        let count = last.map_or(1, |last| last.count + 1);
        if count > MOST_UPGRADES {
            self.upgraded.remove(&host);
            self.http_allowed.insert(host);
            return None;
        }
        if self.upgraded.len() >= MOST_HOSTS {
            self.upgraded.retain(|_, upgrade| now.duration_since(upgrade.time) < REMEMBER_UPGRADES);
        }
        self.upgraded.insert(host, Upgrade { count, time: now });
        Some(secure)
    }

    pub fn note_upgrade(&mut self, url: &str) {
        if let Some(host) = host_of(url) {
            self.upgraded.insert(host, Upgrade { count: 1, time: Instant::now() });
        }
    }

    pub fn allow_plain(&mut self, hosts: impl IntoIterator<Item = String>) {
        self.http_allowed.extend(hosts);
    }

    pub fn plain_hosts(&self) -> Vec<String> {
        self.http_allowed.iter().cloned().collect()
    }

    pub fn was_upgraded(&self, url: &str) -> bool {
        url.starts_with("https://") && host_of(url).is_some_and(|host| self.upgraded.contains_key(&host))
    }

    pub fn open_without_encryption(&mut self, url: &str) -> Option<String> {
        if !self.was_upgraded(url) {
            return None;
        }
        let mut plain = Url::parse(url).ok()?;
        plain.set_scheme("http").ok()?;
        self.http_allowed.insert(plain.host_str()?.to_owned());
        Some(plain.into())
    }

    pub fn request_headers(&self, request: &Request) -> RequestHeaders {
        if !is_network(request.url) || !self.is_active_for(request.page(), request.private) {
            return RequestHeaders::default();
        }
        RequestHeaders {
            add: if self.settings.send_gpc { PRIVACY_SIGNALS } else { &[] },
            strip_cookie: self.settings.block_third_party_cookies && request.is_third_party(),
        }
    }

    pub fn cosmetics(&self, url: &str, page: &str, private: bool) -> Cosmetics {
        let rules = self.rules.as_ref().filter(|_| is_web(url) && self.is_active_for(page, private));
        rules.zip(Url::parse(url).ok()).map(|(rules, url)| rules.cosmetics(&url)).unwrap_or_default()
    }

    pub fn script_for(&self, url: &str, private: bool) -> String {
        if !is_web(url) || !self.is_active_for(url, private) {
            return String::new();
        }
        let found = self.cosmetics(url, url, private);
        let host = serde_json::Value::from(host_of(url).unwrap_or_default());
        let mut script = String::new();
        if self.settings.send_gpc {
            script += "Object.defineProperty(Navigator.prototype,'globalPrivacyControl',{get:()=>true,configurable:true,enumerable:true});\n";
        }
        if !found.css.is_empty() {
            script += &format!("if(location.hostname==={host}){}\n", style_script(&found.css));
        }
        script + &found.script
    }

    pub fn css_for_names(&self, cosmetics: &Cosmetics, names: &Names) -> String {
        self.rules.as_ref().map(|rules| rules.css_for_names(cosmetics, names)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://www.page.example/article";

    fn shield(rules: &str) -> Shield {
        let mut shield = Shield::new(Settings::default(), 0);
        shield.use_rules(Rules::from_text(rules));
        shield
    }

    fn asked(url: &str, kind: Kind) -> Request<'_> {
        Request { url, page: PAGE, referrer: None, kind, method: "GET", private: false }
    }

    fn opened(url: &str) -> Request<'_> {
        Request { page: "", ..asked(url, Kind::Page) }
    }

    #[test]
    fn requests_are_blocked_and_counted() {
        let mut shield = shield("||ads.example^$third-party\n/banner-ad.js\n@@||ads.example/fine.js\n||page.example/own$image");
        assert_eq!(shield.check(Some(1), &asked("https://cdn.ads.example/a.js", Kind::Script)), Decision::Block);
        assert_eq!(shield.check(Some(1), &asked("wss://ads.example/live", Kind::WebSocket)), Decision::Block);
        assert_eq!(shield.check(Some(1), &asked("https://other.example/banner-ad.js", Kind::Script)), Decision::Block);
        assert_eq!(shield.check(None, &asked("https://ads.example/b", Kind::Fetch)), Decision::Block);
        assert_eq!(shield.check(Some(1), &asked("https://ads.example/fine.js", Kind::Script)), Decision::Allow);
        assert_eq!(shield.check(Some(1), &asked("https://www.page.example/own", Kind::Script)), Decision::Allow);
        assert_eq!(shield.check(Some(1), &asked("https://www.page.example/own", Kind::Image)), Decision::Block);
        let first_party = Request { referrer: Some("https://ads.example/frame"), ..asked("https://ads.example/a.js", Kind::Script) };
        assert_eq!(shield.check(Some(1), &first_party), Decision::Allow);
        assert_eq!(shield.check(Some(1), &opened("https://ads.example/")), Decision::Allow, "a page the user opens is never blocked");
        let report = shield.report(1);
        assert_eq!((report.count, shield.blocked_in(1), shield.total()), (4, 4, 5));
        assert_eq!(report.hosts, [("ads.example".to_owned(), 2), ("other.example".to_owned(), 1), ("page.example".to_owned(), 1)]);
        shield.check(Some(1), &asked("https://cdn.ads.example/a.js", Kind::Script));
        assert_eq!((shield.blocked_in(1), shield.total()), (4, 5), "engines ask again for what they could not load ahead");
        shield.reset_tab(1);
        assert_eq!((shield.report(1), shield.total()), (Report::default(), 5));
    }

    #[test]
    fn rules_and_shield_can_be_handed_to_another_thread() {
        let rules = std::thread::spawn(|| Rules::from_text("||ads.example^")).join().unwrap();
        let mut shield = Shield::new(Settings::default(), 0);
        shield.use_rules(rules);
        let blocked = std::thread::spawn(move || shield.check(None, &asked("https://ads.example/", Kind::Image))).join().unwrap();
        assert_eq!(blocked, Decision::Block);
    }

    #[test]
    fn a_blocked_script_can_be_replaced() {
        let mut shield = shield("");
        let mut rules = Rules::from_text("||ads.example/a.js$script,redirect=noopjs");
        let noop = r#"[{"name":"noop.js","aliases":["noopjs"],"kind":{"mime":"application/javascript"},"content":"KGZ1bmN0aW9uKCl7fSkoKTs="}]"#;
        rules.engine.use_resources(crate::rules::readable_resources(noop.as_bytes()));
        shield.use_rules(rules);
        let decision = shield.check(Some(1), &asked("https://ads.example/a.js", Kind::Script));
        assert_eq!(decision, Decision::Redirect("data:application/javascript;base64,KGZ1bmN0aW9uKCl7fSkoKTs=".into()));
        assert_eq!(shield.blocked_in(1), 1);
    }

    #[test]
    fn a_page_gets_its_script_only_while_protected() {
        let mut shield = shield("page.example##.promo");
        let script = shield.script_for(PAGE, false);
        assert!(script.contains("globalPrivacyControl") && script.contains(".promo{display:none!important}") && script.contains("\"www.page.example\""));
        assert!(!shield.script_for("https://other.example/", false).contains("promo"));
        shield.toggle_site(PAGE, false);
        assert_eq!(shield.script_for(PAGE, false), "");
    }

    #[test]
    fn protection_is_turned_off_for_one_site() {
        let mut shield = shield("||ads.example^");
        let ad = asked("https://ads.example/a", Kind::Image);
        let private = Request { private: true, ..ad };
        shield.toggle_site("https://news.page.example/", true);
        assert!(shield.settings().exceptions.is_empty(), "a private window leaves no trace");
        assert_eq!((shield.exceptions_for(true), shield.exceptions_for(false)), (vec!["page.example".to_owned()], Vec::new()));
        assert_eq!((shield.check(None, &private), shield.check(None, &ad)), (Decision::Allow, Decision::Block));
        shield.forget_private_choices();
        assert_eq!(shield.check(None, &private), Decision::Block);

        shield.toggle_site(PAGE, false);
        assert_eq!(shield.settings().exceptions, ["page.example"]);
        assert_eq!((shield.check(None, &private), shield.check(None, &ad)), (Decision::Allow, Decision::Allow));
        assert_eq!(shield.request_headers(&ad), RequestHeaders::default());
        shield.toggle_site(PAGE, true);
        assert_eq!((shield.check(None, &private), shield.check(None, &ad)), (Decision::Block, Decision::Allow));
        shield.toggle_site(PAGE, false);
        assert!(shield.settings().exceptions.is_empty());

        shield.toggle_site("about:blank", false);
        assert!(shield.settings().exceptions.is_empty());
        shield.set_settings(Settings { on: false, ..Settings::default() });
        assert_eq!(shield.check(None, &ad), Decision::Allow);
        assert_eq!(shield.check(None, &opened("http://example.com/")), Decision::Allow);
    }

    #[test]
    fn opened_addresses_are_cleaned_and_encrypted() {
        let mut shield = Shield::new(Settings::default(), 0);
        let mut go = |url: &str| shield.check(Some(1), &opened(url));
        assert_eq!(go("http://a.example/?utm_source=x&b=1"), Decision::Redirect("https://a.example/?b=1".into()));
        assert_eq!(go("https://a.example/?fbclid=x"), Decision::Redirect("https://a.example/".into()));
        assert_eq!(go("https://a.example/"), Decision::Allow);
        assert_eq!(go("http://localhost/"), Decision::Allow);
        assert_eq!(go("odin://start/"), Decision::Allow);
        assert_eq!(shield.check(None, &Request { method: "POST", ..opened("http://a.example/") }), Decision::Allow);
        assert_eq!(shield.total(), 0);
        shield.set_settings(Settings { https_upgrade: false, strip_tracking: false, ..Settings::default() });
        assert_eq!(shield.check(None, &opened("http://a.example/?utm_source=x")), Decision::Allow);
    }

    #[test]
    fn a_site_that_goes_back_to_http_does_not_loop() {
        let mut shield = Shield::new(Settings::default(), 0);
        let request = opened("http://old.example/a");
        let start = Instant::now();
        for second in 0..3 {
            assert!(shield.better_address(&request, start + Duration::from_secs(second)).is_some());
        }
        assert!(shield.was_upgraded("https://old.example/a"));
        assert_eq!(shield.better_address(&request, start + Duration::from_secs(3)), None);
        assert_eq!(shield.better_address(&request, start + Duration::from_secs(3000)), None);

        let calm = opened("http://calm.example/");
        for minute in 0..10 {
            assert!(shield.better_address(&calm, start + Duration::from_secs(minute * 60)).is_some());
        }
    }

    #[test]
    fn the_user_can_open_a_site_without_encryption() {
        let mut shield = Shield::new(Settings::default(), 0);
        assert_eq!(shield.open_without_encryption("https://plain.example/a"), None, "only after Odin asked for encryption");
        assert_ne!(shield.check(None, &opened("http://plain.example/a")), Decision::Allow);
        assert_eq!(shield.open_without_encryption("https://plain.example/a").as_deref(), Some("http://plain.example/a"));
        assert_eq!(shield.check(None, &opened("http://plain.example/a")), Decision::Allow);
        assert_ne!(shield.check(None, &opened("http://other.example/")), Decision::Allow);
    }

    #[test]
    fn headers_keep_third_parties_out() {
        let mut shield = shield("");
        let other = asked("https://cdn.example/a", Kind::Image);
        let own = asked("https://static.page.example/a", Kind::Image);
        assert_eq!(shield.request_headers(&other), RequestHeaders { add: PRIVACY_SIGNALS, strip_cookie: true });
        assert_eq!(shield.request_headers(&own), RequestHeaders { add: PRIVACY_SIGNALS, strip_cookie: false });
        assert!(!shield.request_headers(&opened("https://cdn.example/")).strip_cookie);
        shield.set_settings(Settings { block_third_party_cookies: false, send_gpc: false, ..Settings::default() });
        assert_eq!(shield.request_headers(&other), RequestHeaders::default());
    }

    #[test]
    fn the_state_of_the_lists_is_told() {
        let mut shield = Shield::new(Settings::default(), 7);
        assert_eq!((shield.status(), shield.total()), (Status::Loading, 7));
        assert_eq!(shield.check(None, &asked("https://ads.example/", Kind::Image)), Decision::Allow);
        shield.use_basic_rules();
        assert_eq!(shield.check(None, &asked("https://ads.doubleclick.net/", Kind::Image)), Decision::Block);
        shield.lists_failed();
        assert_eq!(shield.status().text(), Some(FAILED));
        shield.use_rules(Rules::from_text(""));
        shield.lists_failed();
        assert_eq!((shield.status(), shield.status().text()), (Status::Ready, None));
    }

    #[test]
    fn settings_survive_strange_input() {
        let settings: Settings = serde_json::from_str(r#"{"send_gpc":false,"later":[1]}"#).unwrap();
        assert_eq!(settings, Settings { send_gpc: false, ..Settings::default() });
        assert_eq!(settings.lists(), Lists::AdsAndCookieBanners);
        assert_eq!(Lists::from_name(settings.lists().name()), Some(settings.lists()));
        assert_eq!(Lists::from_name("../x"), None);
    }

    #[test]
    fn hostile_addresses_do_no_harm() {
        let mut shield = shield("||ads.example^\n/^https?:\\/\\/[a-z]{8,}\\.(com|net)\\/(?!x)/$script\n*$removeparam=x\n/(a+)+$/$image\n||*^\n@@");
        let long = format!("https://ads.example/{}", "a".repeat(2_000_000));
        let dots = format!("https://{}com/", "a.".repeat(5000));
        let urls = [
            "", ":", "https://", "https:///", "http://[", "http://[::1]:99999/", "https://%00/", "https://ads.example:0/?&&==&#", "https://кто.рф/я?ё=\u{202e}",
            "https://xn--/", "https://a..b/", "https://.", "https://\u{1f600}/\u{0}", "ws://", "data:,", "HTTPS://ADS.EXAMPLE/", long.as_str(), dots.as_str(),
        ];
        for url in urls {
            for kind in [Kind::Page, Kind::Frame, Kind::Script, Kind::Image, Kind::Other] {
                for page in ["", "https://", "about:blank", "https://я.рф/", url] {
                    let request = Request { url, page, referrer: Some(url), kind, method: "\u{0}", private: true };
                    shield.check(Some(u64::MAX), &request);
                    shield.request_headers(&request);
                    shield.cosmetics(url, page, true);
                }
            }
        }
    }
}
