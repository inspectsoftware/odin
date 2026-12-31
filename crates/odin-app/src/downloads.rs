use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Align2, Area, Button, Frame, Id as Mark, Label, LayerId, Layout, Margin, Order as Layer, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use odin_downloads::{
    Action as Deed, Admission, Answer, CANNOT_SAVE, CLEAR, Decision, Downloads, EMPTY, EXTERNAL, Event, ForeignState, Gate, Headers, Id, Only, Order as Turn, PROGRESS, Permission, Place,
    Record, Report, Request, SPEED, State as Stage, Summary, WANTS, contents_of, external_target, open_file, show_in_folder,
};
use odin_lang::{t, tf};
use odin_link::{DownloadOrder, News, Order, PageId, Progress};
use servo::CookieSource;
use url::Url;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::address;
use crate::browser::{Action, Browser, Page};
use crate::chromium::Question;
use crate::draw;
use crate::settings::Settings;
use crate::theme::Look;
use crate::view::{button, field, heading, line, quiet_button, switch};
use crate::web::Web;

const POPUP_LASTS: Duration = Duration::from_secs(5);
const WISH_LASTS: Duration = Duration::from_secs(30);
const FRESH_TAB: Duration = Duration::from_secs(5);
const TOO_FAST: Duration = Duration::from_millis(500);

const FILES: [&str; 57] = [
    "7z", "aab", "apk", "appx", "avi", "bin", "bz2", "cab", "cbr", "cbz", "crx", "csv", "deb", "dmg", "doc", "docx", "epub", "exe", "gz", "img", "iso", "jar",
    "lz", "lzma", "mkv", "mobi", "msi", "msix", "msu", "odp", "ods", "odt", "ova", "pdf", "pkg", "ppt", "pptx", "psd", "rar", "rpm", "rtf", "tar", "tbz2", "tgz",
    "torrent", "txz", "vhdx", "vsix", "whl", "wmv", "xls", "xlsx", "xpi", "xps", "xz", "zip", "zst",
];
const NOT_IN_FRAMES: [&str; 9] = ["csv", "doc", "docx", "pdf", "ppt", "pptx", "rtf", "xls", "xlsx"];
const NEVER_OPENED: [&str; 14] = [
    "chrome-extension", "devtools", "hcp", "mk", "ms-appinstaller", "ms-help", "ms-msdt", "nntp", "odin", "res", "search", "search-ms", "shell", "vnd.ms.radio",
];

pub const HELPER: &str = r"(() => {
  const place = Symbol.for('odin.saves');
  if (window !== top || window[place]) return;
  let last = 0;
  const kept = new Map(), blobs = new Map(), wishes = [];
  const { createObjectURL, revokeObjectURL } = URL;
  Object.assign(URL, {
    createObjectURL(thing) {
      const url = createObjectURL.call(URL, thing);
      if (thing instanceof Blob) blobs.set(url, thing);
      return url;
    },
    revokeObjectURL(url) {
      blobs.delete(`${url}`);
      revokeObjectURL.call(URL, url);
    },
  });
  if (!('download' in HTMLAnchorElement.prototype)) {
    Object.defineProperty(HTMLAnchorElement.prototype, 'download', {
      configurable: true,
      enumerable: true,
      get() { return this.getAttribute('download') ?? ''; },
      set(name) { this.setAttribute('download', name); },
    });
  }
  const say = facts => { wishes.push(facts); location.href = 'odin-save:'; };
  const keep = (url, name, mime, data) => {
    kept.set(++last, data);
    say({ url: url.slice(0, 200), name, mime, key: last });
  };
  const save = async (url, name) => {
    if (/^https?:/i.test(url)) return say({ url, name });
    if (/^data:/i.test(url)) return keep(url, name, /^[^;,]*/.exec(url.slice(5, 200))[0], url);
    const fail = () => say({ url: url.slice(0, 200), name, failed: true });
    if (blobs.get(url) === null) return fail();
    try {
      const blob = blobs.get(url) ?? await (await fetch(url)).blob();
      const reader = new FileReader();
      reader.onload = () => keep(url, name, blob.type, reader.result);
      reader.onerror = fail;
      reader.readAsDataURL(blob);
    } catch {
      fail();
    }
  };
  const take = key => { const text = kept.get(key); kept.delete(key); return text; };
  Object.defineProperty(window, place, { value: { save, take, wishes: () => JSON.stringify(wishes.splice(0)) } });
  const wanted = link => link.hasAttribute('download') && !!link.href && (!/^https?:/i.test(link.href) || link.origin === location.origin);
  const follow = link => save(link.href, link.getAttribute('download'));
  addEventListener('click', event => {
    const link = event.composedPath().find(node => node instanceof HTMLAnchorElement);
    if (link && !event.defaultPrevented && wanted(link)) {
      event.preventDefault();
      follow(link);
    }
  });
  // Gungnir forgets the contents of all blobs when a page is left, and reading one after a step back ends the process of the page.
  addEventListener('pagehide', () => blobs.forEach((_, url) => blobs.set(url, null)));
  const { click } = HTMLElement.prototype, { dispatchEvent } = EventTarget.prototype;
  HTMLAnchorElement.prototype.click = function () {
    if (!this.isConnected && wanted(this)) follow(this);
    else click.call(this);
  };
  HTMLAnchorElement.prototype.dispatchEvent = function (event) {
    if (event.type !== 'click' || this.isConnected || !wanted(this)) return dispatchEvent.call(this, event);
    follow(this);
    return true;
  };
})()";

const KIND: &str = r"(() => {
  const body = document.body;
  const said = body && !document.title && body.children.length === 1 && /^Unknown content type \((.*)\)\.$/.exec(body.textContent.trim());
  return `${location.href} ${performance.timeOrigin} ${said ? 'unknown' : 'known'} ${said ? said[1] : document.contentType}`;
})()";

type Chosen = Box<dyn FnOnce(&mut Browser, Option<PathBuf>)>;

struct Dialog {
    folder: PathBuf,
    name: String,
    chosen: Chosen,
}

enum Source {
    Site(Then),
    Page(u32),
    Chromium { key: u64, page: PageId, question: Question },
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Wish {
    url: String,
    name: String,
    mime: String,
    key: Option<u32>,
    failed: bool,
}

struct Wanted {
    request: Request,
    source: Source,
}

#[derive(Clone, Copy, PartialEq)]
enum Then {
    Load,
    Leave,
    Stay,
}

struct Asked {
    tab: u64,
    url: Url,
    seen: String,
    then: Then,
}

#[derive(Clone, PartialEq)]
enum Matter {
    Several,
    Outside(String),
}

struct Doubt {
    tab: u64,
    page: Option<Url>,
    matter: Matter,
    shown: Option<Instant>,
}

#[derive(Default)]
pub struct State {
    pub list: Option<Downloads>,
    rows: Vec<Record>,
    summary: Summary,
    fresh: bool,
    gate: Gate<Wanted>,
    touches: HashMap<u64, Instant>,
    asked: HashMap<Id, Asked>,
    met: HashMap<u64, String>,
    wishes: HashMap<u64, (bool, Instant)>,
    foreign: HashMap<u64, (PageId, Report)>,
    kept: Vec<Web>,
    dialogs: VecDeque<Dialog>,
    doubts: Vec<Doubt>,
    refused: HashMap<u64, Option<Instant>>,
    popup: Option<(Id, Option<Instant>)>,
    button: Option<Rect>,
    spots: (u64, HashMap<String, [f32; 2]>),
    opened: Vec<String>,
}

pub fn looks_like_file(url: &Url, frame: bool) -> bool {
    let name = url.path().rsplit('/').next().unwrap_or_default();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase()).unwrap_or_default();
    matches!(url.scheme(), "http" | "https") && FILES.contains(&&*ending) && !(frame && NOT_IN_FRAMES.contains(&&*ending))
}

fn size(bytes: u64) -> String {
    let (value, digits, unit) = odin_cleaner::size_parts(bytes);
    format!("{value:.digits$} {}", t(unit))
}

fn status(record: &Record) -> String {
    let received = size(record.received);
    let state = match record.state {
        Stage::Progressing | Stage::Paused => {
            let done = if record.total > 0 { tf(PROGRESS, &[("done", &received), ("total", &size(record.total))]) } else { received };
            match record.state.text() {
                Some(text) => format!("{done}, {}", t(text)),
                None if record.speed > 0 => format!("{done}, {}", tf(SPEED, &[("speed", &size(record.speed))])),
                None => done,
            }
        }
        Stage::Completed | Stage::Unconfirmed => received,
        Stage::Cancelled | Stage::Interrupted => t(record.failure.map(|failure| failure.text()).or(record.state.text()).unwrap_or_default()).to_owned(),
    };
    [Some(state), record.host()].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn icon_of(deed: Deed) -> &'static str {
    match deed {
        Deed::Pause => "pause",
        Deed::Resume => "play",
        Deed::Retry => "rotate-cw",
        Deed::Confirm => "check",
        Deed::Open => "external-link",
        Deed::Show => "folder",
        Deed::Cancel | Deed::Remove => "x",
    }
}

fn windows_downloads() -> PathBuf {
    let mut path = std::ptr::null_mut();
    unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut path) };
    if path.is_null() {
        return PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Downloads");
    }
    let length = (0..).take_while(|place| unsafe { *path.add(*place) } != 0).count();
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(path, length) });
    unsafe { CoTaskMemFree(path.cast()) };
    PathBuf::from(text)
}

fn open_program(url: &str) {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (open, url) = (wide("open"), wide(&url.replace('"', "%22").replace(' ', "%20")));
    unsafe { ShellExecuteW(std::ptr::null_mut(), open.as_ptr(), url.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

fn referer(from: &str, to: &Url) -> Option<(String, String)> {
    let from = Url::parse(from).ok().filter(|from| matches!(from.scheme(), "http" | "https"))?;
    if from.scheme() == "https" && to.scheme() == "http" {
        return None;
    }
    let text = if from.origin() == to.origin() {
        let mut page = address::without_password(from);
        page.set_fragment(None);
        page.into()
    } else {
        format!("{}/", from.origin().ascii_serialization())
    };
    Some(("Referer".into(), text))
}

impl Browser {
    pub fn start_downloads(&mut self) {
        let later = self.later();
        let folder = (!self.private).then(|| self.profile.clone());
        let list = Downloads::open(folder.as_deref(), move |event| later(Box::new(move |browser| browser.download_event(event))));
        self.features.downloads.list = Some(list);
        self.look_at_downloads();
    }

    pub fn tick_downloads(&mut self, now: Instant) {
        let Some((_, Some(until))) = self.features.downloads.popup else {
            return;
        };
        if until <= now {
            let context = self.egui.as_ref().map(|egui| &egui.egui_ctx);
            let over = context.and_then(|context| context.layer_id_at(context.pointer_latest_pos()?));
            if over == Some(LayerId::new(Layer::Foreground, Mark::new("download-popup"))) {
                let until = now + POPUP_LASTS;
                self.features.downloads.popup.as_mut().expect("it is shown").1 = Some(until);
                self.wake_by(until);
                return;
            }
            self.features.downloads.popup = None;
            self.window.request_redraw();
        } else {
            self.wake_by(until);
        }
    }

    pub fn end_downloads(&mut self) {
        let state = &mut self.features.downloads;
        let running: Vec<u64> = state.foreign.drain().map(|(key, _)| key).collect();
        state.dialogs.clear();
        state.gate = Gate::default();
        state.kept.clear();
        if let Some(list) = &state.list {
            list.close();
        }
        for key in running {
            self.turn_foreign(key, DownloadOrder::Cancel);
        }
    }

    fn look_at_downloads(&mut self) {
        let private = self.private;
        let state = &mut self.features.downloads;
        if let Some(list) = &state.list {
            state.rows = list.list(private);
            state.summary = list.summary();
        }
        self.window.request_redraw();
    }

    fn download_event(&mut self, event: Event) {
        self.look_at_downloads();
        match event {
            Event::Changed | Event::Progress => {}
            Event::CannotSave => self.tell_user(t(CANNOT_SAVE).to_owned()),
            Event::Choose { id, folder, name } => {
                if let Some(asked) = self.features.downloads.asked.remove(&id) {
                    self.download_begun(&asked);
                }
                self.pick_file(folder, name, move |browser, path| {
                    if let Some(list) = browser.features.downloads.list.clone() {
                        list.choose(&id, path);
                    }
                });
            }
            Event::Foreign { key, order } => self.turn_foreign(
                key,
                match order {
                    Turn::Pause => DownloadOrder::Pause,
                    Turn::Resume => DownloadOrder::Resume,
                    Turn::Cancel => DownloadOrder::Cancel,
                },
            ),
            Event::Started { id } => {
                self.show_download_popup(id.clone(), Some(POPUP_LASTS));
                if let Some(asked) = self.features.downloads.asked.remove(&id) {
                    self.download_begun(&asked);
                }
            }
            Event::NotFile { id } => {
                if let Some(asked) = self.features.downloads.asked.remove(&id) {
                    self.not_a_file(asked);
                }
            }
            Event::Ended { id, state } => {
                self.features.downloads.asked.remove(&id);
                match state {
                    Stage::Completed => {
                        self.features.downloads.fresh = true;
                        self.sound(odin_sounds::Kind::Download);
                        self.cleaning_downloaded();
                    }
                    Stage::Cancelled => {
                        self.features.downloads.popup.take_if(|(shown, _)| *shown == id);
                        return;
                    }
                    _ => {}
                }
                self.show_download_popup(id, (state != Stage::Unconfirmed).then_some(POPUP_LASTS));
            }
        }
    }

    fn show_download_popup(&mut self, id: Id, lasts: Option<Duration>) {
        let until = lasts.map(|lasts| Instant::now() + lasts);
        if let Some(until) = until {
            self.wake_by(until);
        }
        self.features.downloads.popup = Some((id, until));
        self.window.request_redraw();
    }

    fn turn_foreign(&self, key: u64, order: DownloadOrder) {
        if let Some(link) = self.chromium.as_ref().filter(|link| link.run == key >> 32) {
            link.tell(Order::DownloadTo { download: key as u32, order });
        }
    }

    fn downloads_folder(&self) -> PathBuf {
        match &*self.settings.downloads_folder {
            "" if self.test => self.folder("downloads"),
            "" => windows_downloads(),
            chosen => PathBuf::from(chosen),
        }
    }

    fn download_request(&self, url: Url, name: Option<String>, ask: bool, only: Only) -> Request {
        let folder = self.downloads_folder();
        let place = if ask || self.settings.ask_where_to_save { Place::Ask(folder) } else { Place::Folder(folder) };
        Request { url, headers: Vec::new(), name: name.filter(|name| !name.is_empty()), mime: None, place, private: self.private, only }
    }

    fn pick_file(&mut self, folder: PathBuf, name: String, chosen: impl FnOnce(&mut Browser, Option<PathBuf>) + 'static) {
        if let Some(paths) = self.test_files.take() {
            chosen(self, paths.into_iter().next());
        } else if self.test {
            chosen(self, None);
        } else {
            self.features.downloads.dialogs.push_back(Dialog { folder, name, chosen: Box::new(chosen) });
            if self.features.downloads.dialogs.len() == 1 {
                self.show_file_dialog();
            }
        }
    }

    fn show_file_dialog(&mut self) {
        let Some(first) = self.features.downloads.dialogs.front() else {
            return;
        };
        let dialog = rfd::FileDialog::new().set_parent(&*self.window).set_directory(&first.folder).set_file_name(&first.name);
        let later = self.later();
        std::thread::spawn(move || {
            let path = dialog.save_file();
            later(Box::new(move |browser| {
                if let Some(first) = browser.features.downloads.dialogs.pop_front() {
                    (first.chosen)(browser, path);
                    browser.show_file_dialog();
                }
            }));
        });
    }

    fn admit(&mut self, index: usize, wanted: Wanted) -> bool {
        let tab = &self.tabs[index];
        let (id, touched, page) = (tab.id, tab.touched, Url::parse(&tab.url).ok());
        let private = self.private;
        let decision = page.as_ref().map_or(Decision::Ask, |page| self.permissions().decide(page, &[Permission::Downloads], private));
        let state = &mut self.features.downloads;
        if let Some(at) = touched
            && state.touches.insert(id, at) != Some(at)
        {
            state.gate.touched(id);
        }
        match state.gate.admit(id, false, wanted) {
            Admission::Go(wanted) => {
                self.fetch(id, wanted);
                return true;
            }
            Admission::Ask if decision == Decision::Allow => {
                let waiting = state.gate.answer(id);
                self.fetch_waiting(id, waiting);
                return true;
            }
            Admission::Ask if decision == Decision::Ask => state.doubts.push(Doubt { tab: id, page, matter: Matter::Several, shown: None }),
            Admission::Ask => drop(state.gate.answer(id)),
            Admission::Waiting | Admission::Refused => {}
        }
        self.window.request_redraw();
        false
    }

    fn fetch_waiting(&mut self, tab: u64, waiting: Vec<Wanted>) {
        for mut wanted in waiting {
            if let Place::Ask(folder) = wanted.request.place {
                wanted.request.place = Place::Folder(folder);
            }
            self.fetch(tab, wanted);
        }
    }

    fn fetch(&mut self, tab: u64, wanted: Wanted) {
        let Wanted { request, source } = wanted;
        match source {
            Source::Site(then) => self.with_headers(tab, request, move |browser, tab, request| {
                let (url, only) = (request.url.clone(), request.only);
                let id = browser.features.downloads.list.as_ref().and_then(|list| list.start(request));
                if only != Only::Any
                    && let (Some(id), Some(index)) = (id, browser.place(tab))
                {
                    let seen = browser.tabs[index].url.clone();
                    browser.features.downloads.asked.insert(id, Asked { tab, url, seen, then });
                }
            }),
            Source::Page(key) => {
                let (Some(index), Some(list)) = (self.place(tab), self.features.downloads.list.clone()) else {
                    return;
                };
                self.ask_page(index, &format!("window[Symbol.for('odin.saves')].take({key})"), move |browser, text| {
                    let later = browser.later();
                    std::thread::spawn(move || match text.as_deref().and_then(contents_of) {
                        Some(bytes) => drop(list.save(request, bytes)),
                        None => later(Box::new(|browser| browser.tell_user(t("Failed").to_owned()))),
                    });
                });
            }
            Source::Chromium { key, page, question } => {
                let report = Report { received: 0, total: 0, speed: 0, state: ForeignState::Running };
                self.features.downloads.foreign.insert(key, (page, report));
                match request.place.clone() {
                    Place::Ask(folder) => {
                        let name = odin_downloads::name_for(&request.url, None, request.name.as_deref(), request.mime.as_deref());
                        self.pick_file(folder, name, move |browser, path| {
                            let place = path.map(Place::File);
                            browser.accept_foreign(tab, key, place.map(|place| Request { place, ..request }), question);
                        });
                    }
                    _ => self.accept_foreign(tab, key, Some(request), question),
                }
            }
        }
    }

    fn accept_foreign(&mut self, tab: u64, key: u64, request: Option<Request>, question: Question) {
        let path = request.and_then(|request| self.features.downloads.list.as_ref()?.accept(key, request));
        match path {
            Some(path) => question.save(&path),
            None => {
                drop(question);
                self.foreign_over(key);
            }
        }
        self.leave_if_empty(tab);
    }

    fn with_headers(&mut self, tab: u64, mut request: Request, then: impl FnOnce(&mut Browser, u64, Request) + Send + 'static) {
        let later = self.later();
        if let Some(list) = &self.features.downloads.list {
            list.set_proxy(self.way_out().as_deref());
        }
        self.servo.site_data_manager().cookies_for_url_async(request.url.clone(), CookieSource::HTTP, move |cookies| {
            let cookies: Vec<String> = cookies.iter().map(|cookie| format!("{}={}", cookie.name(), cookie.value())).collect();
            request.headers.push(("User-Agent".into(), servo::prefs::get().user_agent.clone()));
            if !cookies.is_empty() {
                request.headers.push(("Cookie".into(), cookies.join("; ")));
            }
            later(Box::new(move |browser| then(browser, tab, request)));
        });
    }

    pub fn file_met(&mut self, index: usize, url: Url, from: Option<Url>, whole: bool) {
        let mut request = self.download_request(url, None, false, Only::NotPage);
        request.headers.extend(from.and_then(|from| referer(from.as_str(), &request.url)));
        let tab = &mut self.tabs[index];
        let id = tab.id;
        let own = tab.going.as_mut().filter(|_| whole).map(|load| load.begin_by = None).is_some();
        if let Some(view) = tab.view.as_ref().and_then(Web::gungnir).filter(|_| whole) {
            self.delegate.stayed(view.id());
        }
        let wanted = Wanted { request, source: Source::Site(if whole { Then::Load } else { Then::Stay }) };
        if own {
            self.fetch(id, wanted);
        } else if !self.admit(index, wanted) && whole {
            self.settle_tab(id);
        }
    }

    pub fn save_wanted(&mut self, index: usize) {
        let id = self.tabs[index].id;
        self.ask_page(index, "window[Symbol.for('odin.saves')].wishes()", move |browser, wishes| {
            let wishes: Vec<Wish> = wishes.and_then(|wishes| serde_json::from_str(&wishes).ok()).unwrap_or_default();
            for wish in wishes {
                if let Some(index) = browser.place(id) {
                    browser.save_wish(index, wish);
                }
            }
        });
    }

    fn save_wish(&mut self, index: usize, Wish { url, name, mime, key, failed }: Wish) {
        let Ok(url) = Url::parse(&url) else {
            return;
        };
        if failed {
            self.tell_user([&*name, t("Failed")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": "));
            return;
        }
        let tab = &self.tabs[index];
        let (id, from) = (tab.id, tab.url.clone());
        let source = match (url.scheme(), key) {
            ("http" | "https", _) => Source::Site(Then::Stay),
            ("blob" | "data", Some(key)) => Source::Page(key),
            _ => return,
        };
        let wish = self.take_wish(id);
        let mut request = self.download_request(url, Some(name), wish.unwrap_or_default(), Only::Any);
        request.mime = Some(mime).filter(|mime| !mime.is_empty());
        request.headers.extend(referer(&from, &request.url));
        let wanted = Wanted { request, source };
        if wish.is_some() {
            self.fetch(id, wanted);
        } else {
            self.admit(index, wanted);
        }
    }

    fn take_wish(&mut self, tab: u64) -> Option<bool> {
        self.features.downloads.wishes.remove(&tab).filter(|(_, at)| at.elapsed() < WISH_LASTS).map(|(ask, _)| ask)
    }

    pub fn save_from_page(&mut self, url: &str, ask: bool) {
        let index = self.front();
        let tab = &self.tabs[index];
        let (id, from) = (tab.id, tab.url.clone());
        let Ok(target) = Url::parse(url) else {
            return;
        };
        if let Some(page) = tab.view.as_ref().and_then(Web::chromium) {
            page.tell(Order::Download { page: page.id, url: url.to_owned() });
            self.features.downloads.wishes.insert(id, (ask, Instant::now()));
        } else if matches!(target.scheme(), "http" | "https") {
            let mut request = self.download_request(target, None, ask, Only::Any);
            request.headers.extend(referer(&from, &request.url));
            self.fetch(id, Wanted { request, source: Source::Site(Then::Stay) });
        } else if let Some(view) = &tab.view {
            view.run(&format!("{HELPER}; window[Symbol.for('odin.saves')].save({}, '')", serde_json::json!(url)));
            self.features.downloads.wishes.insert(id, (ask, Instant::now()));
        }
    }

    pub fn downloads_loaded(&mut self, index: usize) {
        let tab = &self.tabs[index];
        let (id, address) = (tab.id, tab.url.clone());
        let Some(view) = tab.view.as_ref().and_then(Web::gungnir) else {
            return;
        };
        let Some(url) = Url::parse(&address).ok().filter(|url| matches!(url.scheme(), "http" | "https") && !self.delegate.was_sent(view.id())) else {
            return;
        };
        self.ask_page(index, KIND, move |browser, kind| {
            let Some((_, facts)) = kind.as_deref().and_then(|kind| kind.split_once(' ')).filter(|(seen, _)| Url::parse(seen).is_ok_and(|seen| address::without_password(seen) == url)) else {
                return;
            };
            let Some((born, kind)) = facts.split_once(' ') else {
                return;
            };
            let Some(index) = browser.place(id).filter(|index| browser.tabs[*index].url == address) else {
                return;
            };
            let document = format!("{address} {born}");
            if browser.features.downloads.met.get(&id) == Some(&document) {
                return;
            }
            browser.features.downloads.met.insert(id, document);
            match kind.split_once(' ') {
                Some(("unknown", mime)) => {
                    let mut request = browser.download_request(url, None, false, Only::Any);
                    request.mime = Some(mime.to_owned());
                    browser.admit(index, Wanted { request, source: Source::Site(Then::Stay) });
                    if let Some(index) = browser.place(id) {
                        browser.leave_page(index);
                    }
                }
                None | Some((_, "text/html" | "application/xhtml+xml" | "")) => {}
                Some(_) => {
                    let request = browser.download_request(url, None, false, Only::Attachment);
                    browser.fetch(id, Wanted { request, source: Source::Site(Then::Leave) });
                }
            }
        });
    }

    fn download_begun(&mut self, asked: &Asked) {
        let Some(index) = self.place(asked.tab) else {
            return;
        };
        match asked.then {
            Then::Load => self.settle_tab(asked.tab),
            Then::Leave if self.tabs[index].url == asked.seen => self.leave_page(index),
            _ => {}
        }
    }

    fn not_a_file(&mut self, asked: Asked) {
        let Some(index) = self.place(asked.tab).filter(|index| asked.then == Then::Load && self.tabs[*index].url == asked.seen) else {
            return;
        };
        let by_page = self.tabs[index].going.take().is_none();
        if self.tabs[index].committed {
            self.load_in(index, asked.url.clone());
        } else {
            self.start_over(index, asked.url.clone(), true);
        }
        if let Some(load) = &mut self.tabs[index].going {
            load.by_page = by_page;
        }
        if let Some(view) = self.tabs[index].view.as_ref().and_then(Web::gungnir) {
            self.delegate.is_page(view.id(), &asked.url);
        }
        if index == self.active {
            self.show_address();
        }
    }

    fn settle_tab(&mut self, id: u64) {
        let Some(index) = self.place(id) else {
            return;
        };
        let tab = &mut self.tabs[index];
        tab.going = None;
        tab.loading = false;
        self.leave_if_empty(id);
        self.show_address();
    }

    fn leave_if_empty(&mut self, id: u64) {
        let Some(index) = self.place(id) else {
            return;
        };
        let tab = &self.tabs[index];
        let empty = !tab.committed || tab.title.is_empty() && (tab.url == "about:blank" || odin_link::is_outside(&tab.url));
        if tab.page == Page::Web && tab.view.is_some() && empty {
            self.leave_empty(index);
        }
    }

    fn leave_page(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        let _ = self.store.forget(&tab.url);
        match &tab.view {
            Some(view) if view.can_go_back() => view.go_back(),
            _ => self.leave_empty(index),
        }
    }

    fn leave_empty(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        if let Some(url) = tab.behind.pop().and_then(|url| address::openable(&url)) {
            self.start_over(index, url, false);
            return;
        }
        let (aside, new) = (tab.is_aside(), tab.opened.elapsed() < FRESH_TAB);
        if aside {
            return;
        }
        if new && self.tabs.iter().filter(|tab| !tab.is_aside()).count() > 1 {
            self.close(index);
            self.closed.pop();
            return;
        }
        self.forget_view(index);
        let tab = &mut self.tabs[index];
        tab.page = Page::Start;
        tab.arrived = false;
        tab.url.clear();
        tab.title.clear();
        tab.icon = None;
        if index == self.active {
            self.focus_page(false);
            self.show_address();
        }
        self.save_session();
    }

    pub fn downloads_news(&mut self, index: usize, news: News, question: Option<Question>) {
        let (News::Save { page, download, url, name, mime, .. }, Some(question)) = (news, question) else {
            return;
        };
        let (Ok(url), Some(run)) = (Url::parse(&url), self.chromium.as_ref().map(|link| link.run)) else {
            return;
        };
        let (id, from) = (self.tabs[index].id, self.tabs[index].url.clone());
        let wish = self.take_wish(id);
        let mut request = self.download_request(url, Some(name), wish.unwrap_or_default(), Only::Any);
        request.mime = Some(mime).filter(|mime| !mime.is_empty());
        request.headers.extend(referer(&from, &request.url));
        let wanted = Wanted { request, source: Source::Chromium { key: run << 32 | u64::from(download), page, question } };
        if wish.is_some() {
            self.fetch(id, wanted);
        } else {
            self.admit(index, wanted);
        }
    }

    pub fn foreign_progress(&mut self, run: u64, progress: &Progress) {
        let key = run << 32 | u64::from(progress.download);
        let number = |value: i64| value.max(0) as u64;
        let state = match progress {
            Progress { done: true, .. } => ForeignState::Completed,
            Progress { cancelled: true, .. } => ForeignState::Cancelled,
            Progress { failed: true, .. } => ForeignState::Interrupted,
            Progress { paused: true, .. } => ForeignState::Paused,
            _ => ForeignState::Running,
        };
        let report = Report { received: number(progress.received), total: number(progress.total), speed: number(progress.speed), state };
        if let Some(known) = self.features.downloads.foreign.get_mut(&key) {
            known.1 = report;
        }
        if let Some(list) = &self.features.downloads.list {
            list.report(key, report);
        }
        if !matches!(state, ForeignState::Running | ForeignState::Paused) {
            self.foreign_over(key);
        }
    }

    fn foreign_over(&mut self, key: u64) {
        let state = &mut self.features.downloads;
        state.foreign.remove(&key);
        if state.kept.is_empty() {
            return;
        }
        let busy: Vec<PageId> = state.foreign.values().map(|(page, _)| *page).collect();
        state.kept.retain(|view| view.chromium().is_some_and(|page| busy.contains(&page.id)));
        self.rest_chromium();
    }

    pub fn foreign_gone(&mut self) {
        let state = &mut self.features.downloads;
        state.kept.clear();
        let running: Vec<_> = state.foreign.drain().collect();
        if let Some(list) = &state.list {
            for (key, (_, report)) in running {
                list.report(key, Report { speed: 0, state: ForeignState::Interrupted, ..report });
            }
        }
    }

    pub fn downloads_at_stake(&self) -> usize {
        self.features.downloads.foreign.len()
    }

    pub fn downloads_hold_chromium(&self) -> bool {
        !self.features.downloads.kept.is_empty()
    }

    pub fn downloads_arrived(&mut self, index: usize) {
        let (id, site) = (self.tabs[index].id, address::site(&self.tabs[index].url));
        let state = &mut self.features.downloads;
        let left = |doubt: &Doubt| doubt.tab == id && doubt.page.as_ref().and_then(|page| address::site(page.as_str())) != site;
        if state.doubts.iter().any(|doubt| left(doubt) && matches!(doubt.matter, Matter::Several)) {
            drop(state.gate.answer(id));
        }
        state.doubts.retain(|doubt| !left(doubt));
    }

    pub fn let_view_go(&mut self, index: usize, view: Web) {
        let id = self.tabs[index].id;
        let state = &mut self.features.downloads;
        state.doubts.retain(|doubt| doubt.tab != id);
        state.refused.remove(&id);
        state.met.remove(&id);
        drop(state.gate.closed(id));
        if let Some(page) = view.chromium().filter(|page| state.foreign.values().any(|(busy, _)| *busy == page.id)) {
            page.show(false);
            page.tell(Order::Mute { page: page.id, muted: true });
            page.tell(Order::Load { page: page.id, url: "about:blank".into() });
            state.kept.push(view);
        }
    }

    pub fn open_outside(&mut self, url: impl Into<String>) {
        let id = self.tabs[self.front()].id;
        self.doubt_outside(id, url.into());
    }

    pub fn page_opens_outside(&mut self, index: usize, url: String) {
        let id = self.tabs[index].id;
        self.leave_if_empty(id);
        match self.place(id) {
            Some(_) => self.doubt_outside(id, url),
            None => self.open_outside(url),
        }
    }

    fn doubt_outside(&mut self, tab: u64, url: String) {
        let scheme = url.split(':').next().unwrap_or_default().to_ascii_lowercase();
        if !odin_link::is_outside(&url) || NEVER_OPENED.contains(&&*scheme) {
            return;
        }
        let from = self.place(tab).map(|index| &self.tabs[index]);
        let touched = from.and_then(|tab| tab.touched);
        let page = from.and_then(|tab| Url::parse(&tab.url).ok());
        let state = &mut self.features.downloads;
        let asking = state.doubts.iter().any(|doubt| doubt.tab == tab && matches!(doubt.matter, Matter::Outside(_)));
        if !asking && state.refused.get(&tab) != Some(&touched) {
            state.doubts.push(Doubt { tab, page, matter: Matter::Outside(url), shown: None });
            self.window.request_redraw();
        }
    }

    fn open_now(&mut self, url: String) {
        self.features.downloads.opened.push(url.clone());
        if !self.test {
            std::thread::spawn(move || open_program(&url));
        }
    }

    fn answer_doubt(&mut self, place: usize, answer: Answer) {
        if place >= self.features.downloads.doubts.len() {
            return;
        }
        let yes = answer.is_yes();
        let Doubt { tab, page, matter, .. } = self.features.downloads.doubts.remove(place);
        self.return_to_page();
        match matter {
            Matter::Outside(url) if yes => self.open_now(url),
            Matter::Outside(_) => {
                let touched = self.place(tab).and_then(|index| self.tabs[index].touched);
                self.features.downloads.refused.insert(tab, touched);
            }
            Matter::Several => {
                let private = self.private;
                let kept = page.map(|page| self.permissions().answer(&page, &[Permission::Downloads], answer, private));
                if matches!(kept, Some(Err(_))) {
                    self.tell_user(t(CANNOT_SAVE).to_owned());
                }
                let waiting = self.features.downloads.gate.answer(tab);
                if yes {
                    self.fetch_waiting(tab, waiting);
                }
            }
        }
    }

    fn do_with_download(&mut self, id: Id, deed: Deed) {
        let Some(list) = self.features.downloads.list.clone() else {
            return;
        };
        list.set_proxy(self.way_out().as_deref());
        let Some(record) = list.get(&id) else {
            return;
        };
        match deed {
            Deed::Open | Deed::Show => {
                self.open_path(record.file, if deed == Deed::Open { open_file } else { show_in_folder });
                return;
            }
            Deed::Retry => {
                let Ok(url) = Url::parse(&record.url) else {
                    return;
                };
                let request = self.download_request(url, None, false, Only::Any);
                self.with_headers(0, request, move |browser, _, request| {
                    let headers: Headers = request.headers;
                    if let Some(list) = &browser.features.downloads.list {
                        list.retry(&id, Some(headers));
                    }
                });
                return;
            }
            _ => {}
        }
        std::thread::spawn(move || match deed {
            Deed::Pause => list.pause(&id),
            Deed::Resume => list.resume(&id),
            Deed::Cancel => list.cancel(&id),
            Deed::Confirm => list.confirm(&id),
            _ => list.forget(&[id]),
        });
    }

    fn open_path(&mut self, path: PathBuf, open: fn(&Path) -> Result<(), odin_downloads::Trouble>) {
        self.features.downloads.opened.push(path.to_string_lossy().into_owned());
        if self.test {
            return;
        }
        let later = self.later();
        std::thread::spawn(move || {
            if let Err(trouble) = open(&path) {
                later(Box::new(move |browser| browser.tell_user(t(trouble.text()).to_owned())));
            }
        });
    }

    pub fn spot(&mut self, name: String, at: Pos2) {
        let (drawn, spots) = &mut self.features.downloads.spots;
        if *drawn != self.frames {
            *drawn = self.frames;
            spots.clear();
        }
        spots.insert(name, [at.x, at.y]);
    }

    pub fn draw_downloads(&mut self, ui: &mut Ui, narrow: bool) {
        self.features.downloads.fresh = false;
        if !narrow {
            self.column(ui, |this, ui| this.draw_download_list(ui, false));
            return;
        }
        let area = ui.max_rect().shrink2(vec2(10.0, 6.0));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.draw_download_list(ui, true));
        });
    }

    fn draw_download_list(&mut self, ui: &mut Ui, narrow: bool) {
        let look = self.look;
        let rows = std::mem::take(&mut self.features.downloads.rows);
        let clearable = rows.iter().any(|record| !record.state.is_live());
        ui.spacing_mut().button_padding.x = 12.0;
        ui.horizontal(|ui| {
            if !narrow {
                heading(ui, t("Downloads"));
            } else if !clearable {
                ui.set_height(0.0);
            }
            if clearable {
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    let clear = ui.add(Button::new(t(CLEAR)).min_size(vec2(0.0, 30.0)));
                    self.spot("Clear".into(), clear.rect.center());
                    if clear.clicked()
                        && let Some(list) = self.features.downloads.list.clone()
                    {
                        std::thread::spawn(move || list.clear());
                    }
                });
            }
        });
        if rows.is_empty() {
            ui.add_space(if narrow { 4.0 } else { 12.0 });
            ui.add(Label::new(RichText::new(t(EMPTY)).color(look.quiet)).wrap());
        }
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        for record in &rows {
            self.draw_download(ui, record, true);
        }
        self.features.downloads.rows = rows;
    }

    fn draw_download(&mut self, ui: &mut Ui, record: &Record, listed: bool) {
        let look = self.look;
        let (live, doubtful) = (record.state.is_live(), record.state == Stage::Unconfirmed);
        let width = ui.available_width();
        let warning = t("Files like this can harm your computer. Save it only if you trust the site.");
        let warning = doubtful.then(|| ui.painter().layout(warning.to_owned(), egui::FontId::proportional(12.5), look.quiet, width - 54.0));
        let deeds: &[Deed] = if doubtful { &[] } else { record.actions() };
        let room = width - 52.0 - 30.0 * deeds.len() as f32;
        let text = match record.state {
            Stage::Interrupted => ui.painter().layout(status(record), egui::FontId::proportional(12.5), look.quiet, room),
            _ => line(ui, &status(record), 12.5, look.quiet, room),
        };
        let further = text.rows.len().saturating_sub(1) as f32 * text.size().y / text.rows.len().max(1) as f32;
        let more = warning.as_ref().map_or(further, |text| text.size().y + 46.0);
        let (row, response) = ui.allocate_exact_size(vec2(width, if live { 62.0 } else { 54.0 } + more), Sense::click());
        if !ui.is_rect_visible(row) {
            return;
        }
        self.fonts.for_text(ui.ctx(), &record.name);
        if listed && response.contains_pointer() {
            ui.painter().rect_filled(row, look.small_corners(), look.surface);
        }
        let (sign, color) = if doubtful { ("triangle-alert", look.danger) } else { ("file", look.quiet) };
        draw::icon(ui.painter(), sign, pos2(row.min.x + 21.0, row.min.y + 26.0), 18.0, color);
        let left = row.min.x + 42.0;
        let right = left + room;
        let name = line(ui, &record.name, 13.5, look.ink, right - left);
        ui.painter().galley(pos2(left, row.min.y + 9.0), name, look.ink);
        let mut under = row.min.y + 29.0;
        if live {
            let bar = Rect::from_min_size(pos2(left, under + 3.0), vec2(right - left, 3.0));
            ui.painter().rect_filled(bar, 1.5, look.line);
            if let Some(done) = record.progress() {
                let color = if record.state == Stage::Paused { look.quiet } else { look.accent };
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * done, 3.0)), 1.5, color);
            }
            under += 10.0;
        }
        ui.painter().galley(pos2(left, under), text, look.quiet);
        let mut wanted = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(row).id_salt((&record.id, listed)));
        for (place, deed) in deeds.iter().enumerate() {
            let at = Rect::from_center_size(pos2(right + 17.0 + 30.0 * place as f32, row.min.y + 26.0), vec2(28.0, 28.0));
            self.spot(format!("{deed:?} {}", record.name), at.center());
            if button(&mut child, &look, at, icon_of(*deed), true, t(deed.text())).clicked() {
                wanted = Some(*deed);
            }
        }
        if let Some(warning) = warning {
            let height = warning.size().y;
            ui.painter().galley(pos2(left, row.min.y + 50.0), warning, look.quiet);
            let place = Rect::from_min_size(pos2(left, row.min.y + 58.0 + height), vec2(right - left, 30.0));
            child.scope_builder(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(egui::Align::Center)), |ui| {
                ui.spacing_mut().button_padding.x = 12.0;
                for deed in record.actions() {
                    let answer = ui.add(Button::new(t(deed.text())).min_size(vec2(64.0, 28.0)));
                    self.spot(format!("{deed:?} {}", record.name), answer.rect.center());
                    if answer.clicked() {
                        wanted = Some(*deed);
                    }
                }
            });
        }
        if wanted.is_none() && record.state == Stage::Completed && response.double_clicked() {
            wanted = Some(Deed::Open);
        }
        if let Some(deed) = wanted {
            let id = record.id.clone();
            self.actions.push(Action::Do(Box::new(move |browser| browser.do_with_download(id, deed))));
        }
    }

    pub fn draw_download_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        switch(ui, &mut settings.ask_where_to_save, t("Ask where to save each download"));
        ui.add_space(8.0);
        ui.label(t("Folder"));
        let folder = self.downloads_folder().to_string_lossy().into_owned();
        self.fonts.for_text(ui.ctx(), &folder);
        field(&look).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(&folder).color(look.ink)).truncate());
        });
        ui.horizontal_wrapped(|ui| {
            if quiet_button(ui, t("Choose")) {
                self.actions.push(Action::Do(Box::new(Browser::choose_downloads_folder)));
            }
            if quiet_button(ui, t("Open the folder")) {
                let folder = PathBuf::from(folder);
                self.actions.push(Action::Do(Box::new(move |browser| browser.open_path(folder, open_file))));
            }
            if !settings.downloads_folder.is_empty() && quiet_button(ui, t("Reset")) {
                settings.downloads_folder.clear();
            }
        });
    }

    fn choose_downloads_folder(&mut self) {
        let keep = |browser: &mut Browser, folder: PathBuf| {
            let settings = Settings { downloads_folder: folder.to_string_lossy().into_owned(), ..browser.settings.clone() };
            browser.act(Action::Change(settings));
        };
        if let Some(folder) = self.test_files.take().and_then(|paths| paths.into_iter().next()) {
            keep(self, folder);
            return;
        }
        if self.test {
            return;
        }
        let dialog = rfd::FileDialog::new().set_parent(&*self.window).set_directory(self.downloads_folder());
        let later = self.later();
        std::thread::spawn(move || {
            if let Some(folder) = dialog.pick_folder() {
                later(Box::new(move |browser| keep(browser, folder)));
            }
        });
    }

    pub fn draw_download_popup(&mut self, ui: &mut Ui) {
        let Some((id, _)) = self.features.downloads.popup.clone() else {
            return;
        };
        let seen = self.tab().page == Page::Downloads || self.aside == Some(crate::panels::Aside::Own(Page::Downloads));
        let record = self.features.downloads.rows.iter().find(|record| record.id == id).cloned();
        let Some(record) = record.filter(|_| !seen) else {
            self.features.downloads.popup = None;
            return;
        };
        let whole = ui.max_rect();
        let width = 330.0;
        let corner = match self.features.downloads.button {
            Some(place) if place.center().y > whole.center().y => (Align2::RIGHT_BOTTOM, pos2(place.max.x.max(whole.min.x + width), place.min.y - 6.0)),
            Some(place) => (Align2::RIGHT_TOP, pos2(place.max.x.max(whole.min.x + width), (place.max.y + 6.0).max(self.page_area.min.y))),
            None => (Align2::RIGHT_TOP, self.page_area.right_top() + vec2(-12.0, 12.0)),
        };
        Area::new(Mark::new("download-popup")).order(Layer::Foreground).pivot(corner.0).fixed_pos(corner.1).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::same(4)).show(ui, |ui| {
                ui.set_width(width - 10.0);
                self.draw_download(ui, &record, false);
            });
        });
    }

    pub fn draw_doubt(&mut self, ui: &mut Ui, row: Rect) -> bool {
        let shown: Vec<u64> = [Some(self.active), self.aside_tab()].into_iter().flatten().map(|index| self.tabs[index].id).collect();
        let Some((place, doubt)) = self.features.downloads.doubts.iter_mut().enumerate().find(|(_, doubt)| shown.contains(&doubt.tab)) else {
            return false;
        };
        let ready = doubt.shown.get_or_insert_with(Instant::now).elapsed() >= TOO_FAST;
        let site = doubt.page.as_ref().and_then(|page| address::site(page.as_str())).unwrap_or_default();
        let (icon, text, answers): (_, _, &[Answer]) = match &doubt.matter {
            Matter::Several => ("download", tf(WANTS, &[("what", t("download several files"))]), &Answer::ALL),
            Matter::Outside(url) => ("external-link", tf(EXTERNAL, &[("target", &external_target(url))]), &[Answer::Block, Answer::Once]),
        };
        let name = |answer: Answer| match (icon, answer) {
            ("external-link", Answer::Block) => "Cancel",
            ("external-link", _) => "Open",
            _ => answer.text(),
        };
        let choices: Vec<_> = answers.iter().enumerate().map(|(number, answer)| (name(*answer), number + 1 == answers.len())).collect();
        self.fonts.for_text(ui.ctx(), &text);
        let before = self.features.asks.places.len();
        let chosen = self.draw_bar(ui, row, icon, &site, &text, &choices);
        for (name, place) in self.features.asks.places.split_off(before) {
            self.spot(name, place.center());
        }
        if let Some(chosen) = chosen.filter(|_| ready) {
            let answer = answers[chosen];
            self.actions.push(Action::Do(Box::new(move |browser| browser.answer_doubt(place, answer))));
        }
        true
    }

    pub fn draw_downloads_button(&mut self, ui: &mut Ui, place: Rect) {
        let look = self.look;
        self.features.downloads.button = Some(place);
        self.spot("Button".into(), place.center());
        if button(ui, &look, place, "download", true, t("Downloads")).clicked() {
            self.toggle_own(Page::Downloads);
        }
        let Summary { active, progress } = self.features.downloads.summary;
        if active > 0 {
            draw_ring(ui, &look, place.center(), progress);
        } else if self.features.downloads.fresh {
            ui.painter().circle_filled(place.center() + vec2(9.0, -9.0), 3.0, look.accent);
        }
    }

    pub fn downloads_facts(&self) -> serde_json::Value {
        let state = &self.features.downloads;
        let rows: Vec<_> = state
            .rows
            .iter()
            .map(|record| {
                serde_json::json!({
                    "name": record.name, "state": record.state, "received": record.received, "total": record.total, "url": record.url,
                    "file": record.file.to_string_lossy(), "dangerous": record.dangerous, "failure": record.failure,
                })
            })
            .collect();
        let doubts: Vec<_> = state
            .doubts
            .iter()
            .map(|doubt| match &doubt.matter {
                Matter::Several => "several",
                Matter::Outside(url) => url,
            })
            .collect();
        serde_json::json!({
            "list": rows, "active": state.summary.active, "progress": state.summary.progress, "fresh": state.fresh, "popup": state.popup.is_some(), "asks": doubts,
            "spots": state.spots.1, "opened": state.opened, "folder": self.downloads_folder().to_string_lossy(), "kept": state.kept.len(), "foreign": state.foreign.len(),
        })
    }
}

fn draw_ring(ui: &Ui, look: &Look, center: Pos2, progress: f32) {
    let radius = 13.0;
    ui.painter().circle_stroke(center, radius, Stroke::new(2.0_f32, look.line));
    let part = if progress > 0.0 { progress.min(1.0) } else { 0.08 };
    let points = (0..=48)
        .map(|step| {
            let angle = std::f32::consts::TAU * (part * step as f32 / 48.0 - 0.25);
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    ui.painter().line(points, Stroke::new(2.0_f32, look.accent));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn files_are_known_by_their_address() {
        assert!(FILES.is_sorted() && NOT_IN_FRAMES.iter().all(|ending| FILES.contains(ending)));
        for file in ["https://a.example/setup.EXE", "http://a.example/x/a.tar.gz?key=1#top", "https://a.example/paper.pdf"] {
            assert!(looks_like_file(&url(file), false), "{file}");
        }
        for page in ["https://a.example/", "https://a.example/zip", "https://zip.zip/", "https://a.example/a.html?file=a.zip", "file:///C:/a.zip"] {
            assert!(!looks_like_file(&url(page), false), "{page}");
        }
        assert!(looks_like_file(&url("https://a.example/a.zip"), true) && !looks_like_file(&url("https://a.example/a.pdf"), true));
    }

    #[test]
    fn a_site_learns_only_what_it_may() {
        let sent = |from: &str, to: &str| referer(from, &url(to)).map(|(_, value)| value);
        assert_eq!(sent("https://u:p@a.example/x?y#z", "https://a.example/f.zip").unwrap(), "https://a.example/x?y");
        assert_eq!(sent("https://a.example/x?y", "https://b.example/f.zip").unwrap(), "https://a.example/");
        assert_eq!(sent("https://a.example/x", "http://a.example/f.zip"), None);
        assert_eq!(sent("file:///C:/a.html", "https://a.example/f.zip"), None);
    }
}
