use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align, Align2, Button, FontId, Frame, Id, Label, Layout, Modal, Rect, RichText, Sense, Shape, Slider, Stroke, StrokeKind, TextEdit, TextureId, Ui, pos2, vec2};
use odin_control::job::ProcessorLimit;
use odin_control::limiter::{Limiter, Speed, Ways};
use odin_control::process::{self, Eased, Part};
use odin_control::proxy::{Unusable, WindowsProxy};
use odin_control::quiet::{Quiet, Scene};
use odin_control::usage::{Load, Machine, Meter, Sample};
use odin_control::{Limits, MEMORY_FULL, REFUSED, pages, screen};
use odin_downloads::Permission;
use odin_lang::{n, t, tf};
use odin_link::{Edit, Order};
use servo::Preferences;
use servo_base::generic_channel::GenericCallback;
use url::Url;
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::asks::behind_proxy;
use crate::browser::{Action, Browser, Job, Page, Tab, UserEvent};
use crate::cleaning::{decimal, size_text};
use crate::draw;
use crate::fonts;
use crate::settings::{Graphics, Settings};
use crate::system;
use crate::theme::{Look, blend};
use crate::view::{button, dialog, field, heading, line, quiet_button, section, switch};
use crate::web::Web;

const LOOK: Duration = Duration::from_secs(2);
const GUARD: Duration = Duration::from_secs(10);
const REST_CHECK: Duration = Duration::from_secs(60);
const NEW_MAP: Duration = Duration::from_secs(10);
const SETTLED: Duration = Duration::from_millis(700);
const TOO_OLD: Duration = Duration::from_secs(6);
const POINTS: usize = 60;
const MEGABYTE: u64 = 1 << 20;
const ROW: f32 = 46.0;
const CPU_STEPS: [u64; 23] = [1, 2, 3, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100];
const SPEEDS: [u64; 12] = [32, 64, 128, 256, 512, 1024, 2048, 3072, 5120, 10240, 20480, 51200];
const NAPS: [(u32, &str); 4] = [(0, "Never"), (30, "After 30 minutes"), (60, "After 1 hour"), (180, "After 3 hours")];
const RATES: [(Graphics, &str); 3] = [(Graphics::Full, "Full"), (Graphics::Capped, "60 a second"), (Graphics::Light, "30 a second")];
const ANSWERS: Duration = Duration::from_secs(1);
const UNTOUCHED: &str = "odin-untouched";
const TAKES_TEXT: &str = "(() => {
    let at = document.activeElement;
    while (at?.shadowRoot?.activeElement) at = at.shadowRoot.activeElement;
    if (document.designMode === 'on') return 'odin-typed';
    if (!at) return 'odin-untouched';
    if (at.localName === 'input' && (at.type === 'search' || /^(q|query|search.*)$/i.test(at.name) || at.closest('[role=search]'))) return 'odin-untouched';
    const takes = at.isContentEditable || /^(input|textarea|select|iframe|frame|embed|object)$/.test(at.localName) || (at.localName.includes('-') && !at.shadowRoot);
    return takes ? 'odin-typed' : 'odin-untouched';
})()";
const LOOK_FOR_TEXT: &str = "(() => {
    const kinds = ['text', 'url', 'email', 'tel', 'password', 'number'];
    const typed = (field) => field.type === 'file' ? field.files.length > 0 : (field.localName === 'textarea' || kinds.includes(field.type)) && field.value !== field.defaultValue
        && !/^(q|query|search.*)$/i.test(field.name) && !field.closest('[role=search]');
    const inside = (root) => {
        if (root.designMode === 'on' || root.activeElement?.isContentEditable) return true;
        for (const at of root.querySelectorAll('*')) {
            if ((at.localName === 'input' || at.localName === 'textarea') && typed(at)) return true;
            if (at.shadowRoot && inside(at.shadowRoot)) return true;
            if (at.localName === 'iframe') {
                let page = null;
                try { page = at.contentDocument; } catch {}
                if (page && inside(page)) return true;
            }
        }
        return false;
    };
    return inside(document) ? 'odin-typed' : 'odin-untouched';
})()";

const FOREGROUND: u32 = 0x3;
const MOVED: u32 = 0xB;
const MINIMISING: u32 = 0x16;
const MINIMISED_END: u32 = 0x17;

type Heard = unsafe extern "system" fn(hook: isize, event: u32, window: isize, object: i32, child: i32, thread: u32, time: u32);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(first: u32, last: u32, module: isize, heard: Heard, process: u32, thread: u32, flags: u32) -> isize;
    fn UnhookWinEvent(hook: isize) -> i32;
}

thread_local! {
    static LISTENER: RefCell<Option<EventLoopProxy<UserEvent>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn heard(_hook: isize, _event: u32, _window: isize, object: i32, _child: i32, _thread: u32, _time: u32) {
    if object != 0 {
        return;
    }
    LISTENER.with_borrow(|listener| {
        if let Some(listener) = listener {
            let _ = listener.send_event(UserEvent::Run(Job(Box::new(|browser| {
                let now = Instant::now();
                browser.look_around(now);
                browser.features.limits.sight_at = Some(now + SETTLED);
                browser.wake_by(now + SETTLED);
            }))));
        }
    });
}

#[derive(Default)]
struct Works {
    meter: Meter,
    processor: Option<ProcessorLimit>,
    wish: Option<f64>,
    parts: HashMap<(u32, u64), Part>,
}

impl Works {
    fn look(&mut self, wish: Option<f64>) -> Reading {
        let me = std::process::id();
        let mut refused = false;
        if wish != self.wish {
            self.wish = wish;
            refused = match wish {
                Some(_) => self.processor.get_or_insert_with(|| ProcessorLimit::new(me)).set(wish).is_err(),
                None => {
                    self.processor = None;
                    false
                }
            };
        }
        let sample = self.meter.read_comparable(&process::family(me, is_ours));
        let known = std::mem::take(&mut self.parts);
        for load in &sample.processes {
            let key = (load.pid, load.born);
            self.parts.insert(key, known.get(&key).copied().unwrap_or_else(|| Part::of(load.pid)));
        }
        let sharing = self.processor.as_mut().is_some_and(|limit| limit.share(&sample.processes));
        let parts = self.parts.iter().map(|((pid, _), part)| (*pid, *part)).collect();
        Reading { at: Instant::now(), sample, parts, sharing, refused }
    }
}

struct Reading {
    at: Instant,
    sample: Sample,
    parts: HashMap<u32, Part>,
    sharing: bool,
    refused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum SortBy {
    Memory,
    #[default]
    Processor,
}

#[derive(Clone)]
enum Rest {
    Quietly,
    Limit,
    Told(Rc<Cell<u64>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Who {
    Tab(u64),
    Process(u32),
}

struct Row {
    who: Who,
    title: String,
    under: String,
    icon: Option<TextureId>,
    part: Option<Part>,
    open: bool,
    processor: f64,
    memory: u64,
}

#[derive(Default)]
pub struct State {
    works: Arc<Mutex<Works>>,
    limiter: Option<Limiter>,
    limits_gungnir: bool,
    relays: bool,
    limits_chromium: bool,
    starting: bool,
    network_trouble: Option<&'static str>,
    refused: bool,
    measuring: bool,
    look_at: Option<Instant>,
    rest_at: Option<Instant>,
    reading: Option<Reading>,
    points: VecDeque<[f64; 4]>,
    speed: Option<Speed>,
    documents: Vec<(u32, BTreeSet<String>)>,
    mapped: Option<(Instant, Vec<u32>, Vec<(u64, String)>)>,
    chromium: HashMap<u64, u32>,
    full: bool,
    slept: u64,
    after: Vec<Box<dyn FnOnce(&mut Browser)>>,
    cards: Option<Arc<Vec<String>>>,
    asked_cards: bool,
    graphics: Graphics,
    painted: Option<Instant>,
    quiet: Quiet,
    unseen: bool,
    sight_at: Option<Instant>,
    frozen: HashSet<u64>,
    eased: Option<Eased>,
    easing: bool,
    hooks: Vec<isize>,
    sort: SortBy,
    order: Vec<Who>,
    list: Option<Rect>,
    dragged: Option<Limits>,
    awake_site: String,
    again: bool,
    typed: HashSet<u64>,
    sent: HashMap<u64, Instant>,
    sending: HashMap<u64, (i32, Instant)>,
    asked: HashSet<u64>,
    naps: Vec<(Instant, u64)>,
    doubt: Option<u64>,
    places: HashMap<String, [f32; 2]>,
}

const PROXY_UNUSABLE: &str = "The proxy set in Windows is of a kind that Gungnir cannot use. Open sites with Chromium instead.";

pub fn is_ours(file: &Path) -> bool {
    let odin = std::env::current_exe().is_ok_and(|own| file.parent() == own.parent());
    odin || file.parent() == crate::chromium::program().parent()
}

pub fn before_start(settings: &Settings, preferences: &mut Preferences, test: bool) -> State {
    let mut state = State { graphics: settings.graphics, ..State::default() };
    match settings.limits.network().map(start_limiter) {
        Some(Ok(limiter)) => {
            state.limiter = Some(limiter);
            state.limits_chromium = true;
        }
        Some(Err(trouble)) => state.network_trouble = Some(trouble),
        None => {}
    }
    if state.limiter.is_none() && has_proxy(test) {
        state.limiter = start_relay(test);
        state.relays = state.limiter.is_some();
    }
    if let Some(limiter) = &state.limiter {
        let server = format!("http://127.0.0.1:{}", limiter.port());
        preferences.network_http_proxy_uri = server.clone();
        preferences.network_https_proxy_uri = server;
        preferences.network_http_no_proxy = "localhost,127.0.0.1,::1".into();
        state.limits_gungnir = true;
    }
    state
}

pub fn has_proxy(test: bool) -> bool {
    if test { std::env::var_os("ODIN_PROXY").is_some() } else { !behind_proxy() && WindowsProxy::is_set() }
}

fn read_proxy(test: bool) -> Result<WindowsProxy, Unusable> {
    if test { WindowsProxy::of(&std::env::var("ODIN_PROXY").unwrap_or_default()) } else { WindowsProxy::read() }
}

fn start_relay(test: bool) -> Option<Limiter> {
    let admit = process::only_family(std::process::id(), is_ours);
    let limiter = Limiter::start(Ways::found_later(Box::new(admit), move || read_proxy(test)), Speed::default()).ok()?;
    limiter.set_speed(None);
    Some(limiter)
}

fn start_limiter(speed: Speed) -> Result<Limiter, &'static str> {
    let proxy = WindowsProxy::read().map_err(|trouble| trouble.key())?;
    let admit = process::only_family(std::process::id(), is_ours);
    Limiter::start(Ways::of_windows(Box::new(admit), proxy), speed).map_err(|_| REFUSED)
}

fn without_place(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn documents_in(text: &str) -> impl Iterator<Item = String> {
    let list = text.strip_prefix("url(").and_then(|text| text.strip_suffix(')')).unwrap_or_default();
    list.split(", ").filter(|url| !url.is_empty()).map(|url| without_place(url).to_owned())
}

fn assign(documents: &[(u32, BTreeSet<String>)], tabs: &[(u64, String)]) -> HashMap<u64, u32> {
    let mut found: HashMap<u64, u32> = HashMap::new();
    for (id, url) in tabs {
        let url = without_place(url);
        let homes = documents.iter().filter(|(_, urls)| urls.contains(url)).map(|(pid, _)| *pid);
        if let Some(pid) = homes.min_by_key(|pid| found.values().filter(|taken| *taken == pid).count()) {
            found.insert(*id, pid);
        }
    }
    found
}

fn memory_steps(machine: u64) -> Vec<u64> {
    let most = (machine / MEGABYTE).max(4096);
    (512..=4096).step_by(256).chain((4608..=most).step_by(512)).collect()
}

fn nearest(steps: &[u64], value: u64) -> usize {
    (0..steps.len()).min_by_key(|at| steps[*at].abs_diff(value)).unwrap_or(0)
}

fn top_of(points: impl Iterator<Item = f64>, floor: f64, ceiling: Option<f64>) -> f64 {
    points.fold(floor.max(ceiling.unwrap_or(0.0)), f64::max) * 1.1
}

fn site_name(text: &str) -> Option<String> {
    let text = text.trim();
    let url = if text.contains("://") { Url::parse(text).ok()? } else { Url::parse(&format!("https://{text}")).ok()? };
    let host = url.host_str()?.trim_start_matches("www.").to_owned();
    (host.contains('.') || host == "localhost").then_some(host)
}

fn belongs(host: &str, sites: &[String]) -> bool {
    sites.iter().any(|site| host == site || host.strip_suffix(site.as_str()).is_some_and(|rest| rest.ends_with('.')))
}

fn percent(value: f64) -> String {
    let gap = if matches!(odin_lang::language(), "en" | "ja" | "ko" | "zh") { "" } else { " " };
    format!("{}{gap}%", decimal(value, usize::from(value < 10.0)))
}

fn speed_text(bytes: f64) -> String {
    tf("{size}/s", &[("size", &size_text(bytes.max(0.0) as u64))])
}

fn note(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(Label::new(RichText::new(text).size(12.5).color(look.quiet)).wrap());
}

fn segments<T: Copy + PartialEq>(ui: &mut Ui, choices: &[(T, &'static str)], chosen: T) -> Option<T> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for (value, name) in choices {
            if ui.add(Button::new(t(name)).selected(*value == chosen).min_size(vec2(0.0, 32.0))).clicked() {
                picked = Some(*value);
            }
        }
    });
    picked
}

impl Browser {
    fn handle(&self) -> Option<isize> {
        match self.window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }

    pub fn is_in_sight(&self, page: Page) -> bool {
        !self.features.limits.unseen && self.tabs.iter().enumerate().any(|(index, tab)| tab.page == page && self.is_shown(index))
    }

    pub fn start_limits(&mut self) {
        self.limits_changed();
        self.plan_rest(Instant::now());
        if self.features.limits.relays {
            let (test, later) = (self.test, self.later());
            std::thread::spawn(move || {
                if let Err(trouble) = read_proxy(test) {
                    later(Box::new(move |browser| {
                        browser.features.limits.network_trouble = Some(trouble.key());
                        browser.tell_user(t(PROXY_UNUSABLE).to_owned());
                    }));
                }
            });
        }
    }

    pub fn limits_changed(&mut self) {
        let limits = self.settings.limits.clone();
        self.listen_to_windows();
        let state = &mut self.features.limits;
        state.full &= limits.ram;
        match (&state.limiter, limits.network()) {
            (Some(limiter), speed) => {
                limiter.set_speed(speed);
                if std::mem::replace(&mut state.limits_chromium, speed.is_some()) != speed.is_some()
                    && let Some(link) = &self.chromium
                {
                    link.tell(Order::Proxy { server: self.limiter_address() });
                }
            }
            (None, Some(speed)) if !state.starting && state.network_trouble.is_none() => {
                state.starting = true;
                let later = self.later();
                std::thread::spawn(move || {
                    let limiter = start_limiter(speed);
                    later(Box::new(move |browser| browser.limiter_started(limiter)));
                });
            }
            (None, Some(_)) => {}
            (None, None) => state.network_trouble = None,
        }
        if self.features.limits.graphics != self.settings.graphics {
            self.features.limits.graphics = self.settings.graphics;
            let rate = self.page_rate();
            if let Some(link) = &self.chromium {
                link.tell(Order::Rate { rate });
            }
        }
        if limits.ram || limits.cpu || self.features.limits.works.try_lock().map_or(true, |works| works.wish.is_some()) {
            self.look_by(Instant::now());
        }
        self.plan_rest(Instant::now());
        self.look_around(Instant::now());
    }

    fn limiter_started(&mut self, limiter: Result<Limiter, &'static str>) {
        self.features.limits.starting = false;
        match limiter {
            Ok(limiter) => {
                limiter.set_speed(self.settings.limits.network());
                self.features.limits.limiter = Some(limiter);
                self.features.limits.limits_chromium = self.settings.limits.net;
                if let (Some(link), Some(server)) = (&self.chromium, self.limiter_address()) {
                    link.tell(Order::Proxy { server: Some(server) });
                }
            }
            Err(trouble) => self.features.limits.network_trouble = Some(trouble),
        }
        self.window.request_redraw();
    }

    pub fn limiter_address(&self) -> Option<String> {
        self.way_out().filter(|_| self.settings.limits.net && self.features.limits.network_trouble.is_none())
    }

    pub fn way_out(&self) -> Option<String> {
        self.features.limits.limiter.as_ref().map(|limiter| format!("127.0.0.1:{}", limiter.port()))
    }

    pub fn page_rate(&self) -> u32 {
        let most = match self.settings.graphics {
            Graphics::Full => 144.0,
            Graphics::Capped => 60.0,
            Graphics::Light => 30.0,
        };
        self.screen_rate().round().clamp(30.0, most) as u32
    }

    pub fn holds_frame(&mut self) -> bool {
        let pause = match self.settings.graphics {
            Graphics::Full => return false,
            Graphics::Capped => Duration::from_millis(16),
            Graphics::Light => Duration::from_millis(33),
        };
        let now = Instant::now();
        match self.features.limits.painted.map(|at| at + pause) {
            Some(next) if next > now => {
                self.wake_by(next);
                true
            }
            _ => {
                self.features.limits.painted = Some(now);
                false
            }
        }
    }

    fn look_by(&mut self, at: Instant) {
        let look_at = &mut self.features.limits.look_at;
        let at = look_at.map_or(at, |other| other.min(at));
        *look_at = Some(at);
        self.wake_by(at);
    }

    pub fn tick_limits(&mut self, now: Instant) {
        if self.features.limits.look_at.is_some_and(|at| at <= now) {
            self.features.limits.look_at = None;
            self.measure();
        }
        if self.features.limits.rest_at.is_some_and(|at| at <= now) {
            self.features.limits.rest_at = None;
            let idle = pages::idle(&self.sleepers(), self.settings.snooze_minutes);
            self.rest(idle, &Rest::Quietly);
            let machine = Meter::default().read(&[]).machine;
            if !pages::short_of_memory(&self.sleepers(), &[], &machine, self.settings.snooze_minutes).is_empty() {
                self.measure();
            }
            self.plan_rest(now);
        }
        if self.features.limits.sight_at.is_some_and(|at| at <= now) {
            self.features.limits.sight_at = None;
            self.look_around(now);
        }
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.features.limits.naps).into_iter().partition(|(at, _)| *at <= now);
        self.features.limits.naps = waiting;
        for (_, id) in due {
            self.doze(id);
        }
        let state = &self.features.limits;
        if let Some(at) = [state.look_at, state.rest_at, state.sight_at].into_iter().flatten().chain(state.naps.iter().map(|(at, _)| *at)).min() {
            self.wake_by(at);
        }
    }

    pub fn end_limits(&mut self) {
        let state = &mut self.features.limits;
        for hook in state.hooks.drain(..) {
            unsafe { UnhookWinEvent(hook) };
        }
        state.eased = None;
        if let Ok(mut works) = state.works.try_lock() {
            works.processor = None;
        }
        if state.again
            && !self.test
            && let Ok(program) = std::env::current_exe()
        {
            let mut next = std::process::Command::new(program);
            next.args(["--after", &std::process::id().to_string()]).env("ODIN_PROFILE", &self.profile);
            let _ = system::start_apart(next);
        }
    }

    pub fn start_again(&mut self) {
        if !self.test {
            self.ask_to_quit();
        }
        self.features.limits.again = true;
    }

    pub fn stay_started(&mut self) {
        self.features.limits.again = false;
    }

    pub fn limits_loaded(&mut self, index: usize) {
        let id = self.tabs[index].id;
        self.features.limits.asked.remove(&id);
        if self.features.limits.typed.remove(&id) {
            self.note_typing(index);
        }
        self.plan_rest(Instant::now());
    }

    pub fn note_edit(&mut self, index: usize, edit: Edit) {
        if !matches!(edit, Edit::Copy | Edit::SelectAll) {
            self.note_typing(index);
        }
    }

    pub fn holds_text(&self, id: u64) -> bool {
        self.features.limits.typed.contains(&id)
    }

    pub fn note_typing(&mut self, index: usize) {
        let tab = &self.tabs[index];
        let id = tab.id;
        if tab.view.is_none() || !self.features.limits.typed.insert(id) {
            return;
        }
        self.ask_page(index, TAKES_TEXT, move |browser, answer| {
            if answer.is_some_and(|answer| answer.contains(UNTOUCHED)) {
                browser.features.limits.typed.remove(&id);
            }
        });
    }

    fn measure(&mut self) {
        let state = &mut self.features.limits;
        if std::mem::replace(&mut state.measuring, true) {
            return;
        }
        let (works, wish, later) = (state.works.clone(), self.settings.limits.processor(), self.later());
        std::thread::spawn(move || {
            let reading = works.lock().expect("a look at the processes does not fail").look(wish);
            later(Box::new(move |browser| browser.measured(reading)));
        });
    }

    fn measured(&mut self, reading: Reading) {
        let now = Instant::now();
        let seen = self.is_in_sight(Page::Control);
        let state = &mut self.features.limits;
        state.measuring = false;
        state.refused = self.settings.limits.cpu && (reading.refused || state.refused);
        state.speed = state.limiter.as_mut().filter(|_| state.limits_gungnir && state.limits_chromium).and_then(Limiter::measure);
        if state.reading.as_ref().is_none_or(|last| last.at.elapsed() > TOO_OLD) {
            state.points.clear();
        }
        let (down, up) = match state.speed {
            Some(speed) => (speed.down as f64, speed.up as f64),
            None => (reading.sample.network().unwrap_or(0.0), 0.0),
        };
        state.points.push_back([reading.sample.memory() as f64, reading.sample.processor(), down, up]);
        while state.points.len() > POINTS {
            state.points.pop_front();
        }
        let (sharing, machine, loads) = (reading.sharing, reading.sample.machine, reading.sample.processes.clone());
        state.reading = Some(reading);
        if !self.map_tabs(now) {
            self.memory_known();
        }
        self.relieve(&loads, &machine);
        if seen || sharing {
            self.look_by(now + LOOK);
        } else if self.settings.limits.ram && self.sleepers().iter().any(|page| !page.selected) {
            self.look_by(now + GUARD);
        }
        if seen {
            self.window.request_redraw();
        }
    }

    fn relieve(&mut self, loads: &[Load], machine: &Machine) {
        let pages: Vec<pages::Page> = self.sleepers().into_iter().filter(|page| page.process != 0).collect();
        if let Some(bytes) = self.settings.limits.memory() {
            let relief = pages::over_limit(&pages, loads, bytes);
            self.features.limits.full = relief.full;
            self.rest(relief.sleep, &Rest::Limit);
        }
        let short = pages::short_of_memory(&pages, loads, machine, self.settings.snooze_minutes);
        self.rest(short, &Rest::Quietly);
    }

    fn process_of(&self, tab: &Tab, homes: &HashMap<u64, u32>) -> u32 {
        match &tab.view {
            Some(Web::Chromium(page)) => self.features.limits.chromium.get(&page.id).copied().unwrap_or(0),
            Some(Web::Gungnir(_)) => homes.get(&tab.id).copied().unwrap_or(0),
            None => 0,
        }
    }

    fn homes(&self) -> HashMap<u64, u32> {
        assign(&self.features.limits.documents, &self.gungnir_tabs())
    }

    fn gungnir_tabs(&self) -> Vec<(u64, String)> {
        self.tabs
            .iter()
            .filter(|tab| tab.view.as_ref().is_some_and(|view| view.gungnir().is_some()))
            .map(|tab| (tab.id, without_place(&tab.url).to_owned()))
            .collect()
    }

    fn never_sleeps(&self, tab: &Tab) -> bool {
        let host = Url::parse(&tab.url).ok().and_then(|url| url.host_str().map(str::to_owned));
        host.is_some_and(|host| belongs(&host, &self.settings.never_sleep))
    }

    fn awake_pages(&self) -> Vec<pages::Page> {
        let homes = self.homes();
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.page == Page::Web && tab.view.is_some())
            .map(|(index, tab)| pages::Page {
                id: tab.id,
                kind: if tab.panel.is_some() { pages::Kind::Panel } else { pages::Kind::Tab },
                process: self.process_of(tab, &homes),
                idle: tab.used.elapsed(),
                selected: self.is_shown(index),
                pinned: tab.pinned,
                audible: tab.audible || self.is_popped(index),
                had_sound: tab.media,
                loading: tab.loading,
                small_window: self.is_popped(index),
                capturing: self.allows(&tab.url, Permission::Camera) || self.allows(&tab.url, Permission::Microphone),
                may_notify: self.allows(&tab.url, Permission::Notifications),
                typed: self.features.limits.typed.contains(&tab.id),
                sent: self.sent(tab),
                ..pages::Page::default()
            })
            .collect()
    }

    fn sleepers(&self) -> Vec<pages::Page> {
        let mut pages = self.awake_pages();
        pages.retain(|page| self.place(page.id).is_some_and(|index| !self.never_sleeps(&self.tabs[index])));
        pages
    }

    pub fn plan_rest(&mut self, now: Instant) {
        let wanted = self.settings.snooze_minutes > 0 && self.sleepers().iter().any(pages::Page::may_sleep);
        self.features.limits.rest_at = wanted.then(|| self.features.limits.rest_at.unwrap_or(now + REST_CHECK));
        if let Some(at) = self.features.limits.rest_at {
            self.wake_by(at);
        }
        if self.settings.limits.ram && self.features.limits.look_at.is_none() {
            self.look_by(now + GUARD);
        }
    }

    fn rest(&mut self, ids: Vec<u64>, why: &Rest) {
        for id in ids {
            let Some(index) = self.place(id).filter(|index| self.can_sleep(*index)) else {
                continue;
            };
            if !self.features.limits.asked.insert(id) {
                continue;
            }
            let why = why.clone();
            self.ask_page(index, LOOK_FOR_TEXT, move |browser, answer| {
                browser.features.limits.asked.remove(&id);
                match answer {
                    Some(answer) if answer.contains(UNTOUCHED) => {}
                    Some(_) => {
                        browser.features.limits.typed.insert(id);
                        return;
                    }
                    None => return,
                }
                let may_sleep = browser.awake_pages().iter().any(|page| page.id == id && page.may_sleep());
                if !may_sleep || !browser.place(id).is_some_and(|index| browser.put_to_sleep(index)) {
                    return;
                }
                match why {
                    Rest::Quietly => {}
                    Rest::Limit => browser.features.limits.slept += 1,
                    Rest::Told(count) => {
                        count.set(count.get() + 1);
                        browser.tell_user(n(count.get(), "1 tab asleep", "{n} tabs asleep"));
                    }
                }
            });
        }
    }

    pub fn sleep_others(&mut self, but: u64) {
        let others = self.awake_pages().into_iter().filter(|page| page.kind == pages::Kind::Tab && page.id != but && page.may_sleep());
        let ids = others.map(|page| page.id).collect();
        self.rest(ids, &Rest::Told(Rc::default()));
    }

    pub fn sleep_by_hand(&mut self, id: u64) {
        let Some(index) = self.place(id).filter(|index| self.can_sleep(*index)) else {
            return;
        };
        if self.features.limits.typed.contains(&id) {
            self.features.limits.doubt = Some(id);
            self.window.request_redraw();
            return;
        }
        let until = Instant::now() + ANSWERS;
        self.features.limits.naps.push((until, id));
        self.wake_by(until);
        self.ask_page(index, LOOK_FOR_TEXT, move |browser, answer| {
            let naps = &mut browser.features.limits.naps;
            let waits = naps.iter().any(|(_, other)| *other == id);
            naps.retain(|(_, other)| *other != id);
            if waits && answer.is_some_and(|answer| !answer.contains(UNTOUCHED)) {
                browser.features.limits.typed.insert(id);
                browser.features.limits.doubt = Some(id);
            } else if waits {
                browser.doze(id);
            }
        });
    }

    fn doze(&mut self, id: u64) {
        if let Some(index) = self.place(id) {
            self.put_to_sleep(index);
        }
        if self.is_in_sight(Page::Control) {
            self.look_by(Instant::now() + SETTLED);
        }
    }

    pub fn draw_limits_popup(&mut self, ui: &mut Ui) {
        let Some(id) = self.features.limits.doubt else {
            return;
        };
        let look = self.look;
        let shown = Modal::new(Id::new("sleep-question")).frame(dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(360.0);
            ui.add(Label::new(RichText::new(t("Put this tab to sleep?")).font(FontId::new(17.0, fonts::strong()))).wrap());
            ui.add_space(6.0);
            note(ui, &look, t("You typed something in it. The page loads again when you return, and the text may be lost."));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let sure = ui.add(Button::new(RichText::new(t("Put to sleep")).color(look.danger)).min_size(vec2(0.0, 30.0)));
                self.remember_place("doze", sure.rect);
                let no = ui.add(Button::new(t("Cancel")).min_size(vec2(0.0, 30.0)));
                self.remember_place("stay", no.rect);
                if no.clicked() {
                    ui.close();
                }
                sure.clicked()
            })
            .inner
        });
        if shown.inner {
            self.actions.push(Action::Do(Box::new(move |browser| browser.doze(id))));
        }
        if shown.inner || shown.should_close() {
            self.features.limits.doubt = None;
        }
    }

    pub fn chromium_process(&mut self, page: u64, pid: u32) {
        let alive: HashSet<u64> = self.tabs.iter().filter_map(|tab| tab.view.as_ref()?.chromium().map(|page| page.id)).collect();
        let state = &mut self.features.limits;
        state.chromium.retain(|page, _| alive.contains(page));
        state.sending.retain(|page, _| alive.contains(page));
        state.chromium.insert(page, pid);
    }

    pub fn chromium_sends(&mut self, page: u64, files: i32) {
        let (count, at) = self.features.limits.sending.entry(page).or_insert((0, Instant::now()));
        (*count, *at) = ((*count + files).max(0), Instant::now());
    }

    pub fn page_sends(&mut self, index: usize) {
        self.features.limits.sent.insert(self.tabs[index].id, Instant::now());
    }

    fn sent(&self, tab: &Tab) -> Option<Duration> {
        let state = &self.features.limits;
        match &tab.view {
            Some(Web::Chromium(page)) => state.sending.get(&page.id).map(|(count, at)| if *count > 0 { Duration::ZERO } else { at.elapsed() }),
            _ => state.sent.get(&tab.id).map(Instant::elapsed),
        }
    }

    pub fn with_memory(&mut self, job: impl FnOnce(&mut Browser) + 'static) {
        self.features.limits.after.push(Box::new(job));
        self.measure();
    }

    fn memory_known(&mut self) {
        for job in std::mem::take(&mut self.features.limits.after) {
            job(self);
        }
    }

    pub fn memory_by_tab(&self) -> Vec<(u64, u32, u64)> {
        let homes = self.homes();
        let loads = self.features.limits.reading.iter().flat_map(|reading| &reading.sample.processes);
        let memory: HashMap<u32, u64> = loads.map(|load| (load.pid, load.memory)).collect();
        let known = self.tabs.iter().map(|tab| (tab.id, self.process_of(tab, &homes)));
        known.filter_map(|(id, pid)| Some((id, pid, *memory.get(&pid)?))).collect()
    }

    fn map_tabs(&mut self, now: Instant) -> bool {
        if !self.is_in_sight(Page::Control) && !self.settings.limits.ram && self.features.limits.after.is_empty() {
            return false;
        }
        let tabs = self.gungnir_tabs();
        let state = &mut self.features.limits;
        let mut pids: Vec<u32> = state.reading.iter().flat_map(|reading| &reading.parts).filter(|(_, part)| **part == Part::Page).map(|(pid, _)| *pid).collect();
        pids.sort_unstable();
        let same = state.mapped.as_ref().is_some_and(|(at, old_pids, old_tabs)| *old_pids == pids && (*old_tabs == tabs || *at + NEW_MAP > now));
        if same || tabs.is_empty() {
            return false;
        }
        state.mapped = Some((now, pids, tabs));
        let later = self.later();
        let answer = GenericCallback::new(move |result: Result<servo::profile_traits::mem::MemoryReportResult, _>| {
            let Ok(result) = result else { return };
            let documents = result
                .results
                .iter()
                .filter(|process| !process.is_main_process)
                .map(|process| (process.pid, process.reports.iter().filter_map(|report| report.path.first()).flat_map(|text| documents_in(text)).collect()))
                .collect();
            later(Box::new(move |browser| {
                browser.features.limits.documents = documents;
                browser.memory_known();
                browser.window.request_redraw();
            }));
        });
        let Ok(answer) = answer else {
            return false;
        };
        self.servo.create_memory_report(answer);
        true
    }

    fn listen_to_windows(&mut self) {
        let wanted = self.settings.quiet_background && !self.test;
        let hooks = &mut self.features.limits.hooks;
        if wanted && hooks.is_empty() {
            LISTENER.set(Some(self.proxy.clone()));
            for (first, last) in [(FOREGROUND, FOREGROUND), (MOVED, MOVED), (MINIMISING, MINIMISED_END)] {
                hooks.push(unsafe { SetWinEventHook(first, last, 0, heard, 0, 0, 0) });
            }
        } else if !wanted {
            for hook in hooks.drain(..) {
                unsafe { UnhookWinEvent(hook) };
            }
        }
    }

    fn is_downloading(&self) -> bool {
        self.features.downloads.list.as_ref().is_some_and(|list| list.summary().active > 0)
    }

    fn look_around(&mut self, now: Instant) {
        let hidden = if self.test {
            std::env::var_os("ODIN_UNSEEN").is_some()
        } else {
            self.handle().is_some_and(|window| !screen::is_in_sight(window))
        };
        let unseen = hidden && self.settings.quiet_background;
        let me = std::process::id();
        let pages = self.awake_pages();
        let downloading = self.is_downloading();
        let state = &mut self.features.limits;
        let came_back = state.unseen && !unseen;
        state.unseen = unseen;
        let scene = Scene { unseen, downloading, pages: &pages, processes: &[me] };
        let orders = state.quiet.look(now, &scene);
        if let Some(at) = orders.again {
            state.sight_at = Some(state.sight_at.filter(|other| *other > now).map_or(at, |other| other.min(at)));
            self.wake_by(at);
        }
        for id in orders.freeze {
            self.freeze(id, true);
        }
        for id in orders.thaw {
            self.freeze(id, false);
        }
        self.step_back(orders.step_back, orders.trim);
        if came_back {
            self.window.request_redraw();
        }
    }

    fn freeze(&mut self, id: u64, frozen: bool) {
        if frozen { self.features.limits.frozen.insert(id) } else { self.features.limits.frozen.remove(&id) };
        let Some(index) = self.place(id) else {
            return;
        };
        let shown = self.is_shown(index);
        let Some(view) = &self.tabs[index].view else {
            return;
        };
        if frozen && shown {
            view.hide();
        }
        if let Web::Chromium(page) = view {
            page.tell(Order::Freeze { page: page.id, frozen });
        }
        if !frozen && shown {
            view.show();
        }
    }

    fn step_back(&mut self, back: bool, trim: Vec<u32>) {
        let state = &mut self.features.limits;
        if !back {
            state.eased = None;
        }
        let ease = back && state.eased.is_none() && !state.easing;
        if !ease && trim.is_empty() {
            return;
        }
        state.easing |= ease;
        let later = self.later();
        std::thread::spawn(move || {
            let me = std::process::id();
            let all = process::family(me, is_ours);
            if ease {
                let eased = Eased::new(&all);
                later(Box::new(move |browser| {
                    browser.features.limits.easing = false;
                    if browser.features.limits.quiet.is_settled() {
                        browser.features.limits.eased = Some(eased);
                    }
                }));
            }
            process::trim(if trim.contains(&me) { &all } else { &trim });
        });
    }

    fn remember_place(&mut self, name: impl Into<String>, place: Rect) {
        self.features.limits.places.insert(name.into(), place.center().into());
    }

    pub fn draw_limits(&mut self, ui: &mut Ui, narrow: bool) {
        self.features.limits.places.clear();
        if !self.features.limits.measuring && self.features.limits.look_at.is_none_or(|at| at > Instant::now() + LOOK) {
            self.look_by(Instant::now());
        }
        self.find_cards();
        self.column(ui, |this, ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            heading(ui, t("Control"));
            this.draw_charts(ui);
            this.draw_counts(ui);
            let mut settings = this.settings.clone();
            this.draw_three_limits(ui, &mut settings);
            this.draw_hot_tabs(ui, narrow);
            this.draw_rest(ui, &mut settings);
            this.draw_graphics(ui, &mut settings);
            if settings != this.settings {
                this.actions.push(Action::Change(settings));
            }
        });
    }

    fn find_cards(&mut self) {
        if std::mem::replace(&mut self.features.limits.asked_cards, true) {
            return;
        }
        let later = self.later();
        std::thread::spawn(move || {
            let cards = Arc::new(odin_control::graphics::cards());
            later(Box::new(move |browser| {
                browser.features.limits.cards = Some(cards);
                browser.window.request_redraw();
            }));
        });
    }

    fn draw_charts(&mut self, ui: &mut Ui) {
        let look = self.look;
        let limits = &self.settings.limits;
        let state = &self.features.limits;
        let sample = state.reading.as_ref().map(|reading| &reading.sample);
        let points = |at: usize| state.points.iter().map(|point| point[at]).collect::<Vec<f64>>();
        let last = |at: usize| state.points.back().map(|point| point[at]);
        let waiting = || "–".to_owned();
        let whole = sample.map_or(0, |sample| sample.machine.memory);
        let speed = limits.network();
        let mut charts = vec![
            ("Memory", last(0).map_or_else(waiting, |bytes| size_text(bytes as u64)), tf("of {size}", &[("size", &size_text(whole))]), points(0), (512 * MEGABYTE) as f64, limits.memory().map(|bytes| bytes as f64)),
            ("Processor", last(1).map_or_else(waiting, percent), t("of the whole processor").to_owned(), points(1), 5.0, limits.processor()),
        ];
        let floor = 200.0 * 1024.0;
        if state.speed.is_some() {
            charts.push(("Download", last(2).map_or_else(waiting, speed_text), String::new(), points(2), floor, speed.map(|speed| speed.down as f64)));
            charts.push(("Upload", last(3).map_or_else(waiting, speed_text), String::new(), points(3), floor, speed.map(|speed| speed.up as f64)));
        } else {
            let measured = sample.is_some_and(|sample| sample.network().is_some());
            let value = last(2).filter(|_| measured).map_or_else(waiting, speed_text);
            charts.push(("Network", value, t("down and up together").to_owned(), points(2), floor, None));
        }
        let gap = 10.0;
        let columns = if ui.available_width() < 430.0 { 1 } else if ui.available_width() < 640.0 { 2 } else { charts.len() };
        let size = vec2((ui.available_width() - gap * (columns - 1) as f32) / columns as f32, if columns == 1 { 92.0 } else { 118.0 });
        for row in charts.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (name, value, under, points, floor, ceiling) in row {
                    let (area, response) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect(area, look.corners(), look.surface, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
                    let inside = area.shrink(12.0);
                    let label = line(ui, t(name), 12.5, look.quiet, inside.width());
                    ui.painter().galley(inside.min, label, look.quiet);
                    let big = ui.painter().layout_no_wrap(value.clone(), FontId::new(19.0, fonts::strong()), look.ink);
                    let end = inside.min.x + big.size().x;
                    let base = inside.min.y + 17.0;
                    ui.painter().galley(pos2(inside.min.x, base), big, look.ink);
                    let rest = ui.painter().layout_no_wrap(under.clone(), FontId::proportional(12.0), look.quiet);
                    if rest.size().x <= inside.max.x - end - 8.0 {
                        ui.painter().galley(pos2(end + 8.0, base + 7.0), rest, look.quiet);
                    }
                    let graph = Rect::from_min_max(pos2(inside.min.x, base + 30.0), inside.max);
                    let top = top_of(points.iter().copied(), *floor, *ceiling);
                    let height = |value: f64| graph.max.y - (value / top) as f32 * graph.height();
                    let step = graph.width() / (POINTS - 1) as f32;
                    let from = graph.max.x - step * points.len().saturating_sub(1) as f32;
                    let path: Vec<_> = points.iter().enumerate().map(|(at, value)| pos2(from + step * at as f32, height(*value))).collect();
                    ui.painter().hline(graph.x_range(), graph.max.y, Stroke::new(1.0_f32, look.line));
                    if let Some(ceiling) = ceiling {
                        let at = height(*ceiling);
                        ui.painter().extend(Shape::dashed_line(&[pos2(graph.min.x, at), pos2(graph.max.x, at)], Stroke::new(1.0_f32, look.quiet), 4.0, 4.0));
                    }
                    if path.len() > 1 {
                        ui.painter().line(path, Stroke::new(1.5_f32, look.accent));
                    }
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{}: {value} {under}", t(name))));
                }
            });
        }
    }

    fn draw_counts(&mut self, ui: &mut Ui) {
        let look = self.look;
        let state = &self.features.limits;
        let asleep = self.tabs.iter().filter(|tab| tab.page == Page::Web && tab.view.is_none() && !tab.url.is_empty() && tab.broken.is_none()).count() as u64;
        let mut parts = Vec::new();
        if let Some(reading) = &state.reading {
            parts.push(n(reading.sample.processes.len() as u64, "{n} process", "{n} processes"));
        }
        if asleep > 0 {
            parts.push(n(asleep, "{n} tab asleep", "{n} tabs asleep"));
        }
        if state.slept > 0 {
            parts.push(n(state.slept, "{n} put to sleep by the memory limit", "{n} put to sleep by the memory limit"));
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            for part in parts {
                ui.label(RichText::new(part).size(12.5).color(look.quiet));
            }
        });
        if state.full {
            ui.add(Label::new(RichText::new(t(MEMORY_FULL)).color(look.danger)).wrap());
        }
    }

    fn rows(&self) -> Vec<Row> {
        let Some(reading) = &self.features.limits.reading else {
            return Vec::new();
        };
        let homes = self.homes();
        let load = |pid: u32| reading.sample.processes.iter().find(|load| load.pid == pid);
        let awake: Vec<(usize, &Tab, u32)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.page == Page::Web && tab.view.is_some())
            .map(|(index, tab)| (index, tab, self.process_of(tab, &homes)))
            .collect();
        let mut rows = Vec::new();
        for (index, tab, pid) in &awake {
            let sharing = awake.iter().filter(|(_, _, other)| *pid != 0 && other == pid).count().saturating_sub(1) as u64;
            let host = Url::parse(&tab.url).ok().and_then(|url| url.host_str().map(|host| host.trim_start_matches("www.").to_owned()));
            let mut under: Vec<String> = host.into_iter().collect();
            if tab.panel.is_some() {
                under.push(t("Side panel").into());
            }
            if tab.audible {
                under.push(t("plays sound").into());
            }
            if sharing > 0 {
                under.push(n(sharing, "shares its process with {n} other page", "shares its process with {n} other pages"));
            }
            rows.push(Row {
                who: Who::Tab(tab.id),
                title: tab.name(),
                under: under.join(" · "),
                icon: tab.icon.as_ref().map(egui::TextureHandle::id),
                part: None,
                open: self.is_shown(*index),
                processor: load(*pid).map_or(0.0, |load| load.processor),
                memory: load(*pid).map_or(0, |load| load.memory),
            });
        }
        let known: HashSet<u32> = awake.iter().map(|(_, _, pid)| *pid).collect();
        for load in reading.sample.processes.iter().filter(|load| !known.contains(&load.pid)) {
            let part = reading.parts.get(&load.pid).copied().unwrap_or(Part::Helper);
            rows.push(Row {
                who: Who::Process(load.pid),
                title: t(part.key()).into(),
                under: String::new(),
                icon: None,
                part: Some(part),
                open: false,
                processor: load.processor,
                memory: load.memory,
            });
        }
        rows
    }

    fn draw_hot_tabs(&mut self, ui: &mut Ui, narrow: bool) {
        let look = self.look;
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Hot tabs")).font(FontId::new(16.0, fonts::strong())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (sort, name) in [(SortBy::Processor, "Processor"), (SortBy::Memory, "Memory")] {
                    let choice = ui.add(Button::new(t(name)).selected(self.features.limits.sort == sort).min_size(vec2(0.0, 28.0)));
                    self.remember_place(format!("sort-{sort:?}").to_lowercase(), choice.rect);
                    if choice.clicked() {
                        self.features.limits.sort = sort;
                        self.features.limits.order.clear();
                    }
                }
                if !narrow {
                    ui.label(RichText::new(t("Sort by")).size(12.5).color(look.quiet));
                }
            });
        });
        let mut rows = self.rows();
        if rows.is_empty() {
            note(ui, &look, t("Measuring…"));
            return;
        }
        let sort = self.features.limits.sort;
        rows.sort_by(|a, b| match sort {
            SortBy::Memory => b.memory.cmp(&a.memory),
            SortBy::Processor => b.processor.total_cmp(&a.processor).then(b.memory.cmp(&a.memory)),
        });
        let hovered = self.features.limits.list.is_some_and(|list| ui.rect_contains_pointer(list));
        if hovered {
            let order = &self.features.limits.order;
            rows.sort_by_key(|row| order.iter().position(|who| *who == row.who).unwrap_or(usize::MAX));
        }
        self.features.limits.order = rows.iter().map(|row| row.who).collect();
        let top = match sort {
            SortBy::Memory => rows.iter().map(|row| row.memory as f64).fold(100.0 * MEGABYTE as f64, f64::max),
            SortBy::Processor => rows.iter().map(|row| row.processor).fold(5.0, f64::max),
        };
        let from = ui.cursor().min;
        ui.spacing_mut().item_spacing.y = 2.0;
        for row in &rows {
            let share = match sort {
                SortBy::Memory => row.memory as f64,
                SortBy::Processor => row.processor,
            } / top;
            ui.push_id(row.who, |ui| self.draw_row(ui, row, share as f32, narrow));
        }
        self.features.limits.list = Some(Rect::from_min_max(from, pos2(from.x + ui.available_width(), ui.cursor().min.y)));
        ui.spacing_mut().item_spacing.y = 8.0;
    }

    fn draw_row(&mut self, ui: &mut Ui, row: &Row, share: f32, narrow: bool) {
        let look = self.look;
        let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        if !ui.is_rect_visible(area) {
            return;
        }
        let over = ui.rect_contains_pointer(area);
        ui.painter().rect_filled(area, look.small_corners(), if over { look.hover } else { look.surface });
        let bar = Rect::from_min_size(pos2(area.min.x + 12.0, area.max.y - 4.0), vec2((area.width() - 24.0) * share.clamp(0.0, 1.0), 2.0));
        ui.painter().rect_filled(bar, 1.0, blend(look.line, look.accent, if row.part.is_none() { 0.8 } else { 0.25 }));
        let icon = pos2(area.min.x + 22.0, area.center().y);
        match (row.icon, row.part) {
            (Some(texture), _) => {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(texture, Rect::from_center_size(icon, vec2(16.0, 16.0)), whole, egui::Color32::WHITE);
            }
            (None, None) => draw::icon(ui.painter(), "globe", icon, 16.0, look.quiet),
            (None, Some(part)) => {
                let name = match part {
                    Part::Odin => "app-window",
                    Part::Graphics => "monitor",
                    Part::Network => "wifi",
                    Part::Sound => "volume-2",
                    Part::Page | Part::Helper => "cpu",
                };
                draw::icon(ui.painter(), name, icon, 16.0, look.quiet);
            }
        }
        let tools = matches!(row.who, Who::Tab(_)) && (!narrow || over);
        let numbers = !(narrow && tools);
        let mut right = area.max.x - 10.0;
        if let (Who::Tab(id), true) = (row.who, tools) {
            for (name, hint, enabled) in [
                ("x", "Close", true),
                ("rotate-cw", "Reload", true),
                ("moon", if row.open { "An open tab cannot sleep" } else { "Put to sleep" }, !row.open),
            ] {
                let place = Rect::from_center_size(pos2(right - 13.0, area.center().y), vec2(26.0, 26.0));
                right -= 28.0;
                self.remember_place(format!("{name}-{id}"), place);
                if button(ui, &look, place, name, enabled, t(hint)).clicked() {
                    self.actions.push(Action::Do(Box::new(move |browser| browser.hot_tab(id, name))));
                }
            }
            right -= 8.0;
        } else if !narrow {
            right -= 92.0;
        }
        if numbers {
            for (text, width) in [(size_text(row.memory), 74.0), (percent(row.processor), 56.0)] {
                ui.painter().text(pos2(right, area.center().y), Align2::RIGHT_CENTER, text, FontId::proportional(13.0), look.ink);
                right -= width;
            }
        }
        let left = area.min.x + 40.0;
        self.fonts.for_text(ui.ctx(), &row.title);
        let title = line(ui, &row.title, 13.5, look.ink, right - left);
        let above = if row.under.is_empty() { area.center().y - title.size().y / 2.0 } else { area.min.y + 6.0 };
        ui.painter().galley(pos2(left, above), title, look.ink);
        if !row.under.is_empty() {
            let under = line(ui, &row.under, 11.5, look.quiet, right - left);
            ui.painter().galley(pos2(left, area.min.y + 24.0), under, look.quiet);
        }
        let told = format!("{} {} {}", row.title, percent(row.processor), size_text(row.memory));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &told));
    }

    fn hot_tab(&mut self, id: u64, what: &str) {
        let Some(index) = self.place(id) else {
            return;
        };
        match what {
            "x" => self.ask_to_close(index),
            "moon" => self.sleep_by_hand(id),
            _ => {
                if let Some(view) = &self.tabs[index].view {
                    view.reload(false);
                }
            }
        }
        self.look_by(Instant::now() + SETTLED);
    }

    fn draw_three_limits(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        section(ui, t("Limits"));
        let mut limits = self.features.limits.dragged.take().unwrap_or_else(|| settings.limits.clone());
        let mut held = false;
        let font = FontId::proportional(12.5);
        let names = [t("At most"), t("Download"), t("Upload")];
        let wide = names.map(|name| ui.painter().layout_no_wrap(name.into(), font.clone(), look.quiet).size().x).into_iter().fold(0.0, f32::max);
        let mut slide = |this: &mut Self, ui: &mut Ui, name: &str, label: &str, steps: &[u64], value: &mut u64, text: fn(u64) -> String| {
            let mut at = nearest(steps, *value);
            ui.horizontal(|ui| {
                let (place, _) = ui.allocate_exact_size(vec2(wide, 20.0), Sense::hover());
                ui.painter().text(place.left_center(), Align2::LEFT_CENTER, label, font.clone(), look.quiet);
                ui.spacing_mut().slider_width = (ui.available_width() - 110.0).clamp(80.0, 320.0);
                let response = ui.add(Slider::new(&mut at, 0..=steps.len() - 1).show_value(false));
                this.remember_place(name, response.rect);
                if response.changed() {
                    *value = steps[at];
                }
                held |= response.is_pointer_button_down_on();
                ui.label(text(steps[at]));
            });
        };
        let machine = self.features.limits.reading.as_ref().map_or(0, |reading| reading.sample.machine.memory);

        let ram = switch(ui, &mut limits.ram, t("Memory limit"));
        self.remember_place("ram", ram.rect);
        note(ui, &look, t("Above it, the tabs you have not looked at for the longest time are put to sleep. The tab in front, pinned tabs, tabs with sound and tabs with text you typed are never touched."));
        if limits.ram {
            slide(self, ui, "ram-size", t("At most"), &memory_steps(machine), &mut limits.ram_mb, |mb| size_text(mb * MEGABYTE));
        }
        ui.add_space(6.0);
        let cpu = switch(ui, &mut limits.cpu, t("Processor limit"));
        self.remember_place("cpu", cpu.rect);
        note(ui, &look, t("Odin never gets more than this share of the whole processor. Pages may feel slower."));
        if limits.cpu {
            let mut value = limits.cpu_percent.into();
            slide(self, ui, "cpu-size", t("At most"), &CPU_STEPS, &mut value, |share| percent(share as f64));
            limits.cpu_percent = value as u8;
            if self.features.limits.refused {
                ui.colored_label(look.danger, t(REFUSED));
            }
        }
        ui.add_space(6.0);
        let net = switch(ui, &mut limits.net, t("Network limit"));
        self.remember_place("net", net.rect);
        note(ui, &look, t("For everything together: pages, videos and downloads. Connections that are already open keep their speed until they end. Calls and sites on this computer are not limited."));
        if limits.net {
            let text = |kilobytes: u64| speed_text((kilobytes * 1024) as f64);
            slide(self, ui, "net-down", t("Download"), &SPEEDS, &mut limits.net_down, text);
            slide(self, ui, "net-up", t("Upload"), &SPEEDS, &mut limits.net_up, text);
        }
        if held {
            self.features.limits.dragged = Some(limits);
        } else {
            settings.limits = limits;
        }
        if let Some(trouble) = self.features.limits.network_trouble.filter(|_| settings.limits.net) {
            ui.colored_label(look.danger, t(trouble));
        } else if self.settings.limits.net && !self.features.limits.limits_gungnir {
            let usual = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 28.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Some pages follow the network limit only after Odin starts again.")).size(12.5).color(look.accent));
                if !self.private {
                    let again = ui.add(Button::new(t("Restart now")).min_size(vec2(0.0, 28.0)));
                    self.remember_place("again", again.rect);
                    if again.clicked() {
                        self.actions.push(Action::Do(Box::new(|browser| browser.start_again())));
                    }
                }
            });
            ui.spacing_mut().interact_size.y = usual;
        }
    }

    pub fn draw_rest(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        section(ui, t("Put unused tabs to sleep"));
        if let Some(minutes) = segments(ui, &NAPS, settings.snooze_minutes) {
            settings.snooze_minutes = minutes;
        }
        note(ui, &look, t("Frees memory. The page loads again when you return. Tabs with sound, pinned tabs and tabs you typed something in stay awake. When the computer runs short of memory, tabs fall asleep sooner."));
        ui.add_space(6.0);
        ui.label(t("Sites whose tabs never sleep"));
        let mut gone = None;
        ui.horizontal_wrapped(|ui| {
            for site in &settings.never_sleep {
                self.fonts.for_text(ui.ctx(), site);
                Frame::new().fill(look.surface).stroke(Stroke::new(1.0_f32, look.line)).corner_radius(8.0).inner_margin(egui::Margin { left: 10, right: 2, top: 4, bottom: 4 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(site);
                    let (place, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    ui.push_id(site, |ui| {
                        if button(ui, &look, place, "x", true, t("Remove")).clicked() {
                            gone = Some(site.clone());
                        }
                    });
                });
            }
        });
        if let Some(gone) = gone {
            settings.never_sleep.retain(|site| *site != gone);
        }
        let mut text = std::mem::take(&mut self.features.limits.awake_site);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 110.0).clamp(120.0, 320.0);
            let mut entered = false;
            field(&look).show(ui, |ui| {
                let edit = TextEdit::singleline(&mut text).id(Id::new("awake-site")).frame(Frame::NONE).desired_width(width - 30.0).hint_text(t("Address of a site, like example.com"));
                let edit = ui.add(edit);
                self.remember_place("awake-site", edit.rect);
                entered = edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
            if (quiet_button(ui, t("Add")) || entered)
                && let Some(site) = site_name(&text)
            {
                if !settings.never_sleep.contains(&site) {
                    settings.never_sleep.push(site);
                    settings.never_sleep.sort();
                }
                text.clear();
            }
        });
        self.features.limits.awake_site = text;
        section(ui, t("In the background"));
        let quiet = switch(ui, &mut settings.quiet_background, t("Quiet background"));
        self.remember_place("quiet", quiet.rect);
        note(ui, &look, t("When Odin is minimised or covered, pages without sound stop and Odin steps behind other programs. Music, calls and downloads go on, and so do sites that may send you notifications."));
    }

    pub fn draw_graphics(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        section(ui, t("Graphics"));
        if let Some(graphics) = segments(ui, &RATES, settings.graphics) {
            settings.graphics = graphics;
        }
        note(ui, &look, t("How often pages are drawn. Fewer pictures spare the graphics card and the battery; films and games look less smooth."));
        if let Some(cards) = self.features.limits.cards.as_ref().filter(|cards| !cards.is_empty()) {
            note(ui, &look, &tf("In this computer: {names}.", &[("names", &cards.join(", "))]));
        }
    }

    pub fn limits_facts(&self) -> serde_json::Value {
        let state = &self.features.limits;
        let rows: Vec<serde_json::Value> = self
            .rows()
            .iter()
            .map(|row| {
                serde_json::json!({
                    "id": if let Who::Tab(id) = row.who { Some(id) } else { None }, "title": row.title, "under": row.under, "memory": row.memory, "processor": row.processor, "open": row.open,
                    "tab": matches!(row.who, Who::Tab(_)), "part": row.part.map(|part| format!("{part:?}")),
                })
            })
            .collect();
        serde_json::json!({
            "memory": state.reading.as_ref().map(|reading| reading.sample.memory()),
            "processor": state.reading.as_ref().map(|reading| reading.sample.processor()),
            "processes": state.reading.as_ref().map(|reading| reading.sample.processes.len()),
            "points": state.points.len(),
            "watching": state.look_at.is_some() || state.measuring,
            "resting": state.rest_at.is_some(),
            "rows": rows,
            "limiter": state.limiter.as_ref().map(Limiter::port),
            "limits_gungnir": state.limits_gungnir,
            "network_trouble": state.network_trouble,
            "refused": state.refused,
            "full": state.full,
            "slept": state.slept,
            "cards": state.cards.as_deref(),
            "unseen": state.unseen,
            "frozen": state.frozen.len(),
            "stepped_back": state.eased.is_some(),
            "rate": self.page_rate(),
            "again": state.again,
            "typed": state.typed.iter().collect::<Vec<_>>(),
            "doubt": state.doubt,
            "places": state.places,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn documents(list: &[(u32, &[&str])]) -> Vec<(u32, BTreeSet<String>)> {
        list.iter().map(|(pid, urls)| (*pid, urls.iter().map(|url| (*url).to_owned()).collect())).collect()
    }

    #[test]
    fn a_tab_finds_its_process() {
        let documents = documents(&[(1, &["https://a.example/"]), (2, &["https://a.example/", "https://ads.example/"]), (3, &["https://b.example/x"])]);
        let tabs = [(10, "https://a.example/".to_owned()), (11, "https://a.example/#top".to_owned()), (12, "https://b.example/x".to_owned()), (13, "https://c.example/".to_owned())];
        let homes = assign(&documents, &tabs);
        assert_eq!((homes.get(&10), homes.get(&11), homes.get(&12), homes.get(&13)), (Some(&1), Some(&2), Some(&3), None));
    }

    #[test]
    fn pages_of_one_process_are_all_found() {
        let found: Vec<String> = documents_in("url(https://a.example/#x, https://b.example/)").collect();
        assert_eq!(found, ["https://a.example/", "https://b.example/"]);
        assert_eq!(documents_in("explicit").count(), 0);
        let documents = documents(&[(7, &["https://a.example/", "https://b.example/"])]);
        let homes = assign(&documents, &[(1, "https://a.example/".to_owned()), (2, "https://b.example/".to_owned())]);
        assert_eq!(homes, HashMap::from([(1, 7), (2, 7)]));
    }

    #[test]
    fn a_site_that_never_sleeps_covers_what_is_below_it() {
        assert_eq!(site_name("https://www.example.com/x").as_deref(), Some("example.com"));
        assert_eq!(site_name("example.com").as_deref(), Some("example.com"));
        assert_eq!(site_name("no site"), None);
        let sites = ["example.com".to_owned()];
        assert!(belongs("mail.example.com", &sites) && belongs("example.com", &sites));
        assert!(!belongs("notexample.com", &sites));
    }

    #[test]
    fn sliders_start_at_the_nearest_step() {
        let steps = memory_steps(8 << 30);
        assert_eq!((steps[0], *steps.last().unwrap()), (512, 8192));
        assert_eq!(steps[nearest(&steps, 2000)], 2048);
        assert_eq!(CPU_STEPS[nearest(&CPU_STEPS, 41)], 40);
        assert_eq!(top_of([1.0, 9.0].into_iter(), 5.0, Some(20.0)), 22.0);
    }
}
