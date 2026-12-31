use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use egui::{Align, Button, FontId, Frame, Id, Key, Label, Layout, Modal, Popup, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2};
use egui_glow::EguiGlow;
use odin_lang::{n, t, tf};
use odin_link::{Asking, Biscuit, Edit, News, Order, PageId, Setup, Size, Spot};
use servo::{AuthenticationRequest, CookieSource, EmbedderControl, FilePicker, RenderingContext};
use url::Url;

use crate::address;
use crate::browser::{Action, Browser, Load, Page, Tab, Trail, UserEvent};
use crate::chromium::{self, Event, Link, Question};
use crate::draw;
use crate::fonts;
use crate::keys::Command;
use crate::remote;
use crate::route::{self, Engine};
use crate::view::{end_of, follow_arrows};
use crate::web::{Web, WebId};

const REST: Duration = Duration::from_secs(60);
pub const GOODBYE: Duration = Duration::from_secs(5);
const NOTICE_LASTS: Duration = Duration::from_secs(4);
const SITE: usize = 36;
const MESSAGE: usize = 4000;
const YEAR: u64 = 365 * 24 * 60 * 60;

pub enum Broken {
    Crash(String),
    NoChromium(String),
    ChromiumGone,
    Error { code: i32, reason: String },
}

impl Broken {
    pub fn reason(&self) -> String {
        match self {
            Self::Crash(reason) => reason.clone(),
            Self::NoChromium(reason) => format!("no Chromium: {reason}"),
            Self::ChromiumGone => "Chromium stopped".into(),
            Self::Error { code, reason } => format!("{reason} {code}"),
        }
    }

    pub fn is_distrust(&self) -> bool {
        matches!(self, Self::Error { code: -299..=-200, .. })
    }
}

pub enum Picker {
    Gungnir(FilePicker),
    Chromium(Question),
}

impl Picker {
    pub fn choose(self, paths: Option<Vec<PathBuf>>) {
        match (self, paths) {
            (Self::Gungnir(mut picker), Some(paths)) => {
                picker.select(&paths);
                picker.submit();
            }
            (Self::Gungnir(picker), None) => picker.dismiss(),
            (Self::Chromium(question), Some(paths)) => question.files(&paths),
            (Self::Chromium(question), None) => drop(question),
        }
    }
}

pub enum Gate {
    Gungnir(AuthenticationRequest),
    Chromium(Question),
}

pub struct Login {
    site: String,
    realm: String,
    proxy: bool,
    name: String,
    password: String,
    gate: Gate,
}

pub struct Dialog {
    question: Question,
    kind: Asking,
    site: String,
    message: String,
    text: String,
}

impl Dialog {
    pub fn is_leave(&self) -> bool {
        self.kind == Asking::Leave
    }

    pub fn let_go(self) {
        let leaves = self.is_leave();
        self.question.answer(leaves, "");
    }
}

pub enum Control {
    Gungnir(EmbedderControl),
    Spot(Spot),
    Dialog(Dialog),
    Login(Login),
    Downloads,
}

impl Control {
    pub fn login(site: String, realm: String, proxy: bool, gate: Gate) -> Self {
        Self::Login(Login { site, realm, proxy, name: String::new(), password: String::new(), gate })
    }
}

pub enum SpotChoice {
    Open(String),
    Private(String),
    Search(String),
    CopyText(String),
    Save { url: String, ask: bool },
    Edit(Edit),
    Film(String),
    Run(Command),
}

pub struct Field<'a> {
    pub name: &'a str,
    pub value: &'a mut String,
    pub secret: bool,
}

pub fn engine_language(code: &str) -> &str {
    match code {
        "en" => "en-US",
        "pt" => "pt-BR",
        "zh" => "zh-CN",
        other => other,
    }
}

fn accept_languages() -> String {
    let mut all: Vec<String> = Vec::new();
    for tag in sys_locale::get_locales().chain(["en-US".to_owned()]) {
        let short = tag.split('-').next().unwrap_or(&tag).to_owned();
        for tag in [tag, short] {
            if !all.contains(&tag) {
                all.push(tag);
            }
        }
    }
    all.join(",")
}

fn no_to_cookie_question() -> Biscuit {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_secs());
    Biscuit {
        url: "https://www.youtube.com/".into(),
        name: "SOCS".into(),
        value: "CAE".into(),
        domain: ".youtube.com".into(),
        path: "/".into(),
        secure: true,
        http_only: false,
        expires: Some((now + YEAR) as i64),
    }
}

pub fn explain(code: i32, url: &str) -> (&'static str, String) {
    let host = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_else(|| url.to_owned());
    let site = [("site", host.as_str())];
    match code {
        -105 | -137 => (t("Cannot find this site"), tf("There is no server at {site}. Check the address for typing mistakes.", &site)),
        -106 => (t("You are offline"), t("Check your internet connection and try again.").into()),
        -118 | -7 => (t("The site did not answer"), tf("{site} took too long to respond.", &site)),
        -102..=-100 => (t("The site refused to connect"), tf("{site} is not accepting connections right now.", &site)),
        -6 => (t("File not found"), t("It may have been moved or deleted.").into()),
        -299..=-200 => (
            t("This connection is not safe"),
            format!(
                "{}\n\n{}",
                tf("{site} could not prove its identity. Someone may be trying to read what you send, so Odin did not open the page.", &site),
                t("If this happens on a well-known site, your network may be sending you to the wrong server."),
            ),
        ),
        -130 | -111 => (t("The proxy does not work"), t("Check the proxy or VPN settings of your computer.").into()),
        _ => (t("This page did not open"), tf("Something went wrong while loading {site}.", &site)),
    }
}

impl Browser {
    pub fn engine_for(&self, url: &Url) -> Engine {
        route::engine(url, &self.settings.engines)
    }

    pub fn chromium(&mut self) -> std::io::Result<Rc<Link>> {
        self.chromium_idle = None;
        if let Some(link) = &self.chromium {
            return Ok(link.clone());
        }
        self.chromium_runs += 1;
        let run = self.chromium_runs;
        let storage = if self.private { std::env::temp_dir() } else { self.profile.clone() }.join("chromium");
        std::fs::create_dir_all(&storage)?;
        let setup = Setup {
            storage: storage.to_string_lossy().into_owned(),
            keep: !self.private,
            silent: self.test,
            language: engine_language(odin_lang::language()).into(),
            accept_languages: accept_languages(),
            frame_rate: self.page_rate(),
            cache_bytes: self.note_engine_cache(),
            proxy: self.limiter_address(),
        };
        let proxy = self.proxy.clone();
        let link = Link::start(run, self.chromium_over.take(), setup, move |event| proxy.send_event(UserEvent::Chromium(run, event)).is_ok())?;
        link.tell(Order::Cookies { list: vec![no_to_cookie_question()] });
        link.tell(self.shield_order());
        self.chromium = Some(link.clone());
        Ok(link)
    }

    pub fn end_chromium(&mut self) {
        self.chromium_idle = None;
        if let Some(link) = self.chromium.take() {
            link.end();
            self.chromium_over = link.over.take();
        }
    }

    pub fn rest_chromium(&mut self) {
        let used = self.tabs.iter().any(|tab| tab.view.as_ref().is_some_and(|view| view.chromium().is_some()));
        if self.chromium.is_some() && !used && !self.downloads_hold_chromium() {
            let wish = std::env::var("ODIN_FALLBACK_REST").ok().filter(|_| self.test).and_then(|text| text.parse().ok());
            let end = Instant::now() + wish.map_or(REST, Duration::from_secs);
            self.chromium_idle = Some(end);
            self.wake_by(end);
        }
    }

    pub fn forget_permissions(&mut self, origin: &str) {
        let known = self.chromium.is_some() || !self.private && self.folder("chromium").exists();
        if known && let Ok(link) = self.chromium() {
            link.tell(Order::ForgetPermissions { origin: origin.to_owned() });
            self.rest_chromium();
        }
    }

    pub fn check_chromium(&mut self) {
        if let Some(end) = self.chromium_idle {
            if end > Instant::now() {
                self.wake_by(end);
            } else {
                self.end_chromium();
            }
        }
    }

    fn chromium_size(&self, index: usize) -> Size {
        let size = self.size_of(index);
        Size { width: size.width, height: size.height, scale: self.scale_of(index) }
    }

    pub fn open_chromium(&mut self, index: usize, url: Url, visit: bool) {
        let link = self.chromium();
        let (size, id) = (self.chromium_size(index), self.next_id + 1);
        self.next_id = id;
        let (shown, early) = (self.is_shown(index), self.early_script(index));
        let tab = &mut self.tabs[index];
        tab.committed = false;
        tab.stopped = false;
        tab.place = 0;
        tab.media = false;
        tab.broken = None;
        match link {
            Ok(link) => {
                tab.view = Some(Web::Chromium(chromium::Page::open(link, id, url.as_str(), size, shown, tab.muted, tab.zoom, early)));
                tab.loading = true;
                tab.going = Some(Load { begin_by: None, ..Load::new(url, visit) });
            }
            Err(error) => {
                tab.url = url.into();
                tab.loading = false;
                self.broke(index, Broken::NoChromium(error.to_string()));
            }
        }
    }

    pub fn broke(&mut self, index: usize, broken: Broken) {
        self.note_crash(index, &broken);
        let tab = &mut self.tabs[index];
        tab.broken = Some(broken);
        tab.loading = false;
        tab.going = None;
        if self.control_of == self.tabs[index].id {
            self.control = None;
        }
        if index == self.active {
            self.control = None;
            self.field = None;
            self.hint = None;
            self.status = None;
            self.page_focus = false;
            self.show_address();
        }
        self.window.request_redraw();
    }

    pub fn repair(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        match (&tab.view, Url::parse(&tab.url)) {
            (Some(view), Ok(url)) => {
                tab.broken = None;
                tab.loading = true;
                view.load(url);
            }
            _ => self.wake(index),
        }
        self.select(index);
    }

    pub fn step(&mut self, back: bool) {
        let index = self.active;
        let tab = &mut self.tabs[index];
        let (mut behind, mut ahead) = tab.around();
        let Some(url) = (if back { behind.pop() } else { ahead.pop() }) else {
            return;
        };
        (tab.behind, tab.ahead, tab.trail) = (behind, ahead, Trail::default());
        let left = tab.url.clone();
        if back { &mut tab.ahead } else { &mut tab.behind }.push(left);
        if let Some(url) = address::openable(&url) {
            self.start_over(index, url, false);
            self.select(index);
        }
    }

    pub fn use_engine(&mut self, engine: Engine) {
        let index = self.active;
        let Ok(url) = Url::parse(self.tab().address()) else {
            return;
        };
        let mut settings = self.settings.clone();
        route::choose(&url, engine, &mut settings.engines);
        self.act(Action::Change(settings));
        if engine == Engine::Chromium
            && let Ok(link) = self.chromium()
        {
            let data = self.servo.site_data_manager();
            let list = data.cookies_for_url(url.clone(), CookieSource::HTTP);
            let beneath = url.domain().and_then(|domain| Url::parse(&format!("{}://odin.{domain}{}", url.scheme(), url.path())).ok());
            let shared = beneath.map(|url| data.cookies_for_url(url, CookieSource::HTTP)).unwrap_or_default();
            let list = list
                .iter()
                .map(|cookie| Biscuit {
                    url: url.clone().into(),
                    name: cookie.name().to_owned(),
                    value: cookie.value().to_owned(),
                    domain: cookie.domain().filter(|_| shared.contains(cookie)).unwrap_or_default().to_owned(),
                    path: cookie.path().unwrap_or("/").to_owned(),
                    secure: cookie.secure().unwrap_or(false),
                    http_only: cookie.http_only().unwrap_or(false),
                    expires: cookie.expires_datetime().map(|time| time.unix_timestamp()),
                })
                .collect();
            link.tell(Order::Cookies { list });
        }
        self.start_over(index, url, false);
        self.select(index);
    }

    pub fn put_beside(&mut self, index: usize, mut tab: Tab, front: bool) -> usize {
        let parent = &self.tabs[index];
        let (place, front) = if parent.is_aside() {
            (self.tabs.len(), front)
        } else {
            tab.workspace = parent.workspace;
            (self.place_beside(index), front && index == self.active)
        };
        self.tabs.insert(place, tab);
        self.active += usize::from(self.active >= place);
        if front {
            self.select(place);
        } else {
            self.hide(place);
        }
        place
    }

    pub fn ask(&mut self, control: Control) {
        if !matches!(control, Control::Spot(_)) {
            self.focus_page(false);
        }
        self.control = Some(control);
        self.control_at = self.frames;
        self.control_of = self.features.popout.speaking.unwrap_or(self.tabs[self.front()].id);
    }

    pub fn tell_user(&mut self, text: String) {
        self.toast = Some((text, Instant::now() + NOTICE_LASTS));
        self.window.request_redraw();
    }

    pub fn on_chromium(&mut self, run: u64, event: Event) {
        let Some(link) = self.chromium.clone().filter(|link| link.run == run) else {
            return;
        };
        match event {
            Event::News(news) => self.on_news(&link, news),
            Event::Gone => {
                self.foreign_gone();
                self.chromium = None;
                self.chromium_idle = None;
                for index in 0..self.tabs.len() {
                    if self.tabs[index].view.as_ref().is_some_and(|view| view.chromium().is_some()) {
                        self.tabs[index].url = self.tabs[index].saved().url;
                        self.forget_view(index);
                        let broken = if link.ready.get() { Broken::ChromiumGone } else { Broken::NoChromium("it did not start".into()) };
                        self.broke(index, broken);
                    }
                }
            }
        }
    }

    fn chromium_tab(&self, id: PageId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.view.as_ref().is_some_and(|view| view.id() == WebId::Chromium(id)))
    }

    fn on_news(&mut self, link: &Rc<Link>, news: News) {
        let page = match &news {
            News::Ready { .. } => {
                link.ready.set(true);
                return;
            }
            News::PermissionGone { request } => {
                self.permission_gone(*request);
                return;
            }
            News::Progress { progress, .. } => {
                self.foreign_progress(link.run, progress);
                return;
            }
            News::Sending { page, files } => {
                self.chromium_sends(*page, *files);
                return;
            }
            News::Process { page, pid } => {
                self.chromium_process(*page, *pid);
                return;
            }
            News::CookieDomains { domains } => {
                self.chromium_cookies(domains.clone());
                return;
            }
            News::Answered { question: 0, value, .. } => {
                let value = serde_json::from_str(value).unwrap_or(serde_json::Value::Null);
                remote::answer(&serde_json::json!({ "value": value }));
                return;
            }
            News::Frame { page, .. }
            | News::Address { page, .. }
            | News::Trail { page, .. }
            | News::Title { page, .. }
            | News::Icon { page, .. }
            | News::Loading { page, .. }
            | News::Begun { page }
            | News::Loaded { page, .. }
            | News::Failed { page, .. }
            | News::Cursor { page, .. }
            | News::Hint { page, .. }
            | News::Status { page, .. }
            | News::Fullscreen { page, .. }
            | News::Popup { page, .. }
            | News::Menu { page, .. }
            | News::Dialog { page, .. }
            | News::Login { page, .. }
            | News::Permission { page, .. }
            | News::Files { page, .. }
            | News::Save { page, .. }
            | News::Outside { page, .. }
            | News::Found { page, .. }
            | News::Field { page, .. }
            | News::Caret { page, .. }
            | News::Blocked { page, .. }
            | News::Shielded { page, .. }
            | News::Answered { page, .. }
            | News::Crashed { page, .. }
            | News::Leaves { page, .. }
            | News::ScreenWanted { page }
            | News::Closed { page } => *page,
        };
        let question = match &news {
            News::Dialog { request, .. }
            | News::Login { request, .. }
            | News::Permission { request, .. }
            | News::Files { request, .. }
            | News::Save { request, .. } => Some(Question::new(link, *request)),
            _ => None,
        };
        let Some(index) = self.chromium_tab(page) else {
            if let News::Popup { child: Some(child), .. } = news {
                link.tell(Order::Close { page: child });
            }
            return;
        };
        self.page_speaks(index);
        if matches!(news, News::Dialog { kind: Asking::Leave, .. }) {
            self.stop_closing(index);
        }
        let popped = self.is_popped(index);
        let shown = self.is_shown(index);
        if shown && matches!(&news, News::Dialog { kind, .. } if *kind != Asking::Leave) && !self.may_speak(index) {
            return;
        }
        let Some(view) = self.tabs[index].view.as_ref().and_then(Web::chromium) else {
            return;
        };
        match (news, question) {
            (News::Frame { period, slot, stamp, texture, width, height, .. }, _) => {
                if !view.painted(chromium::Frame { period, slot, stamp, texture, width, height }) || !shown || popped {
                    return;
                }
            }
            (News::Address { url, .. }, _) => self.chromium_moved(index, &url),
            (News::Trail { urls, place, .. }, _) => {
                let urls = urls.iter().map(|url| Url::parse(url).map_or_else(|_| url.clone(), |url| address::without_password(url).into())).collect();
                self.tabs[index].follow_trail(urls, place);
                self.save_session();
            }
            (News::Title { title, .. }, _) => {
                let tab = &mut self.tabs[index];
                tab.title = title;
                if !tab.url.is_empty() {
                    self.titles.insert(tab.url.clone(), tab.title.clone());
                }
                if shown {
                    self.show_address();
                }
                self.save_session_soon();
            }
            (News::Icon { width, height, rgba, .. }, _) => self.chromium_icon(index, width as usize, height as usize, &rgba),
            (News::Loading { loading, back, forward, .. }, _) => {
                view.back.set(back);
                view.forward.set(forward);
                let tab = &mut self.tabs[index];
                if !loading {
                    tab.going = None;
                }
                tab.loading = loading;
                if shown {
                    self.show_address();
                }
            }
            (News::Begun { .. }, _) => {
                self.tabs[index].broken = None;
                self.page_begun(index);
            }
            (News::Loaded { .. }, _) => {
                let tab = &self.tabs[index];
                if !tab.title.is_empty() {
                    self.titles.insert(tab.url.clone(), tab.title.clone());
                    self.save_session_soon();
                }
                self.page_loaded(index);
            }
            (News::Failed { url, code, reason, .. }, _) => {
                self.tabs[index].url = url;
                self.tabs[index].icon = None;
                self.tabs[index].title.clear();
                self.broke(index, Broken::Error { code, reason });
            }
            (News::Cursor { name, .. }, _) => {
                view.cursor.replace(name);
                if shown {
                    self.set_cursor();
                }
                return;
            }
            (News::Hint { text, .. }, _) if shown && !popped => self.hint = (!text.is_empty()).then_some((None, text)),
            (News::Status { text, .. }, _) if shown && !popped => self.status = Some(text).filter(|text| !text.is_empty()),
            (News::Fullscreen { on, .. }, _) if popped => self.fill_screen(index, on),
            (News::Fullscreen { on: true, .. }, _) if index == self.active => {
                self.page_full = Some(WebId::Chromium(page));
                self.notice_until = Some(Instant::now() + NOTICE_LASTS);
                self.apply_fullscreen();
            }
            (News::Fullscreen { on: true, .. }, _) => view.tell(Order::LeaveFullscreen { page }),
            (News::Fullscreen { on: false, .. }, _) => {
                if self.page_full == Some(WebId::Chromium(page)) {
                    self.page_full = None;
                    self.notice_until = None;
                    self.apply_fullscreen();
                }
            }
            (News::Popup { child: Some(child), front, .. }, _) => {
                let mut tab = self.blank(Page::Web);
                tab.url = "about:blank".into();
                tab.committed = true;
                tab.view = Some(Web::Chromium(chromium::Page::adopt(link.clone(), child, self.chromium_size(index))));
                self.put_beside(index, tab, front);
            }
            (News::Popup { child: None, url, front, .. }, _) => {
                if let Some(url) = address::openable(&url).filter(|url| url.scheme() != "file") {
                    let tab = self.blank(Page::Web);
                    let front = front && shown;
                    let place = self.put_beside(index, tab, false);
                    if route::signs_in(&url) {
                        self.open_chromium(place, url, true);
                    } else {
                        self.open_view(place, url, true);
                    }
                    if front {
                        self.select(place);
                    }
                }
            }
            (News::Shielded { event, .. }, _) => {
                self.shielded(index, event);
                return;
            }
            (News::Blocked { url, .. }, _) => self.window_blocked(index, &url),
            (News::Menu { spot, .. }, _) if shown => self.ask(Control::Spot(spot)),
            (News::Dialog { kind, site, message, text, .. }, Some(question)) if shown => {
                self.ask(Control::Dialog(Dialog { question, kind, site, message, text }));
                self.control_of = self.tabs[index].id;
            }
            (News::Login { host, realm, proxy, .. }, Some(question)) => {
                self.ask_login(index, Control::login(host, realm, proxy, Gate::Chromium(question)));
            }
            (News::Files { pick, name, extensions, .. }, Some(question)) if shown => {
                self.choose_files(Picker::Chromium(question), pick, name, extensions);
            }
            (News::Field { on, .. }, _) => {
                view.typing.set(on);
                view.caret.set(None);
            }
            (News::Caret { x, y, width, height, .. }, _) => view.caret.set(Some([x, y, width, height])),
            (News::Crashed { reason, .. }, _) => {
                self.tabs[index].url = self.tabs[index].saved().url;
                self.forget_view(index);
                self.broke(index, Broken::Crash(reason));
            }
            (News::Leaves { may, .. }, _) => self.page_left(index, may),
            (News::ScreenWanted { .. }, _) if shown => self.tell_user(t("Odin cannot share the screen yet.").to_owned()),
            (News::Closed { .. }, _) => self.close(index),
            (news, question) => self.news_for_features(index, news, question),
        }
        self.sync_ime(false);
        self.window.request_redraw();
    }

    fn chromium_moved(&mut self, index: usize, url: &str) {
        let Some(url) = Url::parse(url).ok().filter(|url| url.scheme() != "chrome-error") else {
            return;
        };
        let web = matches!(url.scheme(), "http" | "https");
        let text = String::from(address::without_password(url));
        let tab = &mut self.tabs[index];
        let asked = tab.going.as_ref().map(|load| load.visit);
        let new = tab.url != text;
        let visit = web && new && self.settings.remember_history && (asked != Some(false) || tab.committed);
        if address::site(&tab.url) != address::site(&text) {
            tab.icon = None;
            tab.title.clear();
        }
        tab.url = text;
        tab.committed = true;
        tab.going = None;
        if visit {
            let _ = self.store.visit(&self.tabs[index].url);
        }
        self.arrived_at(index);
        if index == self.active {
            self.show_address();
        }
        self.save_session();
    }

    fn chromium_icon(&mut self, index: usize, width: usize, height: usize, rgba: &str) {
        let pixels = odin_link::unpack(rgba).filter(|pixels| width > 0 && pixels.len() == width * height * 4);
        self.set_icon(index, pixels.map(|pixels| ([width, height], pixels)));
    }

    pub fn take_picture(&mut self, egui: &mut EguiGlow) {
        let shown: Vec<(u64, PageId, Option<chromium::Frame>)> = [Some(self.active), self.aside_tab()]
            .into_iter()
            .flatten()
            .filter(|index| !self.is_popped(*index))
            .filter_map(|index| {
                let page = self.view_of(index)?.chromium()?;
                Some((self.tabs[index].id, page.id, page.turn()))
            })
            .collect();
        let _ = self.window_context.make_current();
        self.pictures.keep(&mut egui.painter, |page| shown.iter().any(|(_, id, _)| *id == page));
        self.shown_pictures.clear();
        for (tab, page, frame) in shown {
            if let Some(frame) = frame
                && let Some(texture) = self.pictures.show(&mut egui.painter, page, frame)
            {
                self.shown_pictures.push((tab, texture, vec2(frame.width as f32, frame.height as f32)));
            }
        }
    }

    pub fn spot_chosen(&mut self, choice: SpotChoice) {
        self.control = None;
        let Some(choice) = self.small_chose(choice) else {
            return;
        };
        match choice {
            SpotChoice::Open(url) => self.open_behind(&url),
            SpotChoice::Private(url) => self.open_private(&url),
            SpotChoice::Search(text) => self.act(Action::GoInNewTab(text)),
            SpotChoice::CopyText(text) => {
                if let Some(egui) = &mut self.egui {
                    egui.egui_winit.set_clipboard_text(text);
                }
                self.return_to_page();
            }
            SpotChoice::Edit(edit) => {
                self.return_to_page();
                self.edit(edit);
                self.note_edit(self.front(), edit);
            }
            SpotChoice::Save { url, ask } => {
                self.return_to_page();
                self.save_from_page(&url, ask);
            }
            SpotChoice::Film(source) => self.pop_film(self.front(), &source),
            SpotChoice::Run(command) => self.run(command),
        }
    }

    pub fn draw_picture(&self, ui: &Ui, index: usize) {
        if let Some((_, texture, size)) = self.shown_pictures.iter().find(|picture| picture.0 == self.tabs[index].id).copied() {
            let area = self.area_of(index);
            let place = Rect::from_min_size(area.min, size / ui.ctx().pixels_per_point());
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().with_clip_rect(area).image(texture, place, whole, egui::Color32::WHITE);
        }
    }

    pub fn draw_badge(&mut self, ui: &mut Ui, bar: Rect, end: f32) -> f32 {
        let look = self.look;
        let text = t("Reduced privacy: fallback engine");
        let words = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(12.0), look.quiet);
        let short = bar.width() < words.size().x + 260.0;
        let width = if short { 26.0 } else { words.size().x + 34.0 };
        let place = Rect::from_min_max(pos2(end - width - 6.0, bar.center().y - 12.0), pos2(end - 6.0, bar.center().y + 12.0));
        let badge = ui.interact(place, Id::new("engine-badge"), Sense::click());
        badge.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
        let fill = if badge.hovered() { look.hover } else { look.raised };
        ui.painter().rect(place, 7.0, fill, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
        draw::icon(ui.painter(), "eye", pos2(place.min.x + 13.0, place.center().y), 12.0, look.quiet);
        if !short {
            ui.painter().galley(pos2(place.min.x + 25.0, place.center().y - words.size().y / 2.0), words, look.quiet);
        }
        let why = t("Chromium shows this page, because Odin’s own engine cannot play video and sound yet. Chromium protects your privacy less.");
        Popup::menu(&badge).width(300.0).show(|ui| {
            ui.add(Label::new(RichText::new(why).color(look.quiet).size(12.5)).wrap());
            ui.separator();
            if ui.button(t("Always open this site with Odin’s own engine")).clicked() {
                self.actions.push(Action::UseEngine(Engine::Gungnir));
            }
        });
        place.min.x - 4.0
    }

    pub fn draw_broken(&mut self, ui: &mut Ui, index: usize) {
        let look = self.look;
        let id = self.tabs[index].id;
        let url = self.tabs[index].address().to_owned();
        let (sign, title, text, detail, own) = match &self.tabs[index].broken {
            None => return,
            Some(Broken::Crash(reason)) => (
                "triangle-alert",
                t("The page crashed"),
                t("Something in this page stopped working. Reloading usually helps.").to_owned(),
                reason.clone(),
                false,
            ),
            Some(Broken::NoChromium(reason)) => (
                "film",
                t("This page needs Chromium"),
                t("Sites with video and sound are shown by Chromium, but this part of Odin could not be started.").to_owned(),
                reason.clone(),
                true,
            ),
            Some(Broken::ChromiumGone) => (
                "triangle-alert",
                t("A part of Odin stopped"),
                t("Chromium, which shows this page, has stopped. Reloading starts it again.").to_owned(),
                String::new(),
                true,
            ),
            Some(Broken::Error { code, reason }) => {
                let (title, text) = explain(*code, &url);
                let sign = match code {
                    -299..=-200 => "lock-open",
                    -106 => "globe",
                    _ => "triangle-alert",
                };
                (sign, title, text, format!("{reason} {code}"), false)
            }
        };
        let area = ui.max_rect();
        let place = Rect::from_center_size(area.center(), vec2(480.0_f32.min(area.width() - 40.0), 260.0));
        ui.scope_builder(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Center)), |ui| {
            let (spot, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            draw::icon(ui.painter(), sign, spot.center(), 34.0, look.accent);
            ui.add_space(8.0);
            ui.label(RichText::new(title).font(FontId::new(22.0, fonts::strong())));
            ui.add_space(6.0);
            ui.add(Label::new(RichText::new(text).color(look.quiet)).wrap());
            ui.add_space(14.0);
            ui.spacing_mut().button_padding.x = 16.0;
            let again = Button::new(RichText::new(t("Try again")).color(look.on_accent)).fill(look.accent).min_size(vec2(110.0, 32.0));
            let again = ui.add(again);
            self.spot("Try again".into(), again.rect.center());
            if again.clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| {
                    if let Some(index) = browser.place(id) {
                        browser.repair(index);
                    }
                })));
            }
            if own {
                ui.add_space(6.0);
                if ui.add(Button::new(t("Open without video and sound")).min_size(vec2(110.0, 32.0))).clicked() {
                    self.actions.push(Action::UseEngine(Engine::Gungnir));
                }
            }
            if self.may_open_plain(id) {
                self.draw_plain_choice(ui, id);
            }
            if !detail.is_empty() {
                ui.add_space(12.0);
                ui.add(Label::new(RichText::new(detail).color(look.quiet).size(11.5)).truncate());
            }
        });
    }

    pub fn draw_spot(&mut self, ui: &mut Ui, spot: Spot) -> Option<Control> {
        let scale = ui.ctx().pixels_per_point();
        let from = self.control_area().min + vec2(spot.x as f32, spot.y as f32) / scale;
        let (back, forward) = self.place(self.control_of).map_or((false, false), |index| self.steps_of(index));
        let engine = self.search_name();
        let chosen = spot.selection.trim();
        let popped = self.window_of_control() != 0;
        self.fonts.for_text(ui.ctx(), chosen);
        let mut choice = None;
        let tab = self.place(self.control_of).map(|index| &self.tabs[index]);
        let from_file = tab.is_some_and(|tab| tab.url.starts_with("file:"));
        let page = tab.is_some_and(|tab| tab.url.starts_with("http"));
        let chromium = tab.is_some_and(Tab::on_chromium);
        let private = self.private;
        let opens = |url: &str| address::openable(url).is_some_and(|url| url.scheme() != "file" || from_file);
        let widest = ui.painter().layout_no_wrap(t("Pop out a piece of this page…").to_owned(), FontId::proportional(self.look.shape.font_size), self.look.ink).size().x;
        let mut spots = Vec::new();
        let closed = self.floating(ui, from, (widest + 24.0).clamp(230.0, 340.0), |ui| {
            let mut item = |ui: &mut Ui, enabled: bool, text: &str, value: SpotChoice| {
                let shown = ui.add_enabled(enabled, Button::new(text).truncate().frame_when_inactive(false));
                spots.push((text.to_owned(), shown.rect.center()));
                follow_arrows(ui, &shown);
                if shown.clicked() {
                    choice = Some(value);
                }
            };
            let more = spot.editable || !chosen.is_empty();
            if let Some(link) = &spot.link {
                item(ui, opens(link), t("Open link in new tab"), SpotChoice::Open(link.clone()));
                if !private && link.starts_with("http") {
                    item(ui, true, t("Open link in private window"), SpotChoice::Private(link.clone()));
                }
                item(ui, true, t("Copy link address"), SpotChoice::CopyText(link.clone()));
                item(ui, link.starts_with("http"), t("Save link as…"), SpotChoice::Save { url: link.clone(), ask: true });
                if more || spot.image.is_some() {
                    ui.separator();
                }
            }
            if let Some(image) = &spot.image {
                item(ui, opens(image), t("Open image in new tab"), SpotChoice::Open(image.clone()));
                item(ui, true, t("Copy image address"), SpotChoice::CopyText(image.clone()));
                item(ui, true, t("Save image"), SpotChoice::Save { url: image.clone(), ask: false });
                if more {
                    ui.separator();
                }
            }
            if spot.editable {
                if chromium {
                    item(ui, true, t("Undo"), SpotChoice::Edit(Edit::Undo));
                    item(ui, true, t("Redo"), SpotChoice::Edit(Edit::Redo));
                    ui.separator();
                }
                item(ui, !chosen.is_empty(), t("Cut"), SpotChoice::Edit(Edit::Cut));
                item(ui, !chosen.is_empty(), t("Copy"), SpotChoice::Edit(Edit::Copy));
                item(ui, true, t("Paste"), SpotChoice::Edit(Edit::Paste));
                if chromium {
                    item(ui, true, t("Paste as plain text"), SpotChoice::Edit(Edit::PastePlain));
                }
                item(ui, true, t("Select all"), SpotChoice::Edit(Edit::SelectAll));
            } else if !chosen.is_empty() {
                let brief: String = if chosen.chars().count() > 24 { chosen.chars().take(23).chain(['…']).collect() } else { chosen.to_owned() };
                item(ui, true, t("Copy"), SpotChoice::Edit(Edit::Copy));
                item(ui, true, &tf("Search {engine} for “{text}”", &[("engine", &engine), ("text", &brief)]), SpotChoice::Search(chosen.to_owned()));
            } else if spot.link.is_none() && spot.image.is_none() {
                item(ui, back, t("Back"), SpotChoice::Run(Command::Back));
                item(ui, forward, t("Forward"), SpotChoice::Run(Command::Forward));
                item(ui, true, t("Reload"), SpotChoice::Run(Command::Reload));
                ui.separator();
                if popped {
                    item(ui, true, t("Bring back to the tab"), SpotChoice::Run(Command::BringBack));
                } else {
                    if let Some(source) = &spot.media {
                        item(ui, true, t("Pop out this video"), SpotChoice::Film(source.clone()));
                    }
                    item(ui, true, t("Pop out a piece of this page…"), SpotChoice::Run(Command::PopPiece));
                    item(ui, true, t("Pop out the tab"), SpotChoice::Run(Command::PopTab));
                }
                ui.separator();
                item(ui, true, t("Select all"), SpotChoice::Edit(Edit::SelectAll));
                if chromium && !popped {
                    item(ui, true, t("Print…"), SpotChoice::Run(Command::Print));
                }
                if page && !popped {
                    item(ui, true, t("View page source"), SpotChoice::Run(Command::Source));
                }
            }
        });
        spots.into_iter().for_each(|(name, at)| self.spot(name, at));
        if let Some(choice) = choice {
            self.actions.push(Action::SpotChoice(choice));
            return Some(Control::Spot(spot));
        }
        (!closed).then_some(Control::Spot(spot))
    }

    pub fn can_step(&self) -> (bool, bool) {
        self.steps_of(self.active)
    }

    fn steps_of(&self, index: usize) -> (bool, bool) {
        let tab = &self.tabs[index];
        let (back, forward) = tab.view.as_ref().map_or((false, false), |view| (view.can_go_back(), view.can_go_forward()));
        (back || !tab.behind.is_empty(), forward || !tab.ahead.is_empty())
    }

    pub fn draw_page_dialog(&mut self, ui: &mut Ui, mut dialog: Dialog) -> Option<Control> {
        let title = match (dialog.kind, end_of(&address::site(&dialog.site).unwrap_or_else(|| dialog.site.clone()), SITE)) {
            (Asking::Leave, _) => t("Leave this page?").to_owned(),
            (_, site) if site.is_empty() => t("This page says:").to_owned(),
            (_, site) => tf("A page on {site} says:", &[("site", &site)]),
        };
        let (message, yes, no) = match dialog.kind {
            Asking::Leave => (t("Changes you made may not be saved.").to_owned(), t("Leave"), Some(t("Stay"))),
            Asking::Alert => (dialog.message.clone(), "OK", None),
            _ => (dialog.message.clone(), "OK", Some(t("Cancel"))),
        };
        let leaves = dialog.is_leave();
        let mut fields = Vec::new();
        if dialog.kind == Asking::Prompt {
            fields.push(Field { name: "", value: &mut dialog.text, secret: false });
        }
        let stops = !leaves && self.can_be_stopped();
        match self.ask_box(ui, &title, &message, &mut fields, (yes, no), stops) {
            None => Some(Control::Dialog(dialog)),
            Some(yes) => {
                dialog.question.answer(yes, &dialog.text);
                if yes && leaves {
                    self.await_leaving();
                }
                None
            }
        }
    }

    pub fn draw_login(&mut self, ui: &mut Ui, mut login: Login) -> Option<Control> {
        let site = end_of(&login.site, SITE);
        let place = [("site", site.as_str())];
        let title = if login.proxy { tf("The proxy {site} asks you to sign in", &place) } else { tf("{site} asks you to sign in", &place) };
        let message = login.realm.clone();
        let mut fields = [
            Field { name: t("User name"), value: &mut login.name, secret: false },
            Field { name: t("Password"), value: &mut login.password, secret: true },
        ];
        match self.ask_box(ui, &title, &message, &mut fields, (t("Sign in"), Some(t("Cancel"))), false) {
            None => Some(Control::Login(login)),
            Some(yes) => {
                match login.gate {
                    Gate::Gungnir(request) if yes => request.authenticate(login.name, login.password),
                    Gate::Chromium(question) if yes => question.sign_in(login.name, login.password),
                    _ => {}
                }
                None
            }
        }
    }

    pub fn draw_quit_question(&mut self, ui: &mut Ui) -> Option<Control> {
        let count = self.downloads_at_stake() as u64;
        let title = n(count, "1 download is still running", "{n} downloads are still running");
        let message = t("If you close Odin now, what has arrived so far is lost.");
        let answer = if count == 0 { Some(true) } else { self.ask_box(ui, &title, message, &mut [], (t("Close"), Some(t("Cancel"))), false) };
        match answer {
            None => return Some(Control::Downloads),
            Some(true) => self.actions.push(Action::Do(Box::new(Browser::ask_pages_to_leave))),
            Some(false) => self.stay_started(),
        }
        None
    }

    pub fn ask_box(&mut self, ui: &mut Ui, title: &str, message: &str, fields: &mut [Field], (yes, no): (&str, Option<&str>), stops: bool) -> Option<bool> {
        let look = self.look;
        let opened = self.frames == self.control_at;
        let message = message.char_indices().nth(MESSAGE).map_or(message, |(end, _)| &message[..end]);
        self.fonts.for_text(ui.ctx(), message);
        fields.iter().for_each(|field| self.fonts.for_text(ui.ctx(), field.value));
        let shown = Modal::new(Id::new(("page-dialog", self.control_at))).frame(crate::view::dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(380.0_f32.min(ui.ctx().content_rect().width() - 80.0));
            ui.spacing_mut().button_padding.x = 14.0;
            ui.add(Label::new(RichText::new(title).font(FontId::new(14.0, fonts::strong()))).truncate());
            ui.add_space(8.0);
            if !message.is_empty() {
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 10.0);
                    ui.label(message);
                });
                ui.add_space(8.0);
            }
            let mut entered = false;
            for (place, field) in fields.iter_mut().enumerate() {
                if !field.name.is_empty() {
                    ui.label(RichText::new(field.name).color(look.quiet).size(12.5));
                }
                crate::view::field(&look).show(ui, |ui| {
                    let edit = TextEdit::singleline(field.value).password(field.secret).frame(Frame::NONE).desired_width(f32::INFINITY);
                    let edit = ui.add(edit);
                    if opened && place == 0 {
                        edit.request_focus();
                    }
                    entered |= edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                });
                ui.add_space(8.0);
            }
            let stop = stops && {
                let text = t("Stop this page from asking");
                let button = ui.add(Button::new(RichText::new(text).color(look.quiet)).min_size(vec2(0.0, 30.0)));
                self.spot(text.to_owned(), button.rect.center());
                ui.add_space(8.0);
                button.clicked()
            };
            if stop {
                self.stop_dialogs();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let no = no.is_some_and(|no| {
                    let button = ui.add(Button::new(no).min_size(vec2(70.0, 30.0)));
                    self.spot(no.to_owned(), button.rect.center());
                    button.clicked()
                });
                let button = Button::new(RichText::new(yes).color(look.on_accent)).fill(look.accent).min_size(vec2(70.0, 30.0));
                let button = ui.add(button);
                self.spot(yes.to_owned(), button.rect.center());
                if opened && fields.is_empty() {
                    button.request_focus();
                }
                (button.clicked() || entered, no || stop)
            })
            .inner
        });
        let (yes, no) = shown.inner;
        match (yes, no || shown.should_close()) {
            (true, _) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_explained() {
        let (title, text) = explain(-105, "https://nowhere.example/a");
        assert_eq!(title, "Cannot find this site");
        assert!(text.contains("nowhere.example"));
        assert_eq!(explain(-201, "https://a.example/").0, "This connection is not safe");
        assert_eq!(explain(-2, "words").1, "Something went wrong while loading words.");
    }

    #[test]
    fn chromium_hears_every_language() {
        let all = accept_languages();
        assert!(all.split(',').any(|tag| tag == "en-US") && all.split(',').any(|tag| tag == "en"));
        assert_eq!(engine_language("zh"), "zh-CN");
        assert_eq!(engine_language("ru"), "ru");
    }
}
