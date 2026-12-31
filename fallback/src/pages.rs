use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_int;

use cef::*;
use odin_link::{Button, DownloadOrder, Edit, Held, Input, KeyStage, News, Order, PageId, Size};

use crate::client;
use crate::data;
use crate::frames::{Card, Frames, Ready};
use crate::permits;
use crate::shield;
use crate::wire::say;

const FIRST_CHILD: PageId = 1 << 32;
const TRIES: u32 = 8;
const TRY_AGAIN_AFTER: i64 = 500;
const NOWHERE: Range = Range { from: u32::MAX, to: u32::MAX };

pub enum Request {
    Dialog(JsdialogCallback),
    Leave(JsdialogCallback, PageId),
    Login(AuthCallback),
    Media(MediaAccessCallback, u32),
    Prompt(PermissionPromptCallback, u64),
    Files(FileDialogCallback),
    Save(BeforeDownloadCallback, u32),
}

pub struct Page {
    pub browser: Option<Browser>,
    pub size: Size,
    pub frames: Frames,
    pub zoom: f64,
    pub muted: bool,
    pub style: String,
    pub observer: Option<Registration>,
    pub guard: shield::Script,
    pub early: String,
    pub only_asked: bool,
    popup: Option<(PageId, c_int)>,
}

impl Page {
    fn new(size: Size, early: String) -> Self {
        Self {
            browser: None,
            size,
            frames: Frames::default(),
            zoom: 1.0,
            muted: false,
            style: String::new(),
            observer: None,
            guard: shield::Script::default(),
            early,
            only_asked: false,
            popup: None,
        }
    }
}

#[derive(Default)]
struct State {
    pages: HashMap<PageId, Page>,
    requests: HashMap<u64, Request>,
    downloads: HashMap<u32, DownloadItemCallback>,
    refused: HashSet<u32>,
    card: Option<Card>,
    failures: u32,
    repainting: bool,
    last: u64,
    children: u64,
    rate: u32,
    leaving: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn with<R>(work: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|state| work(&mut state.borrow_mut()))
}

pub fn page<R>(id: PageId, work: impl FnOnce(&mut Page) -> R) -> Option<R> {
    with(|state| state.pages.get_mut(&id).map(work))
}

fn host(id: PageId) -> Option<BrowserHost> {
    page(id, |page| page.browser.clone()).flatten()?.host()
}

fn browser(id: PageId) -> Option<Browser> {
    page(id, |page| page.browser.clone()).flatten()
}

pub fn frame_rate(rate: u32) {
    with(|state| state.rate = rate.clamp(1, 60));
}

pub fn request(request: Request) -> u64 {
    with(|state| {
        state.last += 1;
        state.requests.insert(state.last, request);
        state.last
    })
}

pub fn forget_prompt(prompt: u64) {
    let gone = with(|state| {
        let id = state.requests.iter().find_map(|(id, request)| match request {
            Request::Prompt(_, known) if *known == prompt => Some(*id),
            _ => None,
        })?;
        Some((id, state.requests.remove(&id)))
    });
    if let Some((id, _)) = gone {
        say(News::PermissionGone { request: id });
    }
}

pub fn child(opener: PageId, popup: c_int) -> PageId {
    with(|state| {
        let id = FIRST_CHILD + state.children;
        state.children += 1;
        let (size, early) = state.pages.get(&opener).map_or((Size { width: 800, height: 600, scale: 1.0 }, String::new()), |page| (page.size, page.early.clone()));
        state.pages.insert(id, Page { popup: Some((opener, popup)), ..Page::new(size, early) });
        id
    })
}

pub fn aborted(opener: PageId, popup: c_int) {
    if let Some(id) = with(|state| state.pages.iter().find_map(|(id, page)| (page.popup == Some((opener, popup))).then_some(*id))) {
        closed(id);
    }
}

pub fn window() -> WindowInfo {
    WindowInfo { shared_texture_enabled: 1, ..WindowInfo::default() }.set_as_windowless(Default::default())
}

pub fn settings() -> BrowserSettings {
    BrowserSettings {
        windowless_frame_rate: with(|state| state.rate) as c_int,
        background_color: 0xFFFF_FFFF,
        ..Default::default()
    }
}

pub fn created(id: PageId, browser: Browser) {
    let Some((zoom, muted)) = page(id, |page| {
        page.browser = Some(browser.clone());
        page.popup = None;
        (page.zoom, page.muted)
    }).filter(|_| !with(|state| state.leaving)) else {
        if let Some(host) = browser.host() {
            host.close_browser(1);
        }
        return;
    };
    if let Some(host) = browser.host() {
        if muted {
            host.set_audio_muted(1);
        }
        if zoom != 1.0 {
            host.set_zoom_level(level(zoom));
        }
    }
}

pub fn only_asked(id: PageId) -> bool {
    let only = page(id, |page| std::mem::take(&mut page.only_asked)).unwrap_or(false);
    if only {
        say(News::Leaves { page: id, may: true });
    }
    only
}

pub fn closed(id: PageId) {
    let gone = with(|state| state.pages.remove(&id));
    drop(gone);
    permits::left(id);
    say(News::Closed { page: id });
    if with(|state| state.leaving && state.pages.values().all(|page| page.browser.is_none())) {
        quit_message_loop();
    }
}

pub fn clear() {
    let state = STATE.with(|state| state.take());
    drop(state);
}

pub fn draw(id: PageId, work: impl FnOnce(&mut Frames, &Card) -> windows::core::Result<Option<Ready>>) {
    let mut again = false;
    let ready = with(|state| {
        if state.card.is_none() {
            state.card = Card::new().ok();
        }
        let page = state.pages.get_mut(&id)?;
        let ready = state.card.as_ref().and_then(|card| work(&mut page.frames, card).ok());
        if ready.is_none() {
            state.card = None;
            state.pages.values_mut().for_each(|page| page.frames.start_over());
            again = !state.repainting && state.failures < TRIES;
            state.repainting |= again;
            state.failures += u32::from(again);
        }
        let ready = ready.flatten();
        if ready.is_some() {
            state.failures = 0;
        }
        ready
    });
    if again {
        post_delayed_task(ThreadId::UI, Some(&mut Repaint::new()), TRY_AGAIN_AFTER);
    }
    if let Some(ready) = ready {
        say(News::Frame {
            page: id,
            period: ready.period,
            slot: ready.slot,
            stamp: ready.stamp,
            texture: ready.texture,
            width: ready.width,
            height: ready.height,
        });
    }
}

wrap_task! {
    struct Repaint;

    impl Task {
        fn execute(&self) {
            let browsers = with(|state| {
                state.repainting = false;
                state.pages.values().filter_map(|page| page.browser.clone()).collect::<Vec<_>>()
            });
            for host in browsers.iter().filter_map(ImplBrowser::host) {
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }
}

pub fn download_seen(download: u32, callback: DownloadItemCallback, over: bool) {
    let refused = with(|state| if over { state.refused.remove(&download) } else { state.refused.contains(&download) });
    if refused && !over {
        callback.cancel();
    }
    let old = with(|state| match over {
        true => state.downloads.remove(&download),
        false => state.downloads.insert(download, callback),
    });
    drop(old);
}

fn flags(held: Held) -> u32 {
    [
        (held.caps, 1),
        (held.shift, 1 << 1),
        (held.control, 1 << 2),
        (held.alt, 1 << 3),
        (held.left, 1 << 4),
        (held.middle, 1 << 5),
        (held.right, 1 << 6),
        (held.keypad, 1 << 9),
        (held.repeat, 1 << 13),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |all, (_, bit)| all | bit)
}

fn level(factor: f64) -> f64 {
    factor.max(0.05).ln() / 1.2f64.ln()
}

fn input(id: PageId, input: Input) {
    let Some(host) = host(id) else { return };
    let scale = page(id, |page| page.size.scale).unwrap_or(1.0).max(0.1);
    let mouse = |x: i32, y: i32, held: Held| MouseEvent {
        x: (x as f32 / scale) as c_int,
        y: (y as f32 / scale) as c_int,
        modifiers: flags(held),
    };
    match input {
        Input::Move { x, y, held } => host.send_mouse_move_event(Some(&mouse(x, y, held)), 0),
        Input::Leave => host.send_mouse_move_event(Some(&mouse(-1, -1, Held::default())), 1),
        Input::Press { x, y, button, down, count, held } => {
            let button = match button {
                Button::Left => MouseButtonType::LEFT,
                Button::Middle => MouseButtonType::MIDDLE,
                Button::Right => MouseButtonType::RIGHT,
            };
            host.send_mouse_click_event(Some(&mouse(x, y, held)), button, !down as c_int, count);
        }
        Input::Wheel { x, y, dx, dy, held } => {
            host.send_mouse_wheel_event(Some(&mouse(x, y, held)), dx, dy);
        }
        Input::Key { stage, code, native, letter, held } => host.send_key_event(Some(&KeyEvent {
            type_: match stage {
                KeyStage::Down => KeyEventType::RAWKEYDOWN,
                KeyStage::Up => KeyEventType::KEYUP,
                KeyStage::Text => KeyEventType::CHAR,
            },
            modifiers: flags(held),
            windows_key_code: if stage == KeyStage::Text { letter as c_int } else { code },
            native_key_code: native,
            is_system_key: (held.alt && !held.control) as c_int,
            character: letter,
            unmodified_character: letter,
            ..Default::default()
        })),
        Input::Compose { text, from, to } => {
            let line = CompositionUnderline {
                range: Range { from: 0, to: text.encode_utf16().count() as u32 },
                color: 0xFF00_0000,
                ..Default::default()
            };
            host.ime_set_composition(Some(&text.as_str().into()), Some(&[line]), Some(&NOWHERE), Some(&Range { from, to }));
        }
        Input::Commit { text } => host.ime_commit_text(Some(&text.as_str().into()), Some(&NOWHERE), 0),
        Input::CancelCompose => host.ime_cancel_composition(),
    }
}

fn edit(id: PageId, edit: Edit) {
    let Some(frame) = browser(id).and_then(|browser| browser.focused_frame().or_else(|| browser.main_frame())) else {
        return;
    };
    match edit {
        Edit::Undo => frame.undo(),
        Edit::Redo => frame.redo(),
        Edit::Cut => frame.cut(),
        Edit::Copy => frame.copy(),
        Edit::Paste => frame.paste(),
        Edit::PastePlain => frame.paste_and_match_style(),
        Edit::Delete => frame.del(),
        Edit::SelectAll => frame.select_all(),
    }
}

pub fn run_script(browser: &Browser, code: &str) {
    if let Some(frame) = browser.main_frame() {
        frame.execute_java_script(Some(&code.into()), None, 0);
    }
}

pub fn dress(id: PageId) {
    let Some((browser, style)) = page(id, |page| Some((page.browser.clone()?, page.style.clone()))).flatten() else {
        return;
    };
    if style.is_empty() {
        return;
    }
    let text: String = style
        .chars()
        .flat_map(|letter| match letter {
            '\\' => vec!['\\', '\\'],
            '`' => vec!['\\', '`'],
            '$' => vec!['\\', '$'],
            other => vec![other],
        })
        .collect();
    run_script(
        &browser,
        &format!(
            "(()=>{{const k=Symbol.for('style');let s=document[k];if(!s){{s=new CSSStyleSheet();Object.defineProperty(document,k,{{value:s}});document.adoptedStyleSheets=[...document.adoptedStyleSheets,s]}}s.replaceSync(`{text}`)}})()"
        ),
    );
}

pub fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            other if (other as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", other as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub fn tell_tools(id: PageId, message: &str) -> bool {
    let Some(host) = host(id) else { return false };
    if page(id, |page| page.observer.is_none()) == Some(true) {
        let mut observer = client::Observer::new(id);
        let registration = host.add_dev_tools_message_observer(Some(&mut observer));
        page(id, |page| page.observer = registration);
    }
    host.send_dev_tools_message(Some(message.as_bytes())) == 1
}

fn ask(id: PageId, question: u64, code: &str) {
    let message = format!(
        "{{\"id\":{question},\"method\":\"Runtime.evaluate\",\"params\":{{\"expression\":{},\"returnByValue\":true,\"awaitPromise\":true}}}}",
        quoted(code)
    );
    tell_tools(id, &message);
}

fn cookie(biscuit: odin_link::Biscuit) {
    let Some(manager) = cookie_manager_get_global_manager(None) else { return };
    let mut cookie = Cookie {
        size: size_of::<cef::sys::_cef_cookie_t>(),
        name: biscuit.name.as_str().into(),
        value: biscuit.value.as_str().into(),
        domain: biscuit.domain.as_str().into(),
        path: biscuit.path.as_str().into(),
        secure: biscuit.secure as c_int,
        httponly: biscuit.http_only as c_int,
        ..Default::default()
    };
    if let Some(expires) = biscuit.expires {
        const UNIX_IN_WINDOWS: i64 = 11_644_473_600;
        cookie.has_expires = 1;
        cookie.expires = Basetime { val: (expires + UNIX_IN_WINDOWS) * 1_000_000 };
    }
    manager.set_cookie(Some(&biscuit.url.as_str().into()), Some(&cookie), None);
}

fn refuse_download(download: u32) {
    with(|state| state.refused.insert(download));
    if let Some(callback) = with(|state| state.downloads.remove(&download)) {
        callback.cancel();
    }
}

fn leave(callback: &JsdialogCallback, id: PageId, may: bool) {
    callback.cont(may as c_int, None);
    if !may {
        page(id, |page| page.only_asked = false);
        say(News::Leaves { page: id, may });
    }
}

fn refuse(request: u64) {
    match with(|state| state.requests.remove(&request)) {
        Some(Request::Leave(callback, page)) => leave(&callback, page, false),
        Some(Request::Dialog(callback)) => callback.cont(0, None),
        Some(Request::Media(callback, _)) => callback.cancel(),
        Some(Request::Prompt(callback, _)) => callback.cont(PermissionRequestResult::DISMISS),
        Some(Request::Login(callback)) => callback.cancel(),
        Some(Request::Files(callback)) => callback.cancel(),
        Some(Request::Save(_, download)) => refuse_download(download),
        None => {}
    }
}

pub fn obey(order: Order) {
    match order {
        Order::Setup(_) => {}
        Order::Open { page: id, url, size, shown, muted, zoom, early } => {
            with(|state| state.pages.insert(id, Page { zoom, muted, ..Page::new(size, early) }));
            let mut client = client::Window::new(id);
            let browser = browser_host_create_browser_sync(
                Some(&window()),
                Some(&mut client),
                Some(&url.as_str().into()),
                Some(&settings()),
                None,
                shield::context().as_mut(),
            );
            match browser {
                Some(browser) if !shown => {
                    if let Some(host) = browser.host() {
                        host.was_hidden(1);
                    }
                }
                Some(_) => {}
                None => closed(id),
            }
        }
        Order::AskToClose { page: id } => match host(id) {
            Some(host) => {
                page(id, |page| page.only_asked = false);
                host.close_browser(0);
            }
            None => closed(id),
        },
        Order::AskToLeave { page: id } => match host(id) {
            Some(host) => {
                page(id, |page| page.only_asked = true);
                host.close_browser(0);
            }
            None => say(News::Leaves { page: id, may: true }),
        },
        Order::Close { page: id } => match host(id) {
            Some(host) => {
                page(id, |page| page.only_asked = false);
                host.close_browser(1);
            }
            None => closed(id),
        },
        Order::Load { page: id, url } => {
            if let Some(frame) = browser(id).and_then(|browser| browser.main_frame()) {
                frame.load_url(Some(&url.as_str().into()));
            }
        }
        Order::Reload { page: id, afresh } => {
            if let Some(browser) = browser(id) {
                if afresh { browser.reload_ignore_cache() } else { browser.reload() }
            }
        }
        Order::Stop { page: id } => {
            if let Some(browser) = browser(id) {
                browser.stop_load();
            }
        }
        Order::Back { page: id } => {
            if let Some(browser) = browser(id) {
                browser.go_back();
            }
        }
        Order::Forward { page: id } => {
            if let Some(browser) = browser(id) {
                browser.go_forward();
            }
        }
        Order::Resize { page: id, size } => {
            let old = page(id, |page| std::mem::replace(&mut page.size, size));
            if let Some(host) = host(id)
                && old != Some(size)
            {
                if old.is_none_or(|old| old.scale != size.scale) {
                    host.notify_screen_info_changed();
                }
                host.was_resized();
            }
        }
        Order::Show { page: id, shown, period } => {
            if shown {
                page(id, |page| page.frames.begin(period));
            }
            if let Some(host) = host(id) {
                host.was_hidden(!shown as c_int);
                if shown {
                    host.invalidate(PaintElementType::VIEW);
                }
            }
        }
        Order::Focus { page: id, focused } => {
            if let Some(host) = host(id) {
                host.set_focus(focused as c_int);
            }
        }
        Order::Input { page: id, input: what } => input(id, what),
        Order::Edit { page: id, edit: what } => edit(id, what),
        Order::Find { page: id, text, forward, again, case } => {
            if let Some(host) = host(id) {
                host.find(Some(&text.as_str().into()), forward as c_int, case as c_int, again as c_int);
            }
        }
        Order::StopFind { page: id } => {
            if let Some(host) = host(id) {
                host.stop_finding(0);
            }
        }
        Order::Zoom { page: id, factor } => {
            page(id, |page| page.zoom = factor);
            if let Some(host) = host(id) {
                host.set_zoom_level(level(factor));
            }
        }
        Order::Mute { page: id, muted } => {
            page(id, |page| page.muted = muted);
            if let Some(host) = host(id) {
                host.set_audio_muted(muted as c_int);
            }
        }
        Order::Script { page: id, code } => {
            if let Some(browser) = browser(id) {
                run_script(&browser, &code);
            }
        }
        Order::Ask { page: id, question, code } => ask(id, question, &code),
        Order::Style { page: id, css } => {
            page(id, |page| page.style = css);
            dress(id);
        }
        Order::LeaveFullscreen { page: id } => {
            if let Some(host) = host(id) {
                host.exit_fullscreen(1);
            }
        }
        Order::Used { page: id, slot, stamp } => {
            page(id, |page| page.frames.returned(slot, stamp));
            draw(id, |frames, card| frames.pending(card));
        }
        Order::Answer { request, yes, text } => match with(|state| state.requests.remove(&request)) {
            Some(Request::Dialog(callback)) => callback.cont(yes as c_int, Some(&text.as_str().into())),
            Some(Request::Leave(callback, page)) => leave(&callback, page, yes),
            Some(Request::Media(callback, wants)) if yes => callback.cont(wants),
            Some(Request::Media(callback, _)) => callback.cancel(),
            Some(Request::Prompt(callback, _)) => {
                permits::answered(request, yes, &text);
                callback.cont(match (yes, text.as_str()) {
                    (true, _) => PermissionRequestResult::ACCEPT,
                    (false, "later") => PermissionRequestResult::DISMISS,
                    (false, _) => PermissionRequestResult::DENY,
                });
            }
            _ => {}
        },
        Order::Refuse { request } => refuse(request),
        Order::Login { request, name, password } => {
            if let Some(Request::Login(callback)) = with(|state| state.requests.remove(&request)) {
                match name {
                    Some(name) => callback.cont(Some(&name.as_str().into()), Some(&password.as_str().into())),
                    None => callback.cancel(),
                }
            }
        }
        Order::Files { request, paths } => {
            if let Some(Request::Files(callback)) = with(|state| state.requests.remove(&request)) {
                if paths.is_empty() {
                    callback.cancel();
                } else {
                    let mut list = CefStringList::new();
                    for path in &paths {
                        list.append(path);
                    }
                    callback.cont(Some(&mut list));
                }
            }
        }
        Order::Save { request, path } => {
            if let Some(Request::Save(callback, download)) = with(|state| state.requests.remove(&request)) {
                match path {
                    Some(path) => callback.cont(Some(&path.as_str().into()), 0),
                    None => refuse_download(download),
                }
            }
        }
        Order::Download { page: id, url } => {
            if let Some(host) = host(id) {
                host.start_download(Some(&url.as_str().into()));
            }
        }
        Order::DownloadTo { download, order } => {
            if let Some(callback) = with(|state| state.downloads.get(&download).cloned()) {
                match order {
                    DownloadOrder::Pause => callback.pause(),
                    DownloadOrder::Resume => callback.resume(),
                    DownloadOrder::Cancel => callback.cancel(),
                }
            }
        }
        Order::Cookies { list } => list.into_iter().for_each(cookie),
        Order::ListCookies => data::count_cookies(),
        Order::ForgetCookies { domains } => data::forget_cookies(domains),
        Order::ForgetStorage { page: id, origins } => {
            if let Some(host) = host(id) {
                data::forget_storage(&host, &origins);
            }
        }
        Order::EmptyCache => data::empty_cache(),
        Order::Rate { rate } => {
            frame_rate(rate);
            let (rate, pages) = with(|state| (state.rate, state.pages.values().filter_map(|page| page.browser.clone()).collect::<Vec<_>>()));
            for host in pages.iter().filter_map(ImplBrowser::host) {
                host.set_windowless_frame_rate(rate as c_int);
            }
        }
        Order::ForgetPermissions { origin } => permits::forget(&origin),
        Order::Freeze { page: id, frozen } => {
            if let Some(host) = host(id) {
                data::freeze(&host, frozen);
            }
        }
        Order::Proxy { server } => data::use_proxy(server.as_deref()),
        Order::Shield { lists, settings, plain } => shield::renew(lists.as_deref(), settings, plain),
        Order::Quit => {
            let hosts = with(|state| {
                state.leaving = true;
                state.pages.values_mut().for_each(|page| page.only_asked = false);
                state.pages.values().filter_map(|page| page.browser.clone()).collect::<Vec<_>>()
            });
            if hosts.is_empty() {
                quit_message_loop();
            }
            for browser in hosts {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
            }
        }
    }
}
