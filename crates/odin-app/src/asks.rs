use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{FontId, Id, Label, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use euclid::Scale;
use odin_downloads::{Answer, Choice, Decision, Permission, Permissions, SiteInfo, WANTS, site_info, wishes};
use odin_lang::{t, tf};
use odin_link::{News, Order, Spot};
use servo::{ContextMenu, ContextMenuElementInformationFlags, CreateNewWebViewRequest, NavigationRequest, PermissionFeature, PermissionRequest, WebResourceLoad, WebView, WebViewDelegate, WebViewId};
use url::Url;

use crate::address;
use crate::browser::{Action, Browser, Page, Rename, UserEvent};
use crate::chromium::Question;
use crate::draw;
use crate::fallback::{Broken, Control};
use crate::fonts;
use crate::route;
use crate::settings::Settings;
use crate::system;
use crate::view::{button, end_of, line, section, switch};
use crate::web::Web;

const HIGH: f32 = 46.0;
const PATIENCE: Duration = Duration::from_secs(2);
const TOO_FAST: Duration = Duration::from_millis(400);
const PROBE: Duration = Duration::from_secs(5);
const UNKNOWN: i32 = -2;
const ENOUGH_DIALOGS: u32 = 3;

const SELECTED: &str = "(() => {
    const at = document.activeElement;
    if (typeof at?.selectionStart !== 'number') return getSelection()?.toString() ?? '';
    return at.type === 'password' ? '' : at.value.slice(at.selectionStart, at.selectionEnd);
})()";

const FAILURE: &str = "(() => {
    const text = document.querySelector('p')?.textContent ?? '';
    const start = 'Could not load the requested page: ';
    if (document.title === 'Error loading page' && text.startsWith(start)) return 'load ' + text.slice(start.length);
    if (document.title === 'Certificate error' && document.querySelector('#allow') && document.querySelector('#bytes')) return 'safe ' + text;
    return 'fine';
})()";

#[link(name = "wininet")]
unsafe extern "system" {
    fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
}

type Job = Box<dyn FnOnce(&mut Browser) + Send>;

enum Gate {
    Gungnir(PermissionRequest),
    Chromium(Question),
}

impl Gate {
    fn answer(self, answer: Answer) {
        match self {
            Self::Gungnir(request) if answer.is_yes() => request.allow(),
            Self::Gungnir(request) => request.deny(),
            Self::Chromium(question) => question.answer(answer.is_yes(), if answer == Answer::Once { "once" } else { "" }),
        }
    }
}

struct Ask {
    id: u64,
    tab: u64,
    page: Option<Url>,
    at: String,
    wanted: Vec<Permission>,
    gate: Gate,
    since: Instant,
    shown: Option<Instant>,
}

struct Blocked {
    tab: u64,
    at: Option<String>,
    url: Option<Url>,
}

struct Caught {
    key: u64,
    tab: u64,
    at: Option<String>,
    until: Instant,
    _view: WebView,
}

struct Leaving {
    left: VecDeque<u64>,
    asked: u64,
    until: Option<Instant>,
}

#[derive(Default)]
struct Dialogs {
    count: u32,
    stopped: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Doubt {
    Open,
    Failed,
    Innocent,
}

#[derive(Default)]
pub struct State {
    kept: Option<Permissions>,
    asks: Vec<Ask>,
    blocked: Vec<Blocked>,
    caught: Vec<Caught>,
    doubts: HashMap<WebViewId, Doubt>,
    pub sources: HashMap<u64, String>,
    begun: HashMap<u64, Instant>,
    fresh: HashSet<u64>,
    waiting: Vec<(u64, Control)>,
    closing: HashMap<u64, Instant>,
    leaving: Option<Leaving>,
    dialogs: HashMap<u64, Dialogs>,
    last: u64,
    height: f32,
    pub places: Vec<(String, Rect)>,
    pub color: [u8; 3],
}

struct Net {
    tell: Box<dyn Fn(Job)>,
    key: u64,
    full: Cell<bool>,
}

impl Net {
    fn found(&self, url: &Url) {
        if !self.full.replace(true) {
            let (key, url) = (self.key, url.clone());
            (self.tell)(Box::new(move |browser| browser.window_caught(key, Some(url))));
        }
    }
}

impl WebViewDelegate for Net {
    fn request_navigation(&self, _view: WebView, request: NavigationRequest) {
        self.found(&request.url);
        request.deny();
    }

    fn load_web_resource(&self, _view: WebView, load: WebResourceLoad) {
        let url = load.request().url.clone().into_url();
        if load.request().is_for_main_frame && url.scheme() != "about" {
            self.found(&url);
        }
        crate::page::refuse(load);
    }
}

fn is_engine_title(title: &str) -> bool {
    matches!(title, "Error loading page" | "Certificate error")
}

fn plain(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, site)| site)
}

fn site_of(page: &Url) -> String {
    plain(&page.origin().ascii_serialization()).to_owned()
}

fn understand(wants: &[String]) -> Option<Vec<Permission>> {
    wants
        .iter()
        .filter(|want| !matches!(want.as_str(), "pointer" | "keyboard"))
        .map(|want| match want.as_str() {
            "clipboard" => Some(Permission::ClipboardRead),
            "midi" => Some(Permission::MidiSysex),
            other => Permission::from_id(other),
        })
        .collect()
}

fn why(host: &str, port: u16) -> Option<(i32, &'static str)> {
    let offline = || unsafe { InternetGetConnectedState(&mut 0, 0) == 0 };
    let Ok(places) = (host, port).to_socket_addrs() else {
        return Some(if offline() { (-106, "ERR_INTERNET_DISCONNECTED") } else { (-105, "ERR_NAME_NOT_RESOLVED") });
    };
    let mut found = None;
    for place in places.take(3) {
        match TcpStream::connect_timeout(&place, PROBE) {
            Ok(_) => return None,
            Err(error) => {
                found = match error.kind() {
                    ErrorKind::ConnectionRefused => Some((-102, "ERR_CONNECTION_REFUSED")),
                    ErrorKind::TimedOut => Some((-118, "ERR_CONNECTION_TIMED_OUT")),
                    ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable if offline() => Some((-106, "ERR_INTERNET_DISCONNECTED")),
                    _ => None,
                }
            }
        }
    }
    found
}

pub fn behind_proxy() -> bool {
    ["http_proxy", "HTTP_PROXY", "https_proxy", "HTTPS_PROXY"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

impl Browser {
    pub fn start_asks(&mut self) {
        self.features.asks.kept = Some(self.kept_permissions());
    }

    pub fn allows(&self, address: &str, permission: Permission) -> bool {
        let Ok(url) = Url::parse(address) else {
            return false;
        };
        self.features.asks.kept.as_ref().and_then(|kept| kept.choice(&url, permission, self.private)) == Some(odin_downloads::Choice::Allow)
    }

    fn kept_permissions(&self) -> Permissions {
        Permissions::open((!self.private).then_some(self.profile.as_path()))
    }

    // Another window of Odin may have changed the file since it was read.
    pub fn permissions(&mut self) -> &mut Permissions {
        let fresh = if self.private { self.features.asks.kept.take() } else { None };
        let fresh = fresh.unwrap_or_else(|| self.kept_permissions());
        self.features.asks.kept.insert(fresh)
    }

    pub fn site_info(&self, page: &Url) -> Option<SiteInfo> {
        self.features.asks.kept.as_ref().map(|kept| site_info(page, false, kept, self.private))
    }

    pub fn set_permission(&mut self, page: &Url, permission: Permission, choice: Option<Choice>) {
        let private = self.private;
        let _ = self.permissions().set(page, permission, choice, private);
        self.forget_permissions(&page.origin().ascii_serialization());
    }

    pub fn tick_asks(&mut self, now: Instant) {
        self.features.asks.asks.retain(|ask| ask.page.is_some() || ask.since + PATIENCE > now);
        let late: Vec<u64> = self.features.asks.caught.iter().filter(|caught| caught.until <= now).map(|caught| caught.key).collect();
        for key in late {
            self.window_caught(key, None);
        }
        if let Some(until) = self.features.asks.leaving.as_ref().and_then(|leaving| leaving.until) {
            if until <= now {
                self.ask_next_to_leave();
            } else {
                self.wake_by(until);
            }
        }
        let waiting = self.features.asks.asks.iter().filter(|ask| ask.page.is_none()).map(|ask| ask.since + PATIENCE);
        let next = waiting.chain(self.features.asks.caught.iter().map(|caught| caught.until)).min();
        if let Some(at) = next {
            self.wake_by(at);
        }
    }

    fn is_arriving(&self, index: usize) -> bool {
        self.tabs[index].view.as_ref().and_then(Web::gungnir).is_some_and(|view| self.delegate.is_moving(view.id()))
    }

    pub fn asks_arrived(&mut self, index: usize) {
        let (tab, url) = (self.tabs[index].id, self.tabs[index].url.clone());
        let arriving = self.is_arriving(index);
        let chromium = self.tabs[index].on_chromium();
        self.features.asks.fresh.remove(&tab);
        for mut ask in std::mem::take(&mut self.features.asks.asks) {
            if ask.tab != tab || ask.page.is_none() && arriving {
                self.features.asks.asks.push(ask);
            } else if ask.page.is_none() {
                ask.page = Url::parse(&url).ok();
                ask.at.clone_from(&url);
                self.weigh(ask);
            } else if ask.at == url || chromium && address::site(&ask.at) == address::site(&url) {
                self.features.asks.asks.push(ask);
            }
        }
        let state = &mut self.features.asks;
        state.blocked.retain_mut(|blocked| blocked.tab != tab || *blocked.at.get_or_insert_with(|| url.clone()) == url);
        for caught in state.caught.iter_mut().filter(|caught| caught.tab == tab) {
            caught.at.get_or_insert_with(|| url.clone());
        }
        self.examine(index, false);
        self.fill_source(index);
    }

    pub fn asks_started(&mut self, index: usize) {
        if self.is_arriving(index) {
            self.features.asks.fresh.insert(self.tabs[index].id);
        }
    }

    pub fn asks_begun(&mut self, index: usize) {
        let tab = self.tabs[index].id;
        self.features.asks.begun.insert(tab, Instant::now());
        self.features.asks.waiting.retain(|(of, _)| *of != tab);
        self.features.asks.dialogs.remove(&tab);
    }

    pub fn may_speak(&mut self, index: usize) -> bool {
        let dialogs = self.features.asks.dialogs.entry(self.tabs[index].id).or_default();
        dialogs.count += 1;
        !dialogs.stopped
    }

    pub fn speaker(&self) -> Option<String> {
        address::site(&self.tabs[self.place(self.control_of)?].url)
    }

    pub fn can_be_stopped(&self) -> bool {
        self.features.asks.dialogs.get(&self.control_of).is_some_and(|dialogs| dialogs.count >= ENOUGH_DIALOGS)
    }

    pub fn stop_dialogs(&mut self) {
        self.features.asks.dialogs.entry(self.control_of).or_default().stopped = true;
    }

    pub fn was_on_this_page(&self, index: usize, at: Instant) -> bool {
        !self.is_arriving(index) && self.features.asks.begun.get(&self.tabs[index].id).is_none_or(|begun| *begun < at)
    }

    pub fn ask_login(&mut self, index: usize, login: Control) {
        let tab = self.tabs[index].id;
        self.features.asks.waiting.retain(|(of, _)| *of != tab);
        self.features.asks.waiting.push((tab, login));
        self.window.request_redraw();
    }

    pub fn lay_login_aside(&mut self) {
        if let Some(login) = self.control.take_if(|control| matches!(control, Control::Login(_))) {
            self.features.asks.waiting.push((self.control_of, login));
        }
    }

    pub fn wake_login(&mut self) {
        if self.control.is_some() {
            return;
        }
        let shown = |tab: u64| self.place(tab).is_some_and(|index| self.is_shown(index));
        if let Some(at) = self.features.asks.waiting.iter().position(|(tab, _)| shown(*tab)) {
            let (tab, login) = self.features.asks.waiting.remove(at);
            self.ask(login);
            self.control_of = tab;
        }
    }

    pub fn ask_to_close(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let since = self.features.asks.closing.get(&tab.id).map(Instant::elapsed);
        match tab.view.as_ref().and_then(Web::chromium).filter(|_| tab.broken.is_none()) {
            Some(_) if since.is_some_and(|since| since < PATIENCE) => {}
            Some(page) if since.is_none() => {
                page.tell(Order::AskToClose { page: page.id });
                self.features.asks.closing.insert(tab.id, Instant::now());
            }
            _ => self.close(index),
        }
    }

    pub fn stop_closing(&mut self, index: usize) {
        let id = self.tabs[index].id;
        let quits = self.features.asks.leaving.as_mut().filter(|leaving| leaving.asked == id);
        let quits = quits.map(|leaving| leaving.until = None).is_some();
        if (self.features.asks.closing.remove(&id).is_some() || quits) && !self.is_shown(index) {
            self.select(index);
        }
        if quits {
            self.come_forward();
        }
    }

    fn is_asking_to_quit(&self) -> bool {
        let waits = matches!(self.control, Some(Control::Dialog(_)));
        matches!(self.control, Some(Control::Downloads)) || self.features.asks.leaving.as_ref().is_some_and(|leaving| leaving.until.is_some() || waits)
    }

    pub fn ask_to_quit(&mut self) {
        let asking = self.is_asking_to_quit();
        if !asking {
            self.stay_started();
        }
        match self.control {
            Some(Control::Downloads) => self.come_forward(),
            _ if !asking && self.downloads_at_stake() > 0 => {
                self.lay_login_aside();
                self.ask(Control::Downloads);
                self.come_forward();
                self.window.request_redraw();
            }
            _ => self.ask_pages_to_leave(),
        }
    }

    pub fn ask_pages_to_leave(&mut self) {
        if !self.is_asking_to_quit() {
            let asked = (0..self.tabs.len()).filter(|index| !self.tabs[*index].is_aside() || self.is_shown(*index));
            let left = asked.map(|index| self.tabs[index].id).collect();
            self.features.asks.leaving = Some(Leaving { left, asked: 0, until: None });
            self.ask_next_to_leave();
        }
    }

    fn ask_next_to_leave(&mut self) {
        while let Some(leaving) = &mut self.features.asks.leaving {
            let Some(id) = leaving.left.pop_front() else {
                self.quit = true;
                let _ = self.proxy.send_event(UserEvent::Wake);
                return;
            };
            let tab = self.tabs.iter().find(|tab| tab.id == id && tab.broken.is_none());
            if let Some(page) = tab.and_then(|tab| tab.view.as_ref()?.chromium()) {
                page.tell(Order::Freeze { page: page.id, frozen: false });
                page.tell(Order::AskToLeave { page: page.id });
                leaving.asked = id;
                if self.control_of == id && matches!(&self.control, Some(Control::Dialog(dialog)) if dialog.is_leave()) {
                    leaving.until = None;
                    self.come_forward();
                } else {
                    self.await_leaving();
                }
                return;
            }
        }
    }

    pub fn await_leaving(&mut self) {
        if let Some(leaving) = &mut self.features.asks.leaving {
            let until = Instant::now() + PATIENCE;
            leaving.until = Some(until);
            self.wake_by(until);
        }
    }

    pub fn page_left(&mut self, index: usize, may: bool) {
        let id = self.tabs[index].id;
        if self.features.asks.leaving.as_ref().is_none_or(|leaving| leaving.asked != id) {
            return;
        }
        if may {
            self.ask_next_to_leave();
        } else {
            self.features.asks.leaving = None;
            self.stay_started();
        }
    }

    pub fn open_menu(&mut self, index: usize, menu: ContextMenu) {
        let about = menu.element_info();
        let spot = Spot {
            x: menu.position().min.x,
            y: menu.position().min.y,
            link: about.link_url.as_ref().map(ToString::to_string),
            image: about.image_url.as_ref().map(ToString::to_string),
            media: None,
            selection: String::new(),
            editable: about.flags.contains(ContextMenuElementInformationFlags::EditableText),
        };
        menu.dismiss();
        let id = self.tabs[index].id;
        self.ask_page(index, SELECTED, move |browser, text| {
            if browser.place(id).is_some_and(|index| browser.is_shown(index)) {
                browser.ask(Control::Spot(Spot { selection: text.unwrap_or_default(), ..spot }));
                browser.control_of = id;
                browser.window.request_redraw();
            }
        });
    }

    pub fn open_behind(&mut self, url: &str) {
        self.open_beside(self.place(self.control_of).unwrap_or(self.active), url);
        self.return_to_page();
    }

    pub fn open_beside(&mut self, index: usize, url: &str) {
        let from_file = self.tabs[index].url.starts_with("file:");
        if let Some(url) = address::openable(url).filter(|url| url.scheme() != "file" || from_file) {
            let tab = self.blank(Page::Web);
            let place = self.put_beside(index, tab, false);
            self.open_view(place, url, true);
            self.hide(place);
            self.save_session();
        }
    }

    pub fn open_private(&mut self, url: &str) {
        if let (Ok(program), true) = (std::env::current_exe(), url.starts_with("http")) {
            let mut other = std::process::Command::new(program);
            other.arg("--private").arg(url).env("ODIN_PROFILE", &self.profile);
            let _ = system::start_apart(other);
        }
    }

    pub fn asks_loaded(&mut self, index: usize) {
        self.examine(index, true);
        self.fill_source(index);
    }

    pub fn asks_news(&mut self, index: usize, news: News, question: Option<Question>) {
        let (News::Permission { site, wants, .. }, Some(question)) = (news, question) else {
            return;
        };
        match understand(&wants) {
            None => question.answer(false, ""),
            Some(wanted) if wanted.iter().all(|wanted| *wanted == Permission::Downloads) => question.answer(true, "once"),
            Some(wanted) => self.wish(index, Url::parse(&site).ok(), wanted, Gate::Chromium(question)),
        }
    }

    pub fn ask_gungnir(&mut self, index: usize, request: PermissionRequest) {
        let wanted = match request.feature() {
            PermissionFeature::Camera => Permission::Camera,
            PermissionFeature::Microphone => Permission::Microphone,
            PermissionFeature::Geolocation => Permission::Geolocation,
            PermissionFeature::Notifications => Permission::Notifications,
            PermissionFeature::Midi => Permission::Midi,
            _ => return request.deny(),
        };
        let tab = &self.tabs[index];
        let by_next = self.is_arriving(index) && self.features.asks.fresh.contains(&tab.id);
        let page = if by_next { None } else { Url::parse(&tab.url).ok() };
        self.wish(index, page, vec![wanted], Gate::Gungnir(request));
    }

    fn wish(&mut self, index: usize, page: Option<Url>, wanted: Vec<Permission>, gate: Gate) {
        self.features.asks.last += 1;
        let ask = Ask {
            id: self.features.asks.last,
            tab: self.tabs[index].id,
            at: self.tabs[index].url.clone(),
            page,
            wanted,
            gate,
            since: Instant::now(),
            shown: None,
        };
        self.weigh(ask);
    }

    fn weigh(&mut self, ask: Ask) {
        let private = self.private;
        let decision = match &ask.page {
            Some(page) => self.permissions().decide(page, &ask.wanted, private),
            None if matches!(ask.gate, Gate::Chromium(_)) => Decision::Deny,
            None => {
                self.wake_by(ask.since + PATIENCE);
                Decision::Ask
            }
        };
        match decision {
            Decision::Allow => ask.gate.answer(Answer::Allow),
            Decision::Deny => ask.gate.answer(Answer::Block),
            Decision::Ask => self.features.asks.asks.push(ask),
        }
        self.window.request_redraw();
    }

    pub fn permission_gone(&mut self, request: u64) {
        self.features.asks.asks.retain(|ask| !matches!(&ask.gate, Gate::Chromium(question) if question.is(request)));
        self.window.request_redraw();
    }

    fn decide(&mut self, id: u64, answer: Answer) {
        let state = &mut self.features.asks;
        let Some(place) = state.asks.iter().position(|ask| ask.id == id) else {
            return;
        };
        let ask = state.asks.remove(place);
        let private = self.private;
        if let Some(page) = &ask.page {
            let _ = self.permissions().answer(page, &ask.wanted, answer, private);
        }
        ask.gate.answer(answer);
        for ask in std::mem::take(&mut self.features.asks.asks) {
            self.weigh(ask);
        }
        self.return_to_page();
    }

    fn forget_answers(&mut self, origin: &str) {
        let _ = self.permissions().forget(origin);
        self.forget_permissions(origin);
    }

    fn has_blocked(&self, tab: u64) -> bool {
        self.features.asks.blocked.iter().any(|blocked| blocked.tab == tab) || self.features.asks.caught.iter().any(|caught| caught.tab == tab)
    }

    pub fn catch_window(&mut self, index: usize, request: CreateNewWebViewRequest) {
        let tab = self.tabs[index].id;
        if self.has_blocked(tab) {
            return;
        }
        let at = (!self.is_arriving(index)).then(|| self.tabs[index].url.clone());
        self.features.asks.last += 1;
        let key = self.features.asks.last;
        let net = Net { tell: Box::new(self.later()), key, full: Cell::new(false) };
        let view = request.builder(self.page_context.clone()).delegate(Rc::new(net)).hidpi_scale_factor(Scale::new(self.scale())).build();
        view.hide();
        let until = Instant::now() + PATIENCE;
        self.wake_by(until);
        self.features.asks.caught.push(Caught { key, tab, at, until, _view: view });
    }

    fn window_caught(&mut self, key: u64, url: Option<Url>) {
        let state = &mut self.features.asks;
        let Some(place) = state.caught.iter().position(|caught| caught.key == key) else {
            return;
        };
        let Caught { tab, at, .. } = state.caught.remove(place);
        let Some(index) = self.place(tab) else {
            return;
        };
        if at.as_ref().is_none_or(|at| *at == self.tabs[index].url) {
            self.keep_blocked(Blocked { tab, at, url });
        }
    }

    pub fn window_blocked(&mut self, index: usize, url: &str) {
        let url = Url::parse(url).ok();
        if self.settings.block_popups {
            let tab = &self.tabs[index];
            self.keep_blocked(Blocked { tab: tab.id, at: Some(tab.url.clone()), url });
        } else if let Some(url) = url.filter(|url| matches!(url.scheme(), "http" | "https")) {
            self.open_window(index, url);
        }
    }

    fn keep_blocked(&mut self, mut blocked: Blocked) {
        if !self.has_blocked(blocked.tab) {
            blocked.url = blocked.url.filter(|url| matches!(url.scheme(), "http" | "https"));
            self.features.asks.blocked.push(blocked);
            self.window.request_redraw();
        }
    }

    fn open_window(&mut self, index: usize, url: Url) {
        let front = index == self.active;
        let signs_in = self.tabs[index].on_chromium() && route::signs_in(&url);
        let tab = self.blank(Page::Web);
        let place = self.put_beside(index, tab, false);
        if signs_in { self.open_chromium(place, url, true) } else { self.open_view(place, url, true) }
        if front {
            self.select(place);
        }
    }

    fn end_blocked(&mut self, tab: u64, open: bool) {
        let state = &mut self.features.asks;
        let Some(place) = state.blocked.iter().position(|blocked| blocked.tab == tab) else {
            return;
        };
        let blocked = state.blocked.remove(place);
        match (blocked.url.filter(|_| open), self.place(tab)) {
            (Some(url), Some(index)) => self.open_window(index, url),
            _ => self.return_to_page(),
        }
    }

    pub fn is_engine_error(&mut self, index: usize, title: &str, fresh: bool) -> bool {
        let Some(id) = self.tabs[index].view.as_ref().and_then(Web::gungnir).map(WebView::id) else {
            return false;
        };
        let doubts = &mut self.features.asks.doubts;
        if !is_engine_title(title) {
            doubts.remove(&id);
            return false;
        }
        let known = doubts.get(&id).copied().filter(|_| !fresh);
        if known.is_none() {
            doubts.insert(id, Doubt::Open);
            if !self.tabs[index].loading {
                self.examine(index, true);
            }
        }
        known != Some(Doubt::Innocent)
    }

    pub fn hides_engine_error(&self, index: usize) -> bool {
        let id = self.tabs[index].view.as_ref().and_then(Web::gungnir).map(WebView::id);
        id.and_then(|id| self.features.asks.doubts.get(&id)).is_some_and(|doubt| *doubt != Doubt::Innocent)
    }

    fn examine(&mut self, index: usize, last: bool) {
        let tab = &self.tabs[index];
        let Some(view) = tab.view.as_ref().and_then(Web::gungnir).map(WebView::id) else {
            return;
        };
        let broken = matches!(tab.broken, Some(Broken::Error { .. }));
        if !broken && !self.hides_engine_error(index) {
            return;
        }
        let id = tab.id;
        self.ask_page(index, FAILURE, move |browser, failure| {
            let Some(index) = browser.place(id) else {
                return;
            };
            if browser.tabs[index].view.as_ref().and_then(Web::gungnir).map(WebView::id) != Some(view) {
                return;
            }
            match failure.as_deref() {
                Some("fine") if broken || last => browser.page_is_fine(index, view),
                Some("fine") => {}
                Some(failure) => browser.page_failed(index, view, failure),
                None if last && !broken => browser.page_is_fine(index, view),
                None => {}
            }
        });
    }

    fn page_is_fine(&mut self, index: usize, view: WebViewId) {
        self.features.asks.doubts.insert(view, Doubt::Innocent);
        let tab = &mut self.tabs[index];
        tab.rename = Some(Rename::Always);
        if matches!(tab.broken, Some(Broken::Error { .. })) {
            tab.broken = None;
            if index == self.active {
                self.select(index);
            }
        }
        self.window.request_redraw();
    }

    fn page_failed(&mut self, index: usize, view: WebViewId, failure: &str) {
        self.features.asks.doubts.insert(view, Doubt::Failed);
        let (kind, reason) = failure.split_once(' ').unwrap_or((failure, ""));
        let tab = &mut self.tabs[index];
        if tab.broken.is_some() {
            return;
        }
        tab.title.clear();
        tab.named = false;
        tab.icon = None;
        let code = match (kind, reason) {
            ("safe", _) => -200,
            (_, reason) if reason.contains("Opening file failed") => -6,
            _ => UNKNOWN,
        };
        let (id, address) = (tab.id, tab.url.clone());
        self.broke(index, Broken::Error { code, reason: reason.to_owned() });
        self.save_session();
        let Some(url) = Url::parse(&address).ok().filter(|url| matches!(url.scheme(), "http" | "https")) else {
            return;
        };
        let (Some(host), Some(port)) = (url.host_str().map(|host| host.trim_matches(['[', ']']).to_owned()), url.port_or_known_default()) else {
            return;
        };
        if code != UNKNOWN || !reason.contains("(Connect)") || behind_proxy() || crate::limits::has_proxy(self.test) {
            return;
        }
        let later = self.later();
        std::thread::spawn(move || {
            let Some((code, reason)) = why(&host, port) else {
                return;
            };
            later(Box::new(move |browser| {
                if let Some(index) = browser.place(id)
                    && browser.tabs[index].url == address
                    && let Some(Broken::Error { code: old, reason: text }) = &mut browser.tabs[index].broken
                    && *old == UNKNOWN
                {
                    *old = code;
                    *text = reason.to_owned();
                }
            }));
        });
    }

    fn tidy_asks(&mut self) {
        let alive = |id: u64| self.tabs.iter().any(|tab| tab.id == id && tab.page == Page::Web && tab.view.is_some());
        let state = &mut self.features.asks;
        state.asks.retain(|ask| alive(ask.tab));
        state.blocked.retain(|blocked| alive(blocked.tab));
        state.caught.retain(|caught| alive(caught.tab));
        state.begun.retain(|tab, _| alive(*tab));
        state.fresh.retain(|tab| alive(*tab));
        state.waiting.retain(|(tab, _)| alive(*tab));
        state.closing.retain(|tab, _| alive(*tab));
        state.dialogs.retain(|tab, _| alive(*tab));
        state.sources.retain(|id, _| self.tabs.iter().any(|tab| tab.id == *id && tab.page == Page::Web));
        state.doubts.retain(|id, _| self.tabs.iter().any(|tab| tab.view.as_ref().and_then(Web::gungnir).is_some_and(|view| view.id() == *id)));
    }

    pub fn draw_asks(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        self.tidy_asks();
        self.features.asks.places.clear();
        let shown: Vec<u64> = [Some(self.active), self.aside_tab()].into_iter().flatten().map(|index| self.tabs[index].id).collect();
        let row = |from: f32| Rect::from_min_size(pos2(area.min.x, from), vec2(area.width(), HIGH));
        let mut from = area.min.y;
        let now = Instant::now();
        let ask = self.features.asks.asks.iter_mut().filter(|ask| ask.page.is_some()).find(|ask| shown.contains(&ask.tab));
        if let Some(ask) = ask {
            let ready = now.duration_since(*ask.shown.get_or_insert(now)) >= TOO_FAST;
            let (id, icon) = (ask.id, ask.wanted[0].icon());
            let site = ask.page.as_ref().map(site_of).unwrap_or_default();
            let what: Vec<&str> = wishes(&ask.wanted).into_iter().map(t).collect();
            let text = tf(WANTS, &[("what", &what.join(", "))]);
            let choices = Answer::ALL.map(|answer| (answer.text(), answer == Answer::Allow));
            if let Some(chosen) = self.draw_bar(ui, row(from), icon, &site, &text, &choices).filter(|_| ready) {
                self.actions.push(Action::Do(Box::new(move |browser| browser.decide(id, Answer::ALL[chosen]))));
            }
            from += HIGH;
        }
        let blocked = self.features.asks.blocked.iter().find(|blocked| shown.contains(&blocked.tab)).map(|blocked| (blocked.tab, blocked.url.is_some()));
        if let Some((tab, openable)) = blocked {
            let site = self.place(tab).and_then(|index| address::site(&self.tabs[index].url));
            let text = match &site {
                Some(site) => tf("Pop-up blocked on {site}", &[("site", site)]),
                None => t("Pop-up blocked on this page").to_owned(),
            };
            let choices = [("Open", false)];
            let mut place = row(from);
            place.max.x -= 40.0;
            let open = self.draw_bar(ui, place, "app-window", "", &text, &choices[..usize::from(openable)]).is_some();
            let look = self.look;
            let end = Rect::from_min_max(pos2(place.max.x, place.min.y), row(from).max);
            ui.painter().rect_filled(end, 0.0, look.raised);
            ui.painter().hline(end.x_range(), end.max.y - 0.5, Stroke::new(1.0_f32, look.line));
            let cross = Rect::from_center_size(end.center() - vec2(4.0, 0.0), vec2(28.0, 28.0));
            self.features.asks.places.push(("Close".into(), cross));
            if button(ui, &look, cross, "x", true, t("Close")).clicked() || open {
                self.actions.push(Action::Do(Box::new(move |browser| browser.end_blocked(tab, open))));
            }
            from += HIGH;
        }
        if self.draw_doubt(ui, row(from)) {
            from += HIGH;
        }
        self.features.asks.height = from - area.min.y;
        self.features.asks.height
    }

    pub fn draw_bar(&mut self, ui: &mut Ui, row: Rect, icon: &str, strong: &str, text: &str, choices: &[(&'static str, bool)]) -> Option<usize> {
        let look = self.look;
        self.fonts.for_text(ui.ctx(), strong);
        ui.painter().rect_filled(row, 0.0, look.raised);
        ui.painter().hline(row.x_range(), row.max.y - 0.5, Stroke::new(1.0_f32, look.line));
        draw::icon(ui.painter(), icon, pos2(row.min.x + 24.0, row.center().y), 16.0, look.accent);
        let mut chosen = None;
        let mut end = row.max.x - 12.0;
        for (index, (name, main)) in choices.iter().enumerate().rev() {
            let color = if *main { look.on_accent } else { look.ink };
            let words = ui.painter().layout_no_wrap(t(name).to_owned(), FontId::proportional(13.0), color);
            let place = Rect::from_min_max(pos2(end - words.size().x - 26.0, row.center().y - 14.0), pos2(end, row.center().y + 14.0));
            let response = ui.interact(place, Id::new(("asks", *name, icon)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t(name)));
            let lit = response.hovered() || response.has_focus();
            let fill = match (main, lit) {
                (true, false) => look.accent,
                (true, true) => crate::theme::blend(look.accent, look.ink, 0.15),
                (false, false) => look.surface,
                (false, true) => look.hover,
            };
            let border = Stroke::new(1.0_f32, if *main { look.accent } else { look.line });
            ui.painter().rect(place, look.small_corners(), fill, border, egui::StrokeKind::Inside);
            ui.painter().galley(place.center() - words.size() / 2.0, words, color);
            if response.clicked() {
                chosen = Some(index);
            }
            self.features.asks.places.push(((*name).to_owned(), place));
            end = place.min.x - 8.0;
        }
        let start = row.min.x + 44.0;
        let strong = &end_of(strong, 40);
        let mut job = LayoutJob::default();
        if !strong.is_empty() {
            job.append(strong, 0.0, TextFormat::simple(FontId::new(13.5, fonts::strong()), look.ink));
            job.append(" ", 0.0, TextFormat::simple(FontId::proportional(13.5), look.ink));
        }
        job.append(text, 0.0, TextFormat::simple(FontId::proportional(13.5), look.ink));
        job.wrap = TextWrapping { max_width: (end - start - 8.0).max(0.0), max_rows: 2, ..TextWrapping::default() };
        let words = ui.painter().layout_job(job);
        ui.painter().galley(pos2(start, row.center().y - words.size().y / 2.0), words, look.ink);
        chosen
    }

    pub fn draw_asks_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        self.features.asks.places.retain(|(name, _)| !name.starts_with("Forget "));
        section(ui, t("Site permissions"));
        switch(ui, &mut settings.block_popups, t("Block pop-ups"));
        ui.add(Label::new(RichText::new(t("Windows that open without a click are stopped.")).color(look.quiet).size(12.5)).wrap());
        ui.add_space(6.0);
        let sites: Vec<(String, String)> = self.features.asks.kept.iter().flat_map(Permissions::sites).map(|(origin, rules)| {
            let rules: Vec<String> = rules.map(|(permission, choice)| format!("{}: {}", t(permission.name()), t(choice.text()))).collect();
            (origin.to_owned(), rules.join(", "))
        }).collect();
        if sites.is_empty() {
            ui.add(Label::new(RichText::new(t("No site has asked for anything yet.")).color(look.quiet)).wrap());
        }
        for (origin, rules) in sites {
            let site = plain(&origin);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
            ui.painter().rect_filled(row, look.small_corners(), look.surface);
            let width = row.width() - 64.0;
            let name = line(ui, site, 13.5, look.ink, width);
            ui.painter().galley(pos2(row.min.x + 14.0, row.min.y + 8.0), name, look.ink);
            let small = line(ui, &rules, 12.0, look.quiet, width);
            ui.painter().galley(pos2(row.min.x + 14.0, row.min.y + 27.0), small, look.quiet);
            let place = Rect::from_center_size(pos2(row.max.x - 26.0, row.center().y), vec2(28.0, 28.0));
            let hint = tf("Forget {site}", &[("site", site)]);
            let response = ui.interact(place, Id::new(("forget-site", &origin)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hint));
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(place, 8.0, look.hover);
            }
            draw::icon(ui.painter(), "x", place.center(), 15.0, look.ink);
            self.features.asks.places.push((format!("Forget {site}"), place));
            if response.on_hover_text(hint).clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| browser.forget_answers(&origin))));
            }
        }
    }

    pub fn asks_facts(&self) -> serde_json::Value {
        let state = &self.features.asks;
        let asks: Vec<_> = state
            .asks
            .iter()
            .map(|ask| {
                let wanted: Vec<_> = ask.wanted.iter().map(|permission| permission.id()).collect();
                serde_json::json!({ "tab": ask.tab, "site": ask.page.as_ref().map(site_of), "wants": wanted })
            })
            .collect();
        let blocked: Vec<_> =
            state.blocked.iter().map(|blocked| serde_json::json!({ "tab": blocked.tab, "url": blocked.url.as_ref().map(Url::as_str) })).collect();
        let sites: serde_json::Map<_, _> = state
            .kept
            .iter()
            .flat_map(Permissions::sites)
            .map(|(origin, rules)| (origin.to_owned(), rules.map(|(permission, choice)| format!("{}: {}", permission.id(), choice.text())).collect()))
            .collect();
        let places: serde_json::Map<_, _> =
            state.places.iter().map(|(name, place)| (name.clone(), serde_json::json!([place.center().x, place.center().y]))).collect();
        serde_json::json!({
            "asks": asks, "waiting": state.waiting.len(), "speaker": self.speaker(), "blocked": blocked, "sites": sites, "height": state.height, "places": places,
            "windows": state.caught.len(), "sources": state.sources.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_keep_their_end() {
        assert_eq!(end_of("a.example", 9), "a.example");
        assert_eq!(end_of("bank.example.evil.example", 13), "…evil.example");
        assert_eq!(end_of("пример.рф", 4), "….рф");
    }

    #[test]
    fn chromium_names_become_permissions() {
        let names = |list: &[&str]| understand(&list.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>());
        assert_eq!(names(&["camera", "microphone"]), Some(vec![Permission::Camera, Permission::Microphone]));
        assert_eq!(names(&["clipboard", "midi"]), Some(vec![Permission::ClipboardRead, Permission::MidiSysex]));
        assert_eq!(names(&["pointer"]), Some(vec![]));
        assert_eq!(names(&["camera", "files"]), None);
    }

    #[test]
    fn a_site_is_shown_with_its_port_and_without_the_scheme() {
        assert_eq!(site_of(&Url::parse("https://a.example:444/room?x").unwrap()), "a.example:444");
    }

    #[test]
    fn only_the_titles_of_the_engine_raise_a_doubt() {
        assert!(is_engine_title("Error loading page"));
        assert!(!is_engine_title("Error loading page 2"));
    }
}
