use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use egui::{Align, Button, FontId, Frame, Id, Key, Label, Layout, Modal, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2};
use odin_cleaner::{
    Choice, Cleared, DownloadedFile, Facts, Folder, Folders, Kind, Limit, LimitOrder, Order, Overview, Period, Preset, Preview, Question, Quick, QuickPart, Removal,
    Removed, Report, Row, Schedule, Scope, Storage, Tabs, Text, Value, Visit, Watch, Weight,
};
use odin_control::process;
use odin_lang::{n, t, tf};
use odin_link::{Order as Wire, Size};
use odin_profile::Store;
use servo::{CookieSource, StorageType};
use url::Url;

use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::fonts;
use crate::keys::Command;
use crate::limits::is_ours;
use crate::saved::has_databases;
use crate::theme::{Look, blend};
use crate::view::{button, dialog, field, heading, line, quiet_button, section, switch};

const PATIENCE: Duration = Duration::from_secs(3);
const SETTLES: Duration = Duration::from_millis(1200);
const GOODBYE: Duration = Duration::from_secs(5);

const PARTS: [(Kind, &str); 23] = [
    (Kind::Cache, "chromium/ShaderCache"),
    (Kind::Cache, "chromium/GrShaderCache"),
    (Kind::Cache, "chromium/GraphiteDawnCache"),
    (Kind::Cache, "chromium/GPUPersistentCache"),
    (Kind::Cache, "chromium/Default/Cache"),
    (Kind::Cache, "chromium/Default/Code Cache"),
    (Kind::Cache, "chromium/Default/GPUCache"),
    (Kind::Cache, "chromium/Default/DawnGraphiteCache"),
    (Kind::Cache, "chromium/Default/DawnWebGPUCache"),
    (Kind::Cookies, "chromium/Default/Network/Cookies"),
    (Kind::Cookies, "chromium/Default/Network/Cookies-journal"),
    (Kind::Sites, "chromium/Default/Local Storage"),
    (Kind::Sites, "chromium/Default/Session Storage"),
    (Kind::Sites, "chromium/Default/IndexedDB"),
    (Kind::Sites, "chromium/Default/Service Worker"),
    (Kind::Sites, "chromium/Default/WebStorage"),
    (Kind::Sites, "chromium/Default/File System"),
    (Kind::Sites, "chromium/Default/blob_storage"),
    (Kind::Sites, "chromium/Default/Shared Dictionary"),
    (Kind::Cookies, "gungnir/cookie_jar.json"),
    (Kind::Sites, "gungnir/localstorage.json"),
    (Kind::Sites, "gungnir/webstorage"),
    (Kind::Sites, "gungnir/clientstorage"),
];

pub struct Found {
    facts: Facts,
    overview: Overview,
    domains: Vec<String>,
}

type Then = Box<dyn FnOnce(&mut Browser, Found)>;
type Done = Box<dyn FnOnce(&mut Browser, Removed)>;

struct Asked {
    until: Instant,
    at_rest: bool,
    domains: Option<Vec<String>>,
    memory: Option<Vec<(u64, u32, u64)>>,
    own: Option<Vec<String>>,
}

enum Work {
    Files(Vec<DownloadedFile>, Removal),
    Sweep(Order),
    History(Option<i64>),
    Pages(Vec<String>),
}

enum Yes {
    Clean,
    Limit(Storage),
}

#[derive(Default)]
struct Amount {
    text: String,
    in_gigabytes: bool,
    of: Option<u32>,
}

#[derive(Default)]
pub struct State {
    schedule: Schedule,
    storage: Storage,
    engine_cache: Option<Option<u64>>,
    pub databases: Vec<Scope>,
    quick: Option<Quick>,
    quick_fresh: bool,
    quick_busy: bool,
    surveys: VecDeque<(bool, Then)>,
    surveying: bool,
    asked: Option<Asked>,
    working: Option<Done>,
    delayed: Vec<(Instant, Box<dyn FnOnce(&mut Browser)>)>,
    found: Option<Found>,
    measured_for: Option<u64>,
    choice: Choice,
    busy: bool,
    report: Option<Report>,
    partly: bool,
    said: Option<&'static str>,
    asking: Option<(Question, Yes)>,
    search: String,
    all_sites: bool,
    keep: String,
    keep_failed: bool,
    amounts: [Amount; 3],
    places: HashMap<String, [f32; 2]>,
}

pub fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    let text = if places > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    if matches!(odin_lang::language(), "en" | "ja" | "ko" | "zh") { text.to_owned() } else { text.replace('.', ",") }
}

pub fn size_text(bytes: u64) -> String {
    let (value, places, unit) = odin_cleaner::size_parts(bytes);
    format!("{} {}", decimal(value, places), t(unit))
}

fn show(value: &Value) -> String {
    match value {
        Value::Bytes(bytes) => size_text(*bytes),
        Value::Name(name) => name.clone(),
        Value::Text(text) => say(text),
        Value::List(list) => list.iter().map(show).collect::<Vec<_>>().join(", "),
    }
}

fn say(text: &Text) -> String {
    match text {
        Text::Plain(key) => t(key).into(),
        Text::Count(count, one, many) => n(*count, one, many),
        Text::Filled(key, values) => {
            let values: Vec<(&str, String)> = values.iter().map(|(name, value)| (*name, show(value))).collect();
            tf(key, &values.iter().map(|(name, value)| (*name, value.as_str())).collect::<Vec<_>>())
        }
    }
}

fn say_all(texts: &[Text]) -> String {
    texts.iter().map(say).collect::<Vec<_>>().join(" ")
}

fn icon_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Cache => "zap",
        Kind::Sites => "database",
        Kind::Cookies => "cookie",
        Kind::History => "history",
        Kind::List => "rows-3",
        Kind::Files => "folder",
        Kind::Icons => "image",
        Kind::Sessions => "archive",
        Kind::Logs => "heart-pulse",
        Kind::Tabs => "app-window",
        Kind::Panels => "panel-left",
    }
}

fn seconds() -> i64 {
    (odin_keep::now() / 1000) as i64
}

fn weight(time: u64, thing: &impl serde::Serialize) -> Weight {
    Weight { time: (time / 1000) as i64, bytes: serde_json::to_string(thing).map_or(0, |text| text.len() as u64) }
}

fn is_since(time: u64, since: Option<i64>) -> bool {
    since.is_none_or(|since| (time / 1000) as i64 >= since)
}

fn amount_of(text: &str, in_gigabytes: bool) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value >= 0.0 && value.is_finite()).then_some(if in_gigabytes { value * 1024.0 } else { value })
}

fn origins<'a>(hosts: impl Iterator<Item = &'a str>, urls: impl Iterator<Item = &'a str>, scope: &Scope) -> Vec<String> {
    let known = hosts.map(|host| format!("https://{}", host.trim_start_matches('.')));
    let visited = urls.filter_map(|url| Url::parse(url).ok()).filter(|url| matches!(url.scheme(), "http" | "https")).map(|url| url.origin().ascii_serialization());
    let all: BTreeSet<String> = known.chain(visited).collect();
    all.into_iter().filter(|origin| scope.takes(origin)).collect()
}

fn memory_of(tabs: &[(u64, u32, u64)], ours: impl Fn(u64) -> bool) -> u64 {
    let foreign: HashSet<u32> = tabs.iter().filter(|(id, _, _)| !ours(*id)).map(|(_, pid, _)| *pid).collect();
    let own: HashMap<u32, u64> = tabs.iter().filter(|(_, pid, _)| !foreign.contains(pid)).map(|(_, pid, bytes)| (*pid, *bytes)).collect();
    own.values().sum()
}

fn wait_for_chromium() {
    let until = Instant::now() + GOODBYE;
    let program = crate::chromium::program();
    let runs = || process::family(std::process::id(), is_ours).into_iter().any(|pid| process::file_of(pid).is_some_and(|file| file == program));
    while runs() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn segments<T: Copy + PartialEq>(ui: &mut Ui, choices: &[(T, &'static str)], chosen: Option<T>, mut placed: impl FnMut(usize, Rect)) -> Option<T> {
    let mut picked = None;
    for (at, (value, name)) in choices.iter().enumerate() {
        let choice = ui.add(Button::new(t(name)).selected(Some(*value) == chosen).min_size(vec2(0.0, 32.0)));
        placed(at, choice.rect);
        if choice.clicked() {
            picked = Some(*value);
        }
    }
    picked
}

fn note(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(Label::new(RichText::new(text).size(12.5).color(look.quiet)).wrap());
}

fn strong_button(ui: &mut Ui, look: &Look, text: &str, enabled: bool) -> Response {
    ui.add_enabled(enabled, Button::new(RichText::new(text).color(look.on_accent)).fill(look.accent).min_size(vec2(0.0, 34.0)))
}

fn kind_row(ui: &mut Ui, look: &Look, row: &Row) -> Response {
    let width = ui.available_width();
    let amount = row.amount.as_ref().map(show).unwrap_or_default();
    let amount = line(ui, &amount, 13.0, look.ink, width / 2.0);
    let left = 72.0;
    let room = width - left - amount.size().x - 26.0;
    let text = ui.painter().layout(say(&row.text), FontId::proportional(12.0), look.quiet, room);
    let name = line(ui, t(row.kind.name()), 14.0, look.ink, room);
    let height = name.size().y + text.size().y + 18.0;
    let (area, response) = ui.allocate_exact_size(vec2(width, height), if row.fixed { Sense::hover() } else { Sense::click() });
    if response.hovered() && !row.fixed {
        ui.painter().rect_filled(area, look.small_corners(), look.hover);
    }
    let tick = Rect::from_center_size(pos2(area.min.x + 18.0, area.center().y), vec2(16.0, 16.0));
    let strength = if row.fixed { 0.5 } else { 1.0 };
    if row.picked {
        ui.painter().rect_filled(tick, 4.0, blend(look.surface, look.accent, strength));
        draw::icon(ui.painter(), if row.partly { "minus" } else { "check" }, tick.center(), 12.0, look.on_accent);
    } else {
        ui.painter().rect_stroke(tick, 4.0, Stroke::new(1.0_f32, look.quiet), StrokeKind::Inside);
    }
    draw::icon(ui.painter(), icon_of(row.kind), pos2(area.min.x + 50.0, area.center().y), 18.0, if row.picked { look.accent } else { look.quiet });
    let top = area.min.y + 8.0;
    let under = top + name.size().y + 2.0;
    ui.painter().galley(pos2(area.min.x + left, top), name, look.ink);
    ui.painter().galley(pos2(area.min.x + left, under), text, look.quiet);
    ui.painter().galley(pos2(area.max.x - amount.size().x - 12.0, area.center().y - amount.size().y / 2.0), amount, look.ink);
    crate::view::ring(ui, look, &response);
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, !row.fixed, row.picked, t(row.kind.name())));
    response
}

impl Browser {
    pub fn start_cleaning(&mut self) {
        if self.private {
            return;
        }
        let storage = self.settings.storage.clone();
        self.features.cleaning.schedule.started(&storage, Instant::now());
        self.features.cleaning.storage = storage;
        self.plan_cleaning();
    }

    pub fn cleaning_changed(&mut self) {
        let storage = self.settings.storage.clone();
        let state = &mut self.features.cleaning;
        if !self.private && state.storage != storage {
            state.schedule.changed(&storage, Instant::now());
            state.storage = storage;
            self.plan_cleaning();
        }
        let (kept, remembers) = (self.settings.keep_cookies.clone(), self.settings.remember_history);
        if let Some(found) = &mut self.features.cleaning.found
            && (found.facts.kept != kept || found.facts.remembers_history != remembers)
        {
            found.facts.kept = kept;
            found.facts.remembers_history = remembers;
            let (facts, later) = (found.facts.clone(), self.later());
            std::thread::spawn(move || {
                let overview = Overview::new(facts);
                later(Box::new(move |browser| {
                    if let Some(found) = &mut browser.features.cleaning.found {
                        found.overview = overview;
                    }
                    browser.window.request_redraw();
                }));
            });
        }
    }

    pub fn cleaning_downloaded(&mut self) {
        if !self.private {
            self.features.cleaning.schedule.downloaded(&self.settings.storage, Instant::now());
            self.plan_cleaning();
        }
    }

    pub fn note_engine_cache(&mut self) -> Option<u64> {
        let bytes = self.settings.storage.engine_cache_bytes();
        self.features.cleaning.engine_cache = Some(bytes);
        bytes
    }

    fn plan_cleaning(&mut self) {
        let state = &self.features.cleaning;
        let waits = state.delayed.iter().map(|(at, _)| *at).chain(state.asked.as_ref().map(|asked| asked.until)).chain(state.schedule.due());
        if let Some(at) = waits.min() {
            self.wake_by(at);
        }
    }

    pub fn tick_cleaning(&mut self, now: Instant) {
        let state = &mut self.features.cleaning;
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut state.delayed).into_iter().partition(|(at, _)| *at <= now);
        state.delayed = waiting;
        for (_, job) in due {
            job(self);
        }
        if self.features.cleaning.asked.as_ref().is_some_and(|asked| asked.until <= now) {
            self.weigh_profile();
        }
        if self.features.cleaning.schedule.is_time(now) {
            self.keep_to_limits();
        }
        if self.features.cleaning.measured_for.is_some() && !self.is_in_sight(Page::Cleaner) {
            self.features.cleaning.measured_for = None;
        }
        self.plan_cleaning();
    }

    fn do_later(&mut self, pause: Duration, job: impl FnOnce(&mut Browser) + 'static) {
        let at = Instant::now() + pause;
        self.features.cleaning.delayed.push((at, Box::new(job)));
        self.wake_by(at);
    }

    pub fn end_cleaning(&mut self) {
        let state = &mut self.features.cleaning;
        state.delayed.clear();
        state.surveys.clear();
        state.asked = None;
        state.working = None;
    }

    pub fn run_cleaning(&mut self, command: Command) -> bool {
        if command != Command::CleanNow {
            return false;
        }
        let state = &mut self.features.cleaning;
        if state.quick.take().is_none() {
            self.show_quick_cleaning();
        } else {
            self.window.request_redraw();
        }
        true
    }

    pub fn show_quick_cleaning(&mut self) {
        self.features.cleaning.quick = Some(Quick::new(self.private));
        self.features.cleaning.quick_fresh = true;
        self.focus_page(false);
        self.window.request_redraw();
    }

    fn survey(&mut self, whole: bool, then: impl FnOnce(&mut Browser, Found) + 'static) {
        self.features.cleaning.surveys.push_back((whole, Box::new(then)));
        if !self.features.cleaning.surveying {
            self.next_survey();
        }
    }

    fn next_survey(&mut self) {
        let Some(whole) = self.features.cleaning.surveys.front().map(|(whole, _)| *whole) else {
            return;
        };
        self.features.cleaning.surveying = true;
        let running = self.chromium.clone();
        let until = Instant::now() + PATIENCE;
        let mut asked = Asked { until, at_rest: running.is_none(), domains: running.is_none().then(Vec::new), memory: None, own: None };
        if whole {
            self.features.cleaning.asked = Some(asked);
            if let Some(link) = running {
                link.tell(Wire::ListCookies);
            }
            self.count_own_cookies();
            self.with_memory(|browser| {
                let memory = browser.memory_by_tab();
                if let Some(asked) = &mut browser.features.cleaning.asked {
                    asked.memory = Some(memory);
                    browser.weigh_when_ready();
                }
            });
            self.wake_by(until);
        } else {
            asked.at_rest = false;
            self.features.cleaning.asked = Some(asked);
            self.weigh_profile();
        }
    }

    pub fn chromium_cookies(&mut self, domains: Vec<String>) {
        if let Some(asked) = &mut self.features.cleaning.asked {
            asked.domains = Some(domains);
            self.weigh_when_ready();
        }
    }

    fn weigh_when_ready(&mut self) {
        if self.features.cleaning.asked.as_ref().is_some_and(|asked| asked.domains.is_some() && asked.memory.is_some() && asked.own.is_some()) {
            self.weigh_profile();
        }
    }

    fn count_own_cookies(&mut self) {
        let data = self.servo.site_data_manager();
        let sites = data.site_data(StorageType::Cookies);
        let list: Vec<(String, Url)> = sites.iter().filter_map(|site| Some((site.name(), Url::parse(&format!("https://{}/", site.name())).ok()?))).collect();
        if list.is_empty()
            && let Some(asked) = &mut self.features.cleaning.asked
        {
            asked.own = Some(Vec::new());
        }
        let (left, found) = (Rc::new(Cell::new(list.len())), Rc::new(RefCell::new(Vec::new())));
        for (name, url) in list {
            let (left, found, later) = (left.clone(), found.clone(), self.later());
            data.cookies_for_url_async(url, CookieSource::HTTP, move |cookies| {
                found.borrow_mut().extend(std::iter::repeat_n(name, cookies.len().max(1)));
                left.set(left.get() - 1);
                if left.get() == 0 {
                    let found = found.take();
                    later(Box::new(move |browser| {
                        if let Some(asked) = &mut browser.features.cleaning.asked {
                            asked.own = Some(found);
                            browser.weigh_when_ready();
                        }
                    }));
                }
            });
        }
    }

    fn weigh_profile(&mut self) {
        let Some(asked) = self.features.cleaning.asked.take() else {
            return;
        };
        let now = seconds();
        let memory = asked.memory.unwrap_or_default();
        let is_loose = |index: usize| !self.tabs[index].is_aside() && !self.tabs[index].pinned && index != self.active;
        let loose: HashSet<u64> = (0..self.tabs.len()).filter(|index| is_loose(*index)).map(|index| self.tabs[index].id).collect();
        let whole = |id: u64| self.place(id).is_some_and(|index| !self.tabs[index].is_aside());
        let tabs = Tabs {
            all: self.tabs.iter().filter(|tab| !tab.is_aside()).count() as u64,
            loose: loose.len() as u64,
            memory: memory_of(&memory, whole),
            frees: memory_of(&memory, |id| loose.contains(&id)),
        };
        let panels = self.settings.panels.iter().map(|panel| odin_cleaner::Panel {
            id: panel.id.clone(),
            name: panel.name.clone(),
            memory: self.tabs.iter().find(|tab| tab.panel.as_ref() == Some(&panel.id)).map_or(0, |tab| memory_of(&memory, |id| id == tab.id)),
        });
        let open = self.tabs.iter().filter(|tab| tab.page == Page::Web).map(|tab| odin_cleaner::Page { url: tab.url.clone(), time: now });
        let mut facts = Facts {
            now,
            remembers_history: self.settings.remember_history,
            sessions: self.features.saved.earlier.iter().map(|set| weight(set.time, set)).collect(),
            open: open.collect(),
            kept: self.settings.keep_cookies.clone(),
            tabs,
            panels: panels.collect(),
            ..Facts::default()
        };
        let own = asked.own.unwrap_or_default();
        let list = self.features.downloads.list.clone();
        let (private, profile, later) = (self.private, self.profile.clone(), self.later());
        let mut domains = asked.domains.unwrap_or_default();
        std::thread::spawn(move || {
            if let Some(list) = &list {
                facts.list = list.list(private).iter().filter(|record| !record.state.is_live()).map(|record| weight(record.time, record)).collect();
            }
            if !private {
                let watch = Watch::default();
                let mut parts: Vec<Folder> = PARTS.iter().map(|(kind, path)| Folder { kind: *kind, path: path.into(), only: None }).collect();
                parts.push(Folder { kind: Kind::Logs, path: "Crash logs".into(), only: Some(odin_cleaner::is_crash_report) });
                if let Ok(folders) = Folders::new(&profile, parts) {
                    facts.cache = folders.weigh(Kind::Cache, &watch);
                    facts.sites = folders.weigh(Kind::Sites, &watch);
                    facts.cookies = folders.weigh(Kind::Cookies, &watch);
                    facts.logs = folders.weigh(Kind::Logs, &watch);
                }
                if asked.at_rest {
                    domains = odin_profile::chromium_cookies(&profile.join("chromium/Default/Network/Cookies")).unwrap_or_default();
                }
                let store = Store::open(&profile.join("odin.sqlite")).ok();
                let visits = store.as_ref().and_then(|store| store.visits().ok()).unwrap_or_default();
                (facts.icon_count, facts.icons) = store.and_then(|store| store.weigh_icons().ok()).unwrap_or_default();
                facts.history = visits.into_iter().map(|visit| Visit { url: visit.url, time: visit.time, bytes: visit.bytes }).collect();
                facts.files = list.iter().flat_map(|list| list.untouched()).enumerate().filter_map(|(at, record)| {
                    let stamp = odin_cleaner::stamp_of(&record.file)?;
                    Some(DownloadedFile { id: at.to_string(), path: record.file, stamp, time: (record.time / 1000) as i64, bytes: record.received })
                }).collect();
            }
            let mut domains = domains;
            if domains.iter().filter(|domain| domain.trim_start_matches('.').ends_with("youtube.com")).count() == 1 {
                domains.retain(|domain| domain != ".youtube.com");
            }
            facts.cookie_sites = odin_cleaner::cookie_sites(domains.iter().chain(&own).map(String::as_str));
            let found = Found { overview: Overview::new(facts.clone()), facts, domains };
            later(Box::new(move |browser| browser.surveyed(found)));
        });
    }

    fn surveyed(&mut self, found: Found) {
        let Some((_, then)) = self.features.cleaning.surveys.pop_front() else {
            return;
        };
        self.features.cleaning.surveying = false;
        then(self, found);
        if !self.features.cleaning.surveying {
            self.next_survey();
        }
        self.window.request_redraw();
    }

    fn measure_space(&mut self) {
        self.features.cleaning.measured_for = Some(self.tab().id);
        self.survey(true, |browser, found| browser.features.cleaning.found = Some(found));
    }

    fn chromium_is_idle(&self) -> bool {
        !self.tabs.iter().any(|tab| tab.on_chromium() && tab.view.is_some()) && !self.downloads_hold_chromium()
    }

    fn carry_out(&mut self, orders: Vec<Order>, found: &Found, done: impl FnOnce(&mut Browser, Removed) + 'static) {
        self.features.cleaning.partly = false;
        let removal = if self.test { Removal::Forever } else { Removal::RecycleBin };
        let partly = orders.iter().any(|order| matches!(order, Order::ForgetSites { scope, .. } if *scope != Scope::All));
        let at_rest = self.chromium_is_idle() && (self.private || !partly);
        if at_rest && orders.iter().any(|order| matches!(order, Order::ForgetSites { .. } | Order::EmptyCache)) {
            self.end_chromium();
        }
        let mut works = Vec::new();
        for order in orders {
            match order {
                Order::RemoveDownloads(files) => works.push(Work::Files(files, removal)),
                Order::CloseTabs => {
                    let loose = (0..self.tabs.len()).filter(|index| !self.tabs[*index].is_aside() && !self.tabs[*index].pinned && *index != self.active);
                    let list = loose.map(|index| self.tabs[index].id).collect();
                    self.close_asking(list, false);
                }
                Order::RemovePanels(ids) => self.change_panels(|panels| panels.retain(|panel| !ids.contains(&panel.id))),
                Order::ForgetSites { cookies, storage, scope } => {
                    self.forget_in_gungnir(cookies, storage, &scope);
                    if at_rest {
                        works.push(Work::Sweep(Order::ForgetSites { cookies, storage, scope }));
                    } else {
                        self.forget_in_chromium(cookies, storage, &scope, found);
                    }
                }
                Order::ForgetSessions { since } => self.forget_sessions(since),
                Order::ForgetHistory { since } => {
                    self.history_cleared_since(since);
                    works.push(Work::History(since));
                }
                Order::ForgetList { since } => {
                    if let Some(list) = &self.features.downloads.list {
                        let gone = list.list(self.private).into_iter().filter(|record| !record.state.is_live() && is_since(record.time, since));
                        list.forget(&gone.map(|record| record.id).collect::<Vec<_>>());
                    }
                }
                Order::ForgetIcons => self.forget_icons(|_| true),
                Order::EmptyCache => {
                    self.servo.network_manager().clear_cache();
                    if at_rest {
                        works.push(Work::Sweep(Order::EmptyCache));
                    } else if let Some(link) = self.known_chromium() {
                        link.tell(Wire::EmptyCache);
                    }
                }
                Order::DeleteLogs => works.push(Work::Sweep(Order::DeleteLogs)),
            }
        }
        self.work(works, at_rest, done);
    }

    fn work(&mut self, works: Vec<Work>, at_rest: bool, done: impl FnOnce(&mut Browser, Removed) + 'static) {
        self.features.cleaning.working = Some(Box::new(done));
        let mut works = if self.private { Vec::new() } else { works };
        works.sort_by_key(|work| !matches!(work, Work::Sweep(_)));
        let sweeps = at_rest && works.iter().any(|work| matches!(work, Work::Sweep(Order::EmptyCache | Order::ForgetSites { .. })));
        let mut turn = sweeps.then(|| {
            let (done, over) = channel::<()>();
            (self.chromium_over.replace(over), done)
        });
        let (profile, later) = (self.profile.clone(), self.later());
        std::thread::spawn(move || {
            let watch = Watch::default();
            let swept = PARTS.iter().filter(|(_, path)| path.starts_with("chromium/"));
            let mut parts: Vec<Folder> = swept.map(|(kind, path)| Folder { kind: *kind, path: path.into(), only: None }).collect();
            parts.push(Folder { kind: Kind::Logs, path: "Crash logs".into(), only: Some(odin_cleaner::is_crash_report) });
            let folders = Folders::new(&profile, parts).ok();
            let store = || Store::open(&profile.join("odin.sqlite")).ok();
            let mut removed = Removed::default();
            let mut whole = true;
            if let Some((before, _)) = &turn {
                if let Some(before) = before {
                    let _ = before.recv();
                }
                wait_for_chromium();
            }
            for work in works {
                if !matches!(work, Work::Sweep(_)) {
                    turn = None;
                }
                match work {
                    Work::Files(files, removal) => removed = odin_cleaner::remove_downloads(&files, removal, &watch),
                    Work::Sweep(order) => {
                        let swept = folders.as_ref().and_then(|folders| folders.carry_out(&order, &watch));
                        whole &= swept.is_some_and(|swept| swept.left == 0);
                    }
                    Work::History(None) => {
                        whole &= store().is_some_and(|store| store.clear_history().is_ok());
                    }
                    Work::History(Some(since)) => {
                        whole &= store().is_some_and(|store| store.forget_since(since).is_ok());
                    }
                    Work::Pages(urls) => {
                        whole &= store().is_some_and(|store| store.forget_pages(&urls).is_ok());
                    }
                }
            }
            drop(turn);
            later(Box::new(move |browser| {
                browser.features.cleaning.partly |= !whole;
                browser.worked(removed);
            }));
        });
    }

    fn worked(&mut self, removed: Removed) {
        if let Some(list) = &self.features.downloads.list
            && !removed.gone.is_empty()
        {
            let gone: HashSet<&PathBuf> = removed.gone.iter().map(|file| &file.path).collect();
            let records = list.list(false).into_iter().filter(|record| gone.contains(&record.file));
            list.forget(&records.map(|record| record.id).collect::<Vec<_>>());
        }
        self.refresh_lists();
        self.change_reports(|_| {});
        if let Some(done) = self.features.cleaning.working.take() {
            self.do_later(SETTLES, move |browser| done(browser, removed));
        }
    }

    fn forget_in_gungnir(&mut self, cookies: bool, storage: bool, scope: &Scope) {
        let data = self.servo.site_data_manager();
        if cookies && *scope == Scope::All {
            data.clear_cookies(None);
        }
        let mut types = StorageType::empty();
        types.set(StorageType::Cookies, cookies && *scope != Scope::All);
        types.set(StorageType::Local | StorageType::Session, storage);
        let names: Vec<String> = data.site_data(types).iter().map(servo::SiteData::name).filter(|name| scope.takes(name)).collect();
        data.clear_site_data(&names.iter().map(String::as_str).collect::<Vec<_>>(), types);
        if storage && !self.private && !self.features.cleaning.databases.contains(scope) && has_databases(&self.profile, scope) {
            self.features.cleaning.databases.push(scope.clone());
        }
    }

    fn known_chromium(&mut self) -> Option<std::rc::Rc<crate::chromium::Link>> {
        let known = self.chromium.is_some() || !self.private && self.folder("chromium/Default").exists();
        let link = known.then(|| self.chromium().ok()).flatten();
        self.features.cleaning.partly |= known && link.is_none();
        link
    }

    fn forget_in_chromium(&mut self, cookies: bool, storage: bool, scope: &Scope, found: &Found) {
        let Some(link) = self.known_chromium() else {
            return;
        };
        if cookies {
            let domains = (*scope != Scope::All).then(|| found.domains.iter().filter(|domain| scope.takes(domain)).cloned().collect::<BTreeSet<_>>().into_iter().collect());
            link.tell(Wire::ForgetCookies { domains });
        }
        if storage {
            let facts = &found.facts;
            let urls = facts.history.iter().map(|visit| visit.url.as_str()).chain(facts.open.iter().map(|page| page.url.as_str()));
            let own = facts.cookie_sites.iter().map(|site| site.site.as_str());
            let origins = origins(found.domains.iter().map(String::as_str).chain(own), urls, scope);
            let open = self.tabs.iter().find_map(|tab| tab.view.as_ref()?.chromium().map(|page| page.id));
            let page = open.unwrap_or_else(|| {
                self.next_id += 1;
                let size = Size { width: 1, height: 1, scale: 1.0 };
                link.tell(Wire::Open { page: self.next_id, url: "about:blank".into(), size, shown: false, muted: true, zoom: 1.0, early: String::new() });
                self.next_id
            });
            link.tell(Wire::ForgetStorage { page, origins });
            if open.is_none() {
                self.do_later(PATIENCE, move |browser| {
                    link.tell(Wire::Close { page });
                    browser.rest_chromium();
                });
            }
        }
        self.rest_chromium();
    }

    fn keep_to_limits(&mut self) {
        self.survey(false, |browser, found| {
            let storage = browser.settings.storage.clone();
            let mut works = Vec::new();
            let mut empties = false;
            for order in storage.orders(found.facts.cache, &found.facts.files, &found.facts.history) {
                match order {
                    LimitOrder::EmptyCache => empties = true,
                    LimitOrder::RemoveDownloads(files, _) if browser.test => works.push(Work::Files(files, Removal::Forever)),
                    LimitOrder::RemoveDownloads(files, removal) => works.push(Work::Files(files, removal)),
                    LimitOrder::ForgetPages(urls) => works.push(Work::Pages(urls)),
                }
            }
            if works.is_empty() && !empties {
                browser.features.cleaning.schedule.finished(&storage, Instant::now());
                browser.plan_cleaning();
                return;
            }
            browser.when_free(move |browser| {
                let at_rest = empties && browser.chromium_is_idle();
                if at_rest {
                    browser.end_chromium();
                    works.push(Work::Sweep(Order::EmptyCache));
                } else if empties && let Some(link) = &browser.chromium {
                    link.tell(Wire::EmptyCache);
                }
                browser.work(works, at_rest, |browser, _| {
                    browser.features.cleaning.schedule.finished(&browser.settings.storage, Instant::now());
                    browser.plan_cleaning();
                    if browser.features.cleaning.found.is_some() {
                        browser.survey(true, |browser, found| browser.features.cleaning.found = Some(found));
                    }
                });
            });
        });
    }

    fn when_free(&mut self, job: impl FnOnce(&mut Browser) + 'static) {
        if self.features.cleaning.working.is_none() {
            job(self);
        } else {
            self.do_later(SETTLES, move |browser| browser.when_free(job));
        }
    }

    fn clean(&mut self) {
        if std::mem::replace(&mut self.features.cleaning.busy, true) {
            return;
        }
        self.features.cleaning.report = None;
        self.features.cleaning.said = None;
        self.survey(true, |browser, fresh| {
            let state = &mut browser.features.cleaning;
            let planned = state.found.as_ref().map(|shown| shown.overview.plan(&state.choice, &fresh.overview));
            match planned {
                Some(Ok(orders)) => browser.when_free(move |browser| browser.clean_now(orders, fresh)),
                Some(Err(changed)) => {
                    state.said = Some(changed.text());
                    state.found = Some(fresh);
                    state.busy = false;
                }
                None => state.busy = false,
            }
        });
    }

    fn clean_now(&mut self, orders: Vec<Order>, fresh: Found) {
        let done = orders.clone();
        let before = fresh.overview.clone();
        self.carry_out(orders, &fresh, move |browser, removed| {
            browser.survey(true, move |browser, after| {
                let state = &mut browser.features.cleaning;
                state.report = Some(Report::new(&done, &removed, &before, &after.overview));
                state.found = Some(after);
                state.busy = false;
            });
        });
    }

    pub fn forget_data_of(&mut self, site: &str, done: impl FnOnce(&mut Browser) + 'static) {
        if let Some(order) = Order::forget_site(site) {
            self.survey(true, |browser, found| {
                browser.when_free(move |browser| browser.carry_out(vec![order], &found, move |browser, _| done(browser)));
            });
        }
    }

    fn forget_site(&mut self, site: &str) {
        let Some(order) = Order::forget_site(site) else {
            return;
        };
        if std::mem::replace(&mut self.features.cleaning.busy, true) {
            return;
        }
        self.survey(true, |browser, found| {
            browser.when_free(move |browser| {
                browser.carry_out(vec![order], &found, |browser, _| {
                    browser.survey(true, |browser, found| {
                        browser.features.cleaning.found = Some(found);
                        browser.features.cleaning.busy = false;
                    });
                });
            });
        });
    }

    fn clean_quickly(&mut self) {
        let Some(quick) = self.features.cleaning.quick.clone().filter(Quick::is_ready) else {
            return;
        };
        if std::mem::replace(&mut self.features.cleaning.quick_busy, true) {
            return;
        }
        self.survey(true, move |browser, found| {
            let facts = &found.facts;
            let since = if browser.private { None } else { quick.period.since(facts.now) };
            let visits = facts.history.iter().map(|visit| (visit.url.as_str(), visit.time));
            let open = facts.open.iter().map(|page| (page.url.as_str(), page.time));
            let orders = quick.orders(facts.now, |since| Scope::new(since, &facts.kept, visits.chain(open)));
            let cookies = orders.iter().find_map(|order| match order {
                Order::ForgetSites { scope, .. } => Some(facts.cookie_sites.iter().filter(|site| scope.takes(&site.site)).map(|site| site.n).sum()),
                _ => None,
            });
            let within = |time: i64| since.is_none_or(|since| time >= since);
            let cleared = Cleared {
                pages: quick.has(QuickPart::History).then(|| facts.history.iter().filter(|visit| within(visit.time)).count() as u64),
                cookies: quick.has(QuickPart::Cookies).then(|| cookies.unwrap_or(0)),
                cache: quick.has(QuickPart::Cache).then_some(facts.cache),
                list: quick.has(QuickPart::List).then(|| facts.list.iter().filter(|entry| within(entry.time)).count() as u64),
            };
            browser.when_free(move |browser| {
                browser.carry_out(orders, &found, move |browser, _| {
                    browser.features.cleaning.quick_busy = false;
                    browser.features.cleaning.quick = None;
                    browser.features.cleaning.measured_for = None;
                    browser.tell_user(say(&cleared.text()));
                });
            });
        });
    }

    fn place_of(&mut self, name: impl Into<String>, area: Rect) {
        self.features.cleaning.places.insert(name.into(), area.center().into());
    }

    pub fn draw_cleaning_popup(&mut self, ui: &mut Ui) {
        self.draw_cleaning_question(ui);
        let Some(mut quick) = self.features.cleaning.quick.clone() else {
            return;
        };
        let look = self.look;
        let busy = self.features.cleaning.quick_busy;
        let fresh = std::mem::take(&mut self.features.cleaning.quick_fresh);
        let mut open = false;
        let shown = Modal::new(Id::new("quick-cleaning")).frame(dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new(t(quick.title())).font(FontId::new(17.0, fonts::strong())));
            ui.add_space(8.0);
            if let Some(intro) = quick.intro() {
                note(ui, &look, t(intro));
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let choices = Period::ALL.map(|period| (period, period.short_name()));
                    if let Some(period) = segments(ui, &choices, Some(quick.period), |at, area| self.place_of(format!("quick-period-{at}"), area)) {
                        quick.period = period;
                    }
                });
            }
            ui.add_space(8.0);
            for part in quick.boxes(self.settings.remember_history) {
                let mut on = part.on;
                let choice = switch(ui, &mut on, t(part.name));
                self.place_of(format!("quick-{:?}", part.part).to_lowercase(), choice.rect);
                if choice.changed() {
                    quick.pick(part.part, on);
                }
                ui.indent(part.name, |ui| note(ui, &look, t(part.note)));
                ui.add_space(4.0);
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let go = strong_button(ui, &look, t("Clear"), quick.is_ready() && !busy);
                self.place_of("quick-go", go.rect);
                if fresh {
                    go.request_focus();
                }
                if go.clicked() {
                    self.actions.push(Action::Do(Box::new(Browser::clean_quickly)));
                }
                if quiet_button(ui, t("Cancel")) {
                    ui.close();
                }
                if !self.private && quiet_button(ui, t("Open the cleaner")) {
                    open = true;
                    ui.close();
                }
                if busy {
                    note(ui, &look, t("Measuring…"));
                }
            });
        });
        self.features.cleaning.quick = (!shown.should_close() || busy).then_some(quick);
        if open {
            self.actions.push(Action::Do(Box::new(|browser| browser.show_page(Page::Cleaner))));
        }
    }

    fn draw_cleaning_question(&mut self, ui: &mut Ui) {
        let Some((question, yes)) = self.features.cleaning.asking.take() else {
            return;
        };
        let shown = Modal::new(Id::new("cleaning-question")).frame(dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(360.0);
            ui.add(Label::new(RichText::new(say(&question.title)).font(FontId::new(17.0, fonts::strong()))).wrap());
            ui.add_space(6.0);
            note(ui, &self.look, &say(&question.text));
            for name in &question.names {
                self.fonts.for_text(ui.ctx(), name);
                ui.add(Label::new(name).truncate());
            }
            if let Some(more) = &question.more {
                note(ui, &self.look, &say(more));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let sure = ui.add(Button::new(RichText::new(t(question.yes)).color(self.look.danger)).min_size(vec2(0.0, 30.0)));
                self.place_of("yes", sure.rect);
                let no = ui.add(Button::new(t("Cancel")).min_size(vec2(0.0, 30.0)));
                self.place_of("no", no.rect);
                if no.clicked() {
                    ui.close();
                }
                sure.clicked()
            })
            .inner
        });
        if shown.inner {
            self.actions.push(match yes {
                Yes::Clean => Action::Do(Box::new(Browser::clean)),
                Yes::Limit(storage) => Action::Do(Box::new(move |browser| browser.set_storage(storage))),
            });
        } else if shown.should_close() {
            self.features.cleaning.amounts = Default::default();
        } else {
            self.features.cleaning.asking = Some((question, yes));
        }
    }

    fn set_storage(&mut self, storage: Storage) {
        let mut settings = self.settings.clone();
        settings.storage = storage;
        self.act(Action::Change(settings));
        self.features.cleaning.amounts = Default::default();
    }

    pub fn draw_cleaner(&mut self, ui: &mut Ui, narrow: bool) {
        self.features.cleaning.places.clear();
        if self.private {
            self.column(ui, |this, ui| {
                heading(ui, t("Cleaner"));
                note(ui, &this.look, t("This page cleans the data of normal windows. What this private window holds is gone when you close it, or right now:"));
                ui.add_space(8.0);
                if quiet_button(ui, t("Clean this private window")) {
                    this.actions.push(Action::Run(Command::CleanNow));
                }
            });
            return;
        }
        if self.features.cleaning.measured_for != Some(self.tab().id) {
            self.measure_space();
        }
        self.column(ui, |this, ui| {
            let measuring = this.features.cleaning.surveying || this.features.cleaning.busy;
            ui.horizontal(|ui| {
                heading(ui, t("Cleaner"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let again = ui.add_enabled(!measuring, Button::new(t(if measuring { "Measuring…" } else { "Measure again" })).min_size(vec2(0.0, 30.0)));
                    this.place_of("again", again.rect);
                    if again.clicked() {
                        this.actions.push(Action::Do(Box::new(Browser::measure_space)));
                    }
                });
            });
            let Some(found) = this.features.cleaning.found.take() else {
                note(ui, &this.look, t("Measuring…"));
                return;
            };
            this.draw_space(ui, &found.overview);
            this.draw_choice(ui, &found.overview, narrow);
            this.draw_result(ui);
            this.draw_cookie_sites(ui, &found.overview);
            this.draw_storage(ui, &found);
            this.features.cleaning.found = Some(found);
        });
    }

    fn draw_space(&mut self, ui: &mut Ui, overview: &Overview) {
        let look = self.look;
        ui.horizontal(|ui| {
            ui.label(RichText::new(size_text(overview.total())).font(FontId::new(32.0, fonts::strong())));
            note(ui, &look, t("on this computer"));
        });
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let bar = overview.bar(&self.features.cleaning.choice);
        let width = area.width() - 5.0 * bar.len() as f32;
        let mut x = area.min.x;
        for part in bar {
            let own = Rect::from_min_size(pos2(x, area.min.y), vec2(3.0 + width * part.share, area.height()));
            ui.painter().rect_filled(own, 2.0, blend(look.surface, look.quiet, 0.45));
            let picked = Rect::from_min_size(own.min, vec2(own.width() * part.picked, own.height()));
            ui.painter().rect_filled(picked, 2.0, look.accent);
            let told = format!("{}: {}", t(part.kind.name()), size_text(part.bytes));
            ui.interact(own, Id::new(("space", part.kind as u8)), Sense::hover()).on_hover_text(told);
            x = own.max.x + 2.0;
        }
        ui.add_space(14.0);
    }

    fn draw_choice(&mut self, ui: &mut Ui, overview: &Overview, narrow: bool) {
        let look = self.look;
        let mut choice = self.features.cleaning.choice.clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
            let presets = Preset::ALL.map(|preset| (preset, preset.name()));
            if let Some(preset) = segments(ui, &presets, choice.preset(overview), |at, area| self.place_of(format!("preset-{at}"), area)) {
                choice.use_preset(preset, overview);
            }
            if !narrow {
                ui.add_space(14.0);
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
            let periods = Period::ALL.map(|period| (period, period.name()));
            if let Some(period) = segments(ui, &periods, Some(choice.period), |at, area| self.place_of(format!("period-{at}"), area)) {
                choice.period = period;
            }
        });
        let notes = overview.period_notes(choice.period);
        if !notes.is_empty() {
            note(ui, &look, &say_all(&notes));
        }
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        for row in overview.rows(&choice) {
            let response = kind_row(ui, &look, &row);
            self.place_of(format!("{:?}", row.kind).to_lowercase(), response.rect);
            if response.clicked() {
                choice.pick(row.kind, !row.picked, overview);
            }
            if row.kind == Kind::Panels {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(if narrow { 26.0 } else { 72.0 });
                    for panel in overview.panels() {
                        let mut on = choice.has_panel(&panel.id);
                        self.fonts.for_text(ui.ctx(), &panel.name);
                        if switch(ui, &mut on, &panel.name).changed() {
                            choice.pick_panel(&panel.id, on);
                        }
                    }
                });
            }
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(10.0);
        let enabled = !choice.kinds(overview).is_empty() && !self.features.cleaning.busy;
        let go = strong_button(ui, &look, &say(&overview.button(&choice)), enabled);
        self.place_of("go", go.rect);
        if go.clicked() {
            match overview.question(&choice) {
                Some(question) => self.features.cleaning.asking = Some((question, Yes::Clean)),
                None => self.actions.push(Action::Do(Box::new(Browser::clean))),
            }
        }
        let notes = overview.notes(&choice);
        if !notes.is_empty() {
            note(ui, &look, &say_all(&notes));
        }
        self.features.cleaning.choice = choice;
    }

    fn draw_result(&mut self, ui: &mut Ui) {
        let look = self.look;
        if let Some(said) = self.features.cleaning.said {
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new(t(said)).color(look.danger)).wrap());
        }
        if !self.features.cleaning.databases.is_empty() {
            note(ui, &look, t("Some databases of sites are still in use. Odin removes them when you close it."));
        }
        let partly = self.features.cleaning.partly;
        let Some(report) = &self.features.cleaning.report else {
            return;
        };
        ui.add_space(8.0);
        Frame::new().fill(look.surface).corner_radius(look.corners()).inner_margin(16.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(say(&report.title())).font(FontId::new(17.0, fonts::strong())).color(look.accent));
            for part in &report.lines {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t(part.kind.name())).color(look.quiet));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(Label::new(part.parts.iter().map(show).collect::<Vec<_>>().join(", ")).truncate());
                    });
                });
                if let Some(failed) = &part.failed {
                    ui.add(Label::new(RichText::new(say(failed)).color(look.danger)).wrap());
                }
            }
            if partly {
                ui.colored_label(look.danger, t("Not everything could be cleaned."));
            }
        });
    }

    fn keep_site(&mut self, text: &str, on: bool) -> bool {
        let Some((_, sites)) = odin_cleaner::keep(&self.settings.keep_cookies, text, on) else {
            return false;
        };
        let mut settings = self.settings.clone();
        settings.keep_cookies = sites;
        self.actions.push(Action::Change(settings));
        true
    }

    fn draw_cookie_sites(&mut self, ui: &mut Ui, overview: &Overview) {
        let look = self.look;
        section(ui, t("Cookies by site"));
        note(ui, &look, t("Sites you keep stay signed in: no cleaning touches their cookies, not even the one on exit."));
        field(&look).show(ui, |ui| {
            let edit = TextEdit::singleline(&mut self.features.cleaning.search).id(Id::new("cookie-search")).frame(Frame::NONE);
            let edit = ui.add(edit.desired_width(f32::INFINITY).hint_text(t("Find a site")));
            self.place_of("search", edit.rect);
        });
        let search = self.features.cleaning.search.clone();
        let (sites, count) = overview.cookie_sites(&search, self.features.cleaning.all_sites);
        if sites.is_empty() {
            note(ui, &look, t(if search.trim().is_empty() { "No site has left cookies." } else { "Nothing found." }));
        }
        for (at, site) in sites.iter().enumerate() {
            let kept = overview.is_kept(&site.site);
            ui.push_id(&site.site, |ui| ui.horizontal(|ui| {
                ui.set_height(34.0);
                self.fonts.for_text(ui.ctx(), &site.site);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (area, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                    let enabled = site.n > 0 && !self.features.cleaning.busy;
                    let gone = button(ui, &look, area, "trash-2", enabled, "").on_hover_text(tf("Delete cookies and data of {site}", &[("site", &site.site)]));
                    self.place_of(format!("forget-{at}"), area);
                    if gone.clicked() {
                        let name = site.site.clone();
                        self.actions.push(Action::Do(Box::new(move |browser| browser.forget_site(&name))));
                    }
                    let text = RichText::new(t(if kept { "Kept" } else { "Keep" })).color(look.ink);
                    let hint = if kept { "Stop keeping {site}" } else { "Keep {site}" };
                    let keep = ui.add(Button::new(text).selected(kept).min_size(vec2(0.0, 28.0))).on_hover_text(tf(hint, &[("site", &site.site)]));
                    self.place_of(format!("keep-{at}"), keep.rect);
                    if keep.clicked() {
                        self.keep_site(&site.site, !kept);
                    }
                    note(ui, &look, &n(site.n, "{n} cookie", "{n} cookies"));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(&site.site).truncate()));
                });
            }));
        }
        if sites.len() < count && quiet_button(ui, &n(count as u64, "Show all {n}", "Show all {n}")) {
            self.features.cleaning.all_sites = true;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut text = std::mem::take(&mut self.features.cleaning.keep);
            let mut entered = false;
            field(&look).show(ui, |ui| {
                let edit = TextEdit::singleline(&mut text).id(Id::new("site-to-keep")).frame(Frame::NONE).desired_width((ui.available_width() - 190.0).clamp(120.0, 300.0));
                let edit = ui.add(edit.hint_text(t("Address of a site, like example.com")));
                self.place_of("keep-field", edit.rect);
                entered = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            });
            if quiet_button(ui, t("Keep this site")) || entered {
                self.features.cleaning.keep_failed = !self.keep_site(&text, true);
                if !self.features.cleaning.keep_failed {
                    text.clear();
                }
            }
            self.features.cleaning.keep = text;
        });
        if self.features.cleaning.keep_failed {
            ui.colored_label(look.danger, t("Enter an address like example.com"));
        }
    }

    fn draw_storage(&mut self, ui: &mut Ui, found: &Found) {
        let look = self.look;
        section(ui, t("Limits"));
        note(ui, &look, t("When something grows past its limit, the oldest goes first until a tenth of the limit is free. Odin checks after a download and once in a while, at most every ten minutes."));
        let stored = self.settings.storage.clone();
        let own = [(stored.cache, stored.cache_mb, Kind::Cache), (stored.downloads, stored.downloads_mb, Kind::Files), (stored.history, stored.history_mb, Kind::History)];
        for (at, (limit, (was_on, was_mb, kind))) in Limit::ALL.into_iter().zip(own).enumerate() {
            let mut amount = std::mem::take(&mut self.features.cleaning.amounts[at]);
            if amount.of != Some(was_mb) {
                let in_gigabytes = was_mb >= 1024 && was_mb * 10 % 1024 == 0;
                let shown = f64::from(was_mb) / if in_gigabytes { 1024.0 } else { 1.0 };
                amount = Amount { text: decimal(shown, 1), in_gigabytes, of: Some(was_mb) };
            }
            let mut on = was_on;
            let mut done = false;
            let name = t(limit.name());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                let switch = switch(ui, &mut on, name);
                self.place_of(format!("limit-{at}"), switch.rect);
                done |= switch.changed();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (gigabytes, unit) in [(true, "GB"), (false, "MB")] {
                        let choice = ui.add(Button::new(t(unit)).selected(amount.in_gigabytes == gigabytes).min_size(vec2(0.0, 28.0)));
                        if choice.clicked() {
                            amount.in_gigabytes = gigabytes;
                            done = true;
                        }
                    }
                    let edit = TextEdit::singleline(&mut amount.text).id(Id::new(("limit", at))).desired_width(54.0).margin(egui::Margin::symmetric(8, 6));
                    let edit = ui.add(edit).on_hover_text(say(&limit.range_text()));
                    self.place_of(format!("limit-size-{at}"), edit.rect);
                    done |= edit.lost_focus();
                });
            });
            note(ui, &look, &say_all(&stored.note(limit, found.overview.bytes(kind))));
            if done {
                let mb = amount_of(&amount.text, amount.in_gigabytes).unwrap_or(f64::from(was_mb));
                let mut storage = stored.clone();
                storage.set(limit, on, mb);
                let preview = Preview::new(limit, mb, found.facts.cache, &found.facts.files, &found.facts.history);
                amount.of = None;
                if storage != stored {
                    match storage.question(limit, mb, &preview).filter(|_| on) {
                        Some(question) => self.features.cleaning.asking = Some((question, Yes::Limit(storage))),
                        None => self.actions.push(Action::Do(Box::new(move |browser| browser.set_storage(storage)))),
                    }
                }
            }
            self.features.cleaning.amounts[at] = amount;
        }
        ui.add_space(6.0);
        let mut forever = stored.downloads_forever;
        if switch(ui, &mut forever, t("Delete downloads for good")).changed() {
            let storage = Storage { downloads_forever: forever, ..stored.clone() };
            self.actions.push(Action::Do(Box::new(move |browser| browser.set_storage(storage))));
        }
        note(ui, &look, t("Skips the Recycle Bin when the limit removes files. They cannot be brought back."));
        if self.chromium.is_some() && self.features.cleaning.engine_cache.is_some_and(|bytes| bytes != stored.engine_cache_bytes()) {
            ui.add(Label::new(RichText::new(t("Restart Odin to apply the new size of the cache.")).color(look.accent)).wrap());
        }
    }

    pub fn cleaning_facts(&self) -> serde_json::Value {
        let state = &self.features.cleaning;
        let bytes = |found: &Found| {
            Kind::ALL.iter().map(|kind| (format!("{kind:?}").to_lowercase(), found.overview.bytes(*kind).into())).collect::<serde_json::Map<_, serde_json::Value>>()
        };
        serde_json::json!({
            "measured": state.found.is_some(),
            "measuring": state.surveying,
            "busy": state.busy || state.quick_busy || state.working.is_some(),
            "bytes": state.found.as_ref().map(bytes),
            "pages": state.found.as_ref().map(|found| found.facts.history.len()),
            "files": state.found.as_ref().map(|found| found.facts.files.len()),
            "sites": state.found.as_ref().map(|found| found.facts.cookie_sites.iter().map(|site| (site.site.clone(), site.n)).collect::<Vec<_>>()),
            "picked": state.found.as_ref().map(|found| state.choice.kinds(&found.overview).iter().map(|kind| format!("{kind:?}").to_lowercase()).collect::<Vec<_>>()),
            "report": state.report.as_ref().map(|report| serde_json::json!({
                "title": say(&report.title()),
                "lines": report.lines.iter().map(|line| format!("{}: {}", t(line.kind.name()), line.parts.iter().map(show).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>(),
            })),
            "said": state.said,
            "partly": state.partly,
            "question": state.asking.as_ref().map(|(question, _)| say(&question.title)),
            "quick": state.quick.is_some(),
            "databases": !state.databases.is_empty(),
            "scheduled": state.schedule.due().is_some(),
            "places": state.places,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read_as_it_is_typed() {
        assert_eq!(amount_of("1,5", true), Some(1536.0));
        assert_eq!(amount_of(" 200 ", false), Some(200.0));
        assert_eq!((amount_of("", false), amount_of("-1", false), amount_of("inf", true)), (None, None, None));
    }

    #[test]
    fn storage_is_forgotten_only_where_it_should() {
        let scope = Scope::Except(BTreeSet::from(["kept.com".to_owned()]));
        let urls = ["http://localhost:8000/x", "https://mail.kept.com/", "https://a.com/1", "https://a.com/2", "about:blank"];
        let found = origins([".b.com", "kept.com"].into_iter(), urls.into_iter(), &scope);
        assert_eq!(found, ["http://localhost:8000", "https://a.com", "https://b.com"]);
    }

    #[test]
    fn a_shared_process_is_freed_only_by_all_its_tabs() {
        let tabs = [(1, 10, 100), (2, 10, 100), (3, 11, 50)];
        assert_eq!(memory_of(&tabs, |_| true), 150);
        assert_eq!(memory_of(&tabs, |id| id != 2), 50);
    }

    #[test]
    fn the_folders_lie_apart() {
        let parts = PARTS.iter().map(|(kind, path)| Folder { kind: *kind, path: path.into(), only: None }).collect();
        assert!(Folders::new(&std::env::temp_dir(), parts).is_ok());
    }
}
