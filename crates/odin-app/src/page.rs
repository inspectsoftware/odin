use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use http::{HeaderMap, HeaderName, HeaderValue, header};
use odin_link::Guarded;
use odin_shield::{Decision, Kind, RequestHeaders, Shield, ready_answer, site_of};
use servo::{
    AuthenticationRequest, CreateNewWebViewRequest, EmbedderControl, EmbedderControlId, JSValue, LoadStatus, NavigationRequest, PermissionRequest, ScreenGeometry, ServoDelegate, UserScript, WebResourceLoad,
    WebResourceRequest, WebResourceResponse, WebView, WebViewDelegate, WebViewId,
};
use url::Url;

use crate::downloads::looks_like_file;
use crate::route::{self, Choices, Engine};

pub enum PageEvent {
    Address { url: Url, place: usize, arrived: bool, trail: Vec<String> },
    Title(Option<String>),
    Load(LoadStatus),
    Icon,
    Frame,
    Cursor,
    Status(Option<String>),
    Closed,
    Crashed(String),
    New(CreateNewWebViewRequest),
    Control(EmbedderControl),
    HideControl(EmbedderControlId),
    Fullscreen(bool),
    Media(bool),
    Reroute(Url),
    Better(Url),
    Shielded(Guarded),
    Sent,
    Login(AuthenticationRequest),
    Permission(PermissionRequest),
    File { url: Url, from: Option<Url>, whole: bool },
    Save,
    Outside(String),
}

#[derive(Default)]
pub struct Delegate {
    queue: RefCell<Vec<(WebViewId, PageEvent)>>,
    files: RefCell<HashSet<(WebViewId, Url)>>,
    begun: RefCell<HashMap<WebViewId, Url>>,
    moving: RefCell<HashMap<WebViewId, Url>>,
    from_file: RefCell<HashSet<WebViewId>>,
    pages: RefCell<HashSet<(WebViewId, Url)>>,
    sent: RefCell<HashSet<WebViewId>>,
    scripts: RefCell<HashMap<WebViewId, Rc<UserScript>>>,
    pub shield: RefCell<Shield>,
    pub private: Cell<bool>,
    pub choices: RefCell<Choices>,
    pub screen: Cell<Option<(ScreenSize, ScreenSize, ScreenRect)>>,
}

type ScreenSize = servo::DeviceIntSize;
type ScreenRect = servo::DeviceIntRect;

pub struct Guard;

impl ServoDelegate for Guard {
    fn load_web_resource(&self, load: WebResourceLoad) {
        if matches!(load.request().url.scheme(), "file" | "chrome") {
            refuse(load);
        }
    }
}

pub fn refuse(load: WebResourceLoad) {
    let answer = WebResourceResponse::new(load.request().url.clone().into_url());
    load.intercept(answer).cancel();
}

fn let_through(load: WebResourceLoad, orders: RequestHeaders) {
    if orders == RequestHeaders::default() {
        return;
    }
    let mut headers: HeaderMap = orders.add.iter().filter_map(|(name, value)| Some((HeaderName::from_bytes(name.as_bytes()).ok()?, HeaderValue::from_static(value)))).collect();
    if orders.strip_cookie {
        headers.insert(header::COOKIE, HeaderValue::from_static(""));
    }
    let answer = WebResourceResponse::new(load.request().url.clone().into_url()).status_code(http::StatusCode::CONTINUE).headers(headers);
    load.intercept(answer).finish();
}

fn replace(load: WebResourceLoad, kind: &str, body: Vec<u8>) {
    let mut headers = HeaderMap::new();
    if let Ok(kind) = HeaderValue::from_str(kind) {
        headers.insert(header::CONTENT_TYPE, kind);
    }
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    let answer = WebResourceResponse::new(load.request().url.clone().into_url()).headers(headers);
    let mut answer = load.intercept(answer);
    answer.send_body_data(body);
    answer.finish();
}

fn kind_of(request: &WebResourceRequest) -> Kind {
    if request.is_for_main_frame {
        return Kind::Page;
    }
    match request.destination.as_str() {
        "document" | "frame" | "iframe" => Kind::Frame,
        "audioworklet" | "paintworklet" | "script" | "serviceworker" | "sharedworker" | "worker" | "xslt" => Kind::Script,
        "style" => Kind::Style,
        "image" => Kind::Image,
        "font" => Kind::Font,
        "audio" | "video" | "track" => Kind::Media,
        "embed" | "object" => Kind::Object,
        "report" => Kind::CspReport,
        "" | "json" => Kind::Fetch,
        _ => Kind::Other,
    }
}

fn whole(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_fragment(None);
    url
}

fn same(one: &Url, other: &Url) -> bool {
    let plain = |url: &Url| {
        let mut url = whole(url);
        if url.scheme() == "http" {
            let _ = url.set_scheme("https");
        }
        url
    };
    plain(one) == plain(other)
}

fn is_file(url: &Url) -> bool {
    url.scheme() == "file"
}

impl Delegate {
    pub fn take(&self) -> Vec<(WebViewId, PageEvent)> {
        self.queue.take()
    }

    pub fn trust_file(&self, id: WebViewId, url: &Url) {
        if is_file(url) && url.host_str().is_none() {
            self.files.borrow_mut().insert((id, whole(url)));
        }
    }

    pub fn opened_by_file(&self, id: WebViewId) {
        self.from_file.borrow_mut().insert(id);
    }

    pub fn forget_load(&self, id: WebViewId) {
        self.begun.borrow_mut().remove(&id);
    }

    pub fn forget_view(&self, id: WebViewId) {
        self.forget_load(id);
        self.moving.borrow_mut().remove(&id);
        self.from_file.borrow_mut().remove(&id);
        self.sent.borrow_mut().remove(&id);
        self.scripts.borrow_mut().remove(&id);
        self.files.borrow_mut().retain(|(view, _)| *view != id);
        self.pages.borrow_mut().retain(|(view, _)| *view != id);
    }

    pub fn load_begun(&self, id: WebViewId, url: &Url) -> bool {
        self.begun.borrow().get(&id).is_some_and(|begun| same(begun, url))
    }

    pub fn is_moving(&self, id: WebViewId) -> bool {
        self.moving.borrow().contains_key(&id)
    }

    pub fn is_page(&self, id: WebViewId, url: &Url) {
        self.pages.borrow_mut().insert((id, whole(url)));
    }

    pub fn was_sent(&self, id: WebViewId) -> bool {
        self.sent.borrow().contains(&id)
    }

    pub fn stayed(&self, id: WebViewId) {
        self.forget_load(id);
        self.moving.borrow_mut().remove(&id);
    }

    fn take_file(&self, view: &WebView, load: WebResourceLoad, url: &Url, main: bool) -> Option<WebResourceLoad> {
        let request = load.request();
        if request.method.as_str() != "GET" || !looks_like_file(url, !main) || self.pages.borrow().contains(&(view.id(), whole(url))) {
            return Some(load);
        }
        let from = request.referrer_url.as_ref().map(|from| from.clone().into_url());
        load.intercept(WebResourceResponse::new(url.clone()).status_code(http::StatusCode::NO_CONTENT)).finish();
        self.tell(view.id(), PageEvent::File { url: url.clone(), from, whole: main });
        None
    }

    pub fn ask_if_ready(self: &Rc<Self>, view: &WebView) {
        let delegate = self.clone();
        let id = view.id();
        view.evaluate_javascript("document.readyState", move |state| {
            if matches!(state, Ok(JSValue::String(state)) if state == "complete") && !delegate.is_moving(id) {
                delegate.tell(id, PageEvent::Load(LoadStatus::Complete));
            }
        });
    }

    pub fn look_for_media(self: &Rc<Self>, view: &WebView) {
        let delegate = self.clone();
        let id = view.id();
        view.evaluate_javascript("!!document.querySelector('video, audio')", move |found| {
            delegate.tell(id, PageEvent::Media(matches!(found, Ok(JSValue::Boolean(true)))));
        });
    }

    fn shows_file(&self, view: &WebView) -> bool {
        view.url().map_or_else(|| self.from_file.borrow().contains(&view.id()), |url| is_file(&url))
    }

    fn page_of(&self, view: &WebView, referrer: Option<&str>) -> String {
        let shown = view.url().map(String::from);
        let Some(moving) = self.moving.borrow().get(&view.id()).map(|url| url.as_str().to_owned()) else {
            return shown.unwrap_or_default();
        };
        let Some(shown) = shown else {
            return moving;
        };
        if referrer.is_some_and(|referrer| site_of(referrer) == site_of(&moving)) { moving } else { shown }
    }

    fn guard(&self, view: &WebView, load: WebResourceLoad, url: &Url) -> Option<(WebResourceLoad, RequestHeaders)> {
        let request = load.request();
        let kind = kind_of(request);
        let referrer = request.referrer_url.as_ref().map(|url| url.as_str().to_owned());
        let page = if kind == Kind::Page { String::new() } else { self.page_of(view, referrer.as_deref()) };
        let asked = odin_shield::Request {
            url: url.as_str(),
            page: &page,
            referrer: referrer.as_deref(),
            kind,
            method: request.method.as_str(),
            private: self.private.get(),
        };
        let decision = self.shield.borrow_mut().judge(&asked);
        let orders = self.shield.borrow().request_headers(&asked);
        let better = match decision {
            Decision::Allow if kind == Kind::Page => {
                let load = self.take_file(view, load, url, true)?;
                self.tell(view.id(), PageEvent::Shielded(Guarded::Begun(url.as_str().to_owned())));
                self.put_in_script(view, url);
                return Some((load, orders));
            }
            Decision::Allow if kind == Kind::Frame => return Some((self.take_file(view, load, url, false)?, orders)),
            Decision::Allow => return Some((load, orders)),
            Decision::Block => None,
            Decision::Redirect(better) => Some(better),
        };
        if kind == Kind::Page {
            refuse(load);
            match better.map(|better| Url::parse(&better)) {
                Some(Ok(better)) => {
                    if url.scheme() == "http" && better.scheme() == "https" {
                        self.tell(view.id(), PageEvent::Shielded(Guarded::Upgraded(better.as_str().to_owned())));
                    }
                    self.tell(view.id(), PageEvent::Better(better));
                }
                Some(Err(_)) => {}
                None => self.tell(view.id(), PageEvent::Shielded(Guarded::Looped(url.as_str().to_owned()))),
            }
            return None;
        }
        self.tell(view.id(), PageEvent::Shielded(Guarded::Blocked(url.as_str().to_owned())));
        match better.as_deref().and_then(ready_answer) {
            Some((kind, body)) => replace(load, &kind, body),
            None => refuse(load),
        }
        None
    }

    pub fn put_in_script(&self, view: &WebView, url: &Url) {
        let Some(manager) = view.user_content_manager() else {
            return;
        };
        if let Some(old) = self.scripts.borrow_mut().remove(&view.id()) {
            manager.remove_script(old);
        }
        let script = self.shield.borrow().script_for(url.as_str(), self.private.get());
        if !script.is_empty() {
            let script = Rc::new(UserScript::new(script, None));
            manager.add_script(script.clone());
            self.scripts.borrow_mut().insert(view.id(), script);
        }
    }

    fn push(&self, view: WebView, event: PageEvent) {
        self.tell(view.id(), event);
    }

    fn tell(&self, id: WebViewId, event: PageEvent) {
        self.queue.borrow_mut().push((id, event));
    }
}

impl WebViewDelegate for Delegate {
    fn screen_geometry(&self, _view: WebView) -> Option<ScreenGeometry> {
        self.screen.get().map(|(size, available_size, window_rect)| ScreenGeometry { size, available_size, window_rect })
    }

    fn request_navigation(&self, view: WebView, request: NavigationRequest) {
        if is_file(&request.url) && (!self.shows_file(&view) || request.url.host_str().is_some()) {
            request.deny();
        } else if request.url.scheme() == "odin-save" {
            self.push(view, PageEvent::Save);
            request.deny();
        } else if odin_link::is_outside(request.url.as_str()) {
            self.push(view, PageEvent::Outside(request.url.as_str().to_owned()));
            request.deny();
        }
    }

    fn load_web_resource(&self, view: WebView, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.clone().into_url();
        if request.is_for_main_frame
            && request.method.as_str() == "GET"
            && !route::signs_in(&url)
            && route::engine(&url, &self.choices.borrow()) == Engine::Chromium
        {
            refuse(load);
            self.push(view, PageEvent::Reroute(url));
            return;
        }
        let Some((load, orders)) = self.guard(&view, load, &url) else {
            return;
        };
        let request = load.request();
        if request.is_for_main_frame {
            if !request.is_redirect {
                self.begun.borrow_mut().insert(view.id(), url.clone());
                if request.method.as_str() == "GET" {
                    self.sent.borrow_mut().remove(&view.id());
                } else {
                    self.sent.borrow_mut().insert(view.id());
                }
            }
            self.moving.borrow_mut().insert(view.id(), url.clone());
        } else if !matches!(request.method.as_str(), "GET" | "HEAD" | "OPTIONS") {
            self.tell(view.id(), PageEvent::Sent);
        }
        let fine = match url.scheme() {
            "file" => {
                url.host_str().is_none() && (self.shows_file(&view) || request.is_for_main_frame && self.files.borrow().contains(&(view.id(), whole(&url))))
            }
            "chrome" => url.path() != "allowcert",
            _ => true,
        };
        if fine { let_through(load, orders) } else { refuse(load) }
    }

    fn notify_history_changed(&self, view: WebView, entries: Vec<Url>, place: usize) {
        let Some(url) = entries.get(place).cloned() else {
            return;
        };
        self.trust_file(view.id(), &url);
        let arrived = self.moving.borrow().get(&view.id()).is_some_and(|moving| same(moving, &url));
        if arrived {
            self.moving.borrow_mut().remove(&view.id());
        }
        let trail = entries.into_iter().map(|url| crate::address::without_password(url).into()).collect();
        self.push(view, PageEvent::Address { url, place, arrived, trail });
    }

    fn notify_page_title_changed(&self, view: WebView, title: Option<String>) {
        self.push(view, PageEvent::Title(title));
    }

    fn notify_load_status_changed(&self, view: WebView, status: LoadStatus) {
        self.push(view, PageEvent::Load(status));
    }

    fn notify_favicon_changed(&self, view: WebView) {
        self.push(view, PageEvent::Icon);
    }

    fn notify_new_frame_ready(&self, view: WebView) {
        self.push(view, PageEvent::Frame);
    }

    fn notify_cursor_changed(&self, view: WebView, _cursor: servo::Cursor) {
        self.push(view, PageEvent::Cursor);
    }

    fn notify_status_text_changed(&self, view: WebView, status: Option<String>) {
        self.push(view, PageEvent::Status(status));
    }

    fn notify_closed(&self, view: WebView) {
        self.push(view, PageEvent::Closed);
    }

    fn notify_crashed(&self, view: WebView, reason: String, _backtrace: Option<String>) {
        self.push(view, PageEvent::Crashed(reason));
    }

    fn notify_fullscreen_state_changed(&self, view: WebView, fullscreen: bool) {
        self.push(view, PageEvent::Fullscreen(fullscreen));
    }

    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        self.push(parent, PageEvent::New(request));
    }

    fn request_authentication(&self, view: WebView, request: AuthenticationRequest) {
        self.push(view, PageEvent::Login(request));
    }

    fn request_permission(&self, view: WebView, request: PermissionRequest) {
        self.push(view, PageEvent::Permission(request));
    }

    fn show_embedder_control(&self, view: WebView, control: EmbedderControl) {
        self.push(view, PageEvent::Control(control));
    }

    fn hide_embedder_control(&self, view: WebView, id: EmbedderControlId) {
        self.push(view, PageEvent::HideControl(id));
    }
}
