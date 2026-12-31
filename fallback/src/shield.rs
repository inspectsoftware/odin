use std::ffi::c_int;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use cef::*;
use odin_link::{Guarded, News, PageId};
use odin_shield::{Decision, Kind, Rules, Shield, ready_answer};

use crate::client::{free, text};
use crate::pages::{self, quoted, tell_tools};
use crate::wire::say;

const OWN_MESSAGES: c_int = 1 << 30;
const LONGEST_WAIT: i64 = 150;

type Lists = Option<(PathBuf, SystemTime)>;

struct Guards {
    shield: Shield,
    lists: Lists,
}

static GUARDS: Mutex<Option<Guards>> = Mutex::new(None);

#[derive(Default)]
pub struct Script {
    known: Option<String>,
    unsure: Option<String>,
    last: c_int,
    waiting: Option<Callback>,
}

fn guards() -> MutexGuard<'static, Option<Guards>> {
    GUARDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn renew(folder: Option<&str>, settings: serde_json::Value, plain: Vec<String>) {
    let settings: odin_shield::Settings = serde_json::from_value(settings).unwrap_or_default();
    let kind = settings.lists();
    let lists: Lists = folder.map(Path::new).and_then(|folder| {
        let file = kind.file(folder);
        let time = std::fs::metadata(&file).and_then(|data| data.modified()).ok()?;
        Some((file, time))
    });
    let known = guards().as_ref().is_some_and(|guards| guards.lists == lists);
    let rules = folder.filter(|_| !known).and_then(|folder| Rules::read(Path::new(folder), kind));
    let mut guards = guards();
    let guards = guards.get_or_insert_with(|| {
        let mut shield = Shield::new(settings.clone(), 0);
        shield.use_basic_rules();
        Guards { shield, lists: None }
    });
    guards.shield.set_settings(settings);
    guards.shield.allow_plain(plain);
    if let Some(rules) = rules {
        guards.shield.use_rules(rules);
        guards.lists = lists;
    }
}

fn kind_of(request: &Request) -> Kind {
    match request.resource_type() {
        ResourceType::MAIN_FRAME | ResourceType::NAVIGATION_PRELOAD_MAIN_FRAME => Kind::Page,
        ResourceType::SUB_FRAME | ResourceType::NAVIGATION_PRELOAD_SUB_FRAME => Kind::Frame,
        ResourceType::STYLESHEET => Kind::Style,
        ResourceType::SCRIPT | ResourceType::WORKER | ResourceType::SHARED_WORKER | ResourceType::SERVICE_WORKER => Kind::Script,
        ResourceType::IMAGE | ResourceType::FAVICON => Kind::Image,
        ResourceType::FONT_RESOURCE => Kind::Font,
        ResourceType::OBJECT | ResourceType::PLUGIN_RESOURCE => Kind::Object,
        ResourceType::MEDIA => Kind::Media,
        ResourceType::XHR => Kind::Fetch,
        ResourceType::PING => Kind::Ping,
        ResourceType::CSP_REPORT => Kind::CspReport,
        _ => Kind::Other,
    }
}

fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

#[derive(Clone)]
struct Origin {
    page: String,
    initiator: String,
    kind: Kind,
}

impl Origin {
    fn asks<'a>(&'a self, url: &'a str, method: &'a str) -> odin_shield::Request<'a> {
        odin_shield::Request {
            url,
            page: &self.page,
            referrer: Some(self.initiator.as_str()).filter(|initiator| is_web(initiator)),
            kind: self.kind,
            method,
            private: false,
        }
    }
}

pub fn guard(page: Option<PageId>, top: String, initiator: String, inner: bool, request: &mut Request) -> Option<ResourceRequestHandler> {
    guards().as_ref()?;
    let kind = kind_of(request);
    let page_url = if !inner && is_web(&initiator) { initiator.clone() } else { top };
    let origin = Origin { page: page_url, initiator, kind };
    Some(Requests::new(page, origin, Arc::default(), Arc::default()))
}

wrap_resource_request_handler! {
    struct Requests {
        page: Option<PageId>,
        origin: Origin,
        ready: Arc<Mutex<Option<String>>>,
        files: Arc<AtomicBool>,
    }

    impl ResourceRequestHandler {
        fn cookie_access_filter(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
        ) -> Option<CookieAccessFilter> {
            (self.origin.kind != Kind::Page).then(|| Cookies::new(self.origin.clone()))
        }

        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let Some(request) = request else { return ReturnValue::CONTINUE };
            let (url, method) = (free(request.url()), free(request.method()));
            let asked = self.origin.asks(&url, &method);
            let (decision, headers) = match guards().as_mut() {
                Some(guards) => (guards.shield.judge(&asked), guards.shield.request_headers(&asked)),
                None => return ReturnValue::CONTINUE,
            };
            let tell = |event: Guarded| {
                if let Some(page) = self.page {
                    say(News::Shielded { page, event });
                }
            };
            match decision {
                Decision::Redirect(better) if self.origin.kind == Kind::Page => {
                    request.set_url(Some(&better.as_str().into()));
                    if url.starts_with("http:") && better.starts_with("https:") {
                        tell(Guarded::Upgraded(better));
                    }
                    return ReturnValue::CONTINUE;
                }
                Decision::Redirect(answer) => {
                    tell(Guarded::Blocked(url));
                    if ready_answer(&answer).is_none() {
                        return ReturnValue::CANCEL;
                    }
                    *self.ready.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(answer);
                    return ReturnValue::CONTINUE;
                }
                Decision::Block => {
                    tell(if self.origin.kind == Kind::Page { Guarded::Looped(url) } else { Guarded::Blocked(url) });
                    return ReturnValue::CANCEL;
                }
                Decision::Allow => {}
            }
            if let (Some(page), Some(data)) = (self.page, request.post_data().filter(|_| self.origin.kind != Kind::Ping)) {
                let files = data.has_excluded_elements() != 0 || data.element_count() > 1;
                if !files || !self.files.swap(true, Ordering::Relaxed) {
                    say(News::Sending { page, files: files as i32 });
                }
            }
            for (name, value) in headers.add {
                request.set_header_by_name(Some(&(*name).into()), Some(&(*value).into()), 1);
            }
            if self.origin.kind != Kind::Page {
                return ReturnValue::CONTINUE;
            }
            tell(Guarded::Begun(url.clone()));
            match (self.page, callback) {
                (Some(page), Some(callback)) => {
                    let mut task = Prepare::new(page, url, callback.clone());
                    post_task(ThreadId::UI, Some(&mut task));
                    ReturnValue::CONTINUE_ASYNC
                }
                _ => ReturnValue::CONTINUE,
            }
        }

        fn on_resource_load_complete(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _response: Option<&mut Response>,
            _status: UrlrequestStatus,
            _received: i64,
        ) {
            if let Some(page) = self.page.filter(|_| self.files.swap(false, Ordering::Relaxed)) {
                say(News::Sending { page, files: -1 });
            }
        }

        fn resource_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let answer = self.ready.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()?;
            let (kind, body) = ready_answer(&answer)?;
            Some(Answer::new(kind, Arc::new(body), Arc::default()))
        }
    }
}

wrap_cookie_access_filter! {
    struct Cookies {
        origin: Origin,
    }

    impl CookieAccessFilter {
        fn can_send_cookie(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _cookie: Option<&Cookie>,
        ) -> c_int {
            welcome(&self.origin, request)
        }

        fn can_save_cookie(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _response: Option<&mut Response>,
            _cookie: Option<&Cookie>,
        ) -> c_int {
            welcome(&self.origin, request)
        }
    }
}

fn welcome(origin: &Origin, request: Option<&mut Request>) -> c_int {
    let Some(request) = request else { return 1 };
    let url = free(request.url());
    let refused = guards().as_ref().is_some_and(|guards| guards.shield.request_headers(&origin.asks(&url, "GET")).strip_cookie);
    !refused as c_int
}

wrap_resource_handler! {
    struct Answer {
        kind: String,
        body: Arc<Vec<u8>>,
        place: Arc<AtomicUsize>,
    }

    impl ResourceHandler {
        fn open(&self, _request: Option<&mut Request>, handle_request: Option<&mut c_int>, _callback: Option<&mut Callback>) -> c_int {
            if let Some(now) = handle_request {
                *now = 1;
            }
            1
        }

        fn response_headers(&self, response: Option<&mut Response>, response_length: Option<&mut i64>, _redirect_url: Option<&mut CefString>) {
            if let Some(response) = response {
                response.set_status(200);
                response.set_mime_type(Some(&self.kind.as_str().into()));
                response.set_header_by_name(Some(&"Access-Control-Allow-Origin".into()), Some(&"*".into()), 1);
            }
            if let Some(length) = response_length {
                *length = self.body.len() as i64;
            }
        }

        fn read(&self, data_out: *mut u8, bytes_to_read: c_int, bytes_read: Option<&mut c_int>, _callback: Option<&mut ResourceReadCallback>) -> c_int {
            let rest = &self.body[self.place.load(Ordering::Relaxed)..];
            let count = rest.len().min(bytes_to_read.max(0) as usize);
            unsafe { std::ptr::copy_nonoverlapping(rest.as_ptr(), data_out, count) };
            self.place.fetch_add(count, Ordering::Relaxed);
            if let Some(read) = bytes_read {
                *read = count as c_int;
            }
            (count > 0) as c_int
        }
    }
}

wrap_task! {
    struct Prepare {
        page: PageId,
        url: String,
        callback: Callback,
    }

    impl Task {
        fn execute(&self) {
            let script = guards().as_ref().map(|guards| guards.shield.script_for(&self.url, false)).filter(|script| !script.is_empty());
            let script = script.map(|script| {
                format!("(()=>{{const k=Symbol.for('guard');if(document[k])return;Object.defineProperty(document,k,{{value:1}});{script}}})()")
            });
            let Some((old, id, script)) = pages::page(self.page, |page| {
                let script = format!("{};{}", script.unwrap_or_default(), page.early);
                page.guard.last += 1;
                page.guard.unsure = Some(script.clone());
                (page.guard.known.take(), page.guard.last, script)
            }) else {
                return self.callback.cont();
            };
            if let Some(old) = old {
                take_out(self.page, &old);
            }
            let put_in = tell_tools(self.page, &format!("{{\"id\":{OWN_MESSAGES},\"method\":\"Page.enable\"}}"))
                && tell_tools(
                    self.page,
                    &format!("{{\"id\":{},\"method\":\"Page.addScriptToEvaluateOnNewDocument\",\"params\":{{\"source\":{}}}}}", OWN_MESSAGES + id, quoted(&script)),
                );
            if !put_in {
                return self.callback.cont();
            }
            let before = pages::page(self.page, |page| page.guard.waiting.replace(self.callback.clone())).flatten();
            if let Some(before) = before {
                before.cont();
            }
            let mut task = GoOn::new(self.page, id);
            post_delayed_task(ThreadId::UI, Some(&mut task), LONGEST_WAIT);
        }
    }
}

wrap_task! {
    struct GoOn {
        page: PageId,
        id: c_int,
    }

    impl Task {
        fn execute(&self) {
            go_on(self.page, self.id);
        }
    }
}

fn take_out(page: PageId, script: &str) {
    tell_tools(
        page,
        &format!("{{\"id\":{OWN_MESSAGES},\"method\":\"Page.removeScriptToEvaluateOnNewDocument\",\"params\":{{\"identifier\":{}}}}}", quoted(script)),
    );
}

pub fn make_sure(page: PageId) {
    let left = pages::page(page, |page| Some((page.browser.clone()?, page.guard.unsure.take()?))).flatten();
    if let Some((browser, script)) = left {
        pages::run_script(&browser, &script);
    }
}

fn go_on(page: PageId, id: c_int) {
    let waiting = pages::page(page, |page| if page.guard.last == id { page.guard.waiting.take() } else { None }).flatten();
    if let Some(callback) = waiting {
        callback.cont();
    }
}

pub fn script_is_in(page: PageId, message: c_int, result: &[u8]) -> bool {
    if message < OWN_MESSAGES {
        return false;
    }
    let id = message - OWN_MESSAGES;
    if id > 0 {
        let known = serde_json::from_slice::<serde_json::Value>(result).ok().and_then(|answer| Some(answer["identifier"].as_str()?.to_owned()));
        let late = pages::page(page, |page| {
            if page.guard.last != id {
                return known;
            }
            if known.is_some() {
                page.guard.unsure = None;
            }
            page.guard.known = known;
            None
        });
        if let Some(late) = late.flatten() {
            take_out(page, &late);
        }
        go_on(page, id);
    }
    true
}

wrap_request_context_handler! {
    struct Workers;

    impl RequestContextHandler {
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _is_navigation: c_int,
            _is_download: c_int,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut c_int>,
        ) -> Option<ResourceRequestHandler> {
            guard(None, String::new(), text(request_initiator), false, request?)
        }
    }
}

pub fn context() -> Option<RequestContext> {
    let mut whole = request_context_get_global_context()?;
    request_context_cef_create_context_shared(Some(&mut whole), Some(&mut Workers::new()))
}
