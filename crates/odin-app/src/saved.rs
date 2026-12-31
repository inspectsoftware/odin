use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Area, Button, ColorImage, ComboBox, FontId, Frame, Id, Image, Key, Label, Layout, Margin, Modal, Order, Rect, Response, RichText, Sense,
    TextEdit, TextureFilter, TextureHandle, TextureOptions, Ui, UiBuilder, pos2, vec2,
};
use odin_cleaner::{Folder, Folders, Kind, Scope as Sites, Watch};
use odin_keep::{
    About, Ending, Gone, Incident, Journal, Kept, KeptTab, KeptWindow, Reason, Report, Scope, Search, TabSet, TabsAfter, Trouble, Words,
};
use odin_lang::{n, t, tf};
use odin_profile::{Databases, Entry, Store};
use serde::Serialize;
use servo::StorageType;
use url::Url;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::address;
use crate::browser::{Action, Browser, Page, Tab};
use crate::draw;
use crate::fallback::Broken;
use crate::fonts;
use crate::settings::{SavedTab, Session, Settings};
use crate::system;
use crate::theme::Look;
use crate::view::{field, heading, line, ring, section, switch};

const ROW: f32 = 40.0;
const ICON: usize = 32;
const HISTORY_GONE: &str = "history gone";
const UNWRITTEN: &str = "Odin cannot save your changes. Another program may be holding its files, or the disk may be full.";
const SHOWN_SITES: usize = 5;
const SURE_FOR: Duration = Duration::from_secs(4);
const NOTICE: Duration = Duration::from_secs(30);
const CHOICES: [u32; 5] = [0, 5, 10, 20, 50];

const CACHES: [&str; 12] = [
    "chromium/ShaderCache",
    "chromium/GPUPersistentCache",
    "chromium/component_crx_cache",
    "chromium/extensions_crx_cache",
    "chromium/Default/Cache",
    "chromium/Default/Code Cache",
    "chromium/Default/GPUCache",
    "chromium/Default/DawnGraphiteCache",
    "chromium/Default/DawnWebGPUCache",
    "chromium/Default/Service Worker/ScriptCache",
    "chromium/Default/Service Worker/CacheStorage",
    "chromium/Default/Shared Dictionary/cache",
];

const SITE_DATA: [&str; 21] = [
    "gungnir/cookie_jar.json",
    "gungnir/auth_cache.json",
    "gungnir/localstorage.json",
    "gungnir/webstorage",
    "gungnir/clientstorage",
    "chromium/Default/Network/Cookies",
    "chromium/Default/Network/Cookies-journal",
    "chromium/Default/Network/Trust Tokens",
    "chromium/Default/Network/Trust Tokens-journal",
    "chromium/Default/Network/Device Bound Sessions",
    "chromium/Default/Network/Device Bound Sessions-journal",
    "chromium/Default/Network/Reporting and NEL",
    "chromium/Default/Network/Reporting and NEL-journal",
    "chromium/Default/Local Storage",
    "chromium/Default/Session Storage",
    "chromium/Default/IndexedDB",
    "chromium/Default/Service Worker",
    "chromium/Default/WebStorage",
    "chromium/Default/File System",
    "chromium/Default/blob_storage",
    "chromium/Default/Shared Dictionary",
];

const DATABASES: &str = "gungnir/clientstorage/default_v1";

const PASSING_DATA: [&str; 2] = ["chromium/Default/Session Storage", "chromium/Default/blob_storage"];

const TRACES: [&str; 7] = [
    "chromium/Default/History",
    "chromium/Default/History-journal",
    "chromium/Default/Favicons",
    "chromium/Default/Favicons-journal",
    "chromium/Default/Top Sites",
    "chromium/Default/Top Sites-journal",
    "chromium/Default/Visited Links",
];

type Said = Result<Option<String>, Trouble>;
type Work = Box<dyn FnOnce(&mut Kept) -> Said + Send>;
type Places = BTreeMap<String, [f32; 2]>;

#[derive(Default)]
pub struct State {
    pub previous: Session,
    worker: Option<(Sender<Work>, JoinHandle<()>)>,
    saved: Vec<TabSet>,
    pub earlier: Vec<TabSet>,
    most: usize,
    name: String,
    fresh: bool,
    search: String,
    open: Option<u64>,
    renaming: Option<Rename>,
    sure: Option<(String, Instant)>,
    asking: bool,
    journal: Option<Arc<Journal>>,
    reports: Option<Vec<(Report, String)>>,
    reading: bool,
    outdated: bool,
    icons: HashMap<String, Option<TextureHandle>>,
    pub settings_unwritten: bool,
    unwritten: bool,
    report: Option<String>,
    copied: Option<(String, Instant)>,
    notice: Option<Notice>,
    history_gone: bool,
    bookmark: Option<BookmarkEditor>,
    places: Places,
}

struct Rename {
    id: u64,
    name: String,
    fresh: bool,
}

struct Notice {
    until: Instant,
    text: &'static str,
    report: Option<String>,
}

struct BookmarkEditor {
    old: String,
    url: String,
    title: String,
    name: String,
    fresh: bool,
}

struct Past {
    id: u64,
    tab: SavedTab,
}

impl odin_keep::Tab for Past {
    fn id(&self) -> u64 {
        self.id
    }

    fn workspace(&self) -> u32 {
        self.tab.workspace
    }

    fn pinned(&self) -> bool {
        self.tab.pinned
    }

    fn address(&self) -> &str {
        &self.tab.url
    }

    fn title(&self) -> &str {
        &self.tab.title
    }

    fn set_workspace(&mut self, workspace: u32) {
        self.tab.workspace = workspace;
    }

    fn set_pinned(&mut self, pinned: bool) {
        self.tab.pinned = pinned;
    }
}

pub struct Sweep {
    profile: PathBuf,
    history: bool,
    cookies: bool,
    cache: bool,
    kept: Vec<String>,
    databases: Vec<Sites>,
}

pub fn first_sweep(profile: &Path, settings: &Settings, store: &Store) {
    let gone = store.setting(HISTORY_GONE).ok().flatten().is_some_and(|gone| gone == "yes");
    Sweep::of(profile, settings, gone).carry_out();
    if gone {
        let _ = store.set_setting(HISTORY_GONE, "no");
    }
}

fn empty(profile: &Path, paths: impl IntoIterator<Item = PathBuf>) {
    let parts = paths.into_iter().map(|path| Folder { kind: Kind::Cache, path, only: None }).collect();
    if let Ok(folders) = Folders::new(profile, parts) {
        folders.carry_out(&odin_cleaner::Order::EmptyCache, &Watch::default());
    }
}

fn remove(profile: &Path, folders: Vec<PathBuf>) -> bool {
    empty(profile, folders.clone());
    folders.iter().map(|folder| profile.join(folder)).fold(true, |gone, folder| {
        let _ = std::fs::remove_dir(&folder);
        gone && !folder.exists()
    })
}

fn databases_in(profile: &Path) -> Option<Databases> {
    Databases::open(&profile.join(DATABASES).join("reg.sqlite")).ok()
}

pub fn has_databases(profile: &Path, sites: &Sites) -> bool {
    let origins = databases_in(profile).and_then(|databases| databases.origins().ok());
    match origins {
        Some(origins) => origins.iter().any(|origin| sites.takes(origin)),
        None => profile.join(DATABASES).exists(),
    }
}

fn forget_databases(profile: &Path, sites: &Sites) {
    if *sites == Sites::All {
        empty(profile, ["gungnir/clientstorage".into()]);
        return;
    }
    let Some(databases) = databases_in(profile) else {
        return;
    };
    let mut origins = databases.origins().unwrap_or_default();
    origins.retain(|origin| {
        let folders = databases.folders(origin).ok().filter(|_| sites.takes(origin));
        folders.is_some_and(|folders| remove(profile, folders.iter().map(|folder| Path::new(DATABASES).join(folder)).collect()))
    });
    if !origins.is_empty() {
        let _ = databases.forget(&origins);
    }
}

fn host_of_database(name: &str) -> Option<&str> {
    let (_, rest) = name.split_once(".indexeddb.").map(|(origin, _)| origin)?.split_once('_')?;
    rest.rsplit_once('_').map(|(host, _)| host)
}

fn forget_logins(file: &Path, sites: &Sites) {
    let Some(mut cache) = std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok()) else {
        return;
    };
    if let Some(entries) = cache.get_mut("entries").and_then(|entries| entries.as_object_mut()) {
        let before = entries.len();
        entries.retain(|address, _| Url::parse(address).ok().and_then(|url| url.host_str().map(|host| !sites.takes(host))).unwrap_or(false));
        if entries.len() < before {
            let _ = std::fs::write(file, cache.to_string());
        }
    }
}

impl Sweep {
    pub fn of(profile: &Path, settings: &Settings, history_gone: bool) -> Self {
        let clear = &settings.clear_on_exit;
        Self {
            profile: profile.to_owned(),
            history: clear.history || !settings.remember_history || history_gone,
            cookies: clear.cookies,
            cache: clear.cache,
            kept: settings.keep_cookies.clone(),
            databases: Vec::new(),
        }
    }

    pub fn carry_out(&self) {
        let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
        if self.history {
            empty(&self.profile, paths(&TRACES));
        }
        for sites in &self.databases {
            forget_databases(&self.profile, sites);
        }
        if self.cache {
            empty(&self.profile, paths(&CACHES));
        }
        if self.cookies {
            match Sites::new(None, &self.kept, []) {
                Sites::All => empty(&self.profile, paths(&SITE_DATA)),
                sites => self.forget_some(&sites),
            }
        }
    }

    fn forget_some(&self, sites: &Sites) {
        empty(&self.profile, PASSING_DATA.map(PathBuf::from));
        forget_databases(&self.profile, sites);
        forget_logins(&self.profile.join("gungnir/auth_cache.json"), sites);
        let chromium = Path::new("chromium/Default");
        let _ = odin_profile::forget_chromium_cookies(&self.profile.join(chromium).join("Network/Cookies"), |host| sites.takes(host));
        let databases = chromium.join("IndexedDB");
        let goes = |name: &String| host_of_database(name).is_some_and(|host| sites.takes(host));
        let names = std::fs::read_dir(self.profile.join(&databases)).into_iter().flatten().flatten();
        let list: Vec<PathBuf> = names.filter_map(|entry| entry.file_name().into_string().ok()).filter(goes).map(|name| databases.join(name)).collect();
        remove(&self.profile, list);
    }
}

unsafe extern "system" fn watch_for_shutdown(window: HWND, message: u32, w: WPARAM, l: LPARAM, _id: usize, journal: usize) -> LRESULT {
    if message == WM_ENDSESSION && w != 0 {
        unsafe { &*(journal as *const Journal) }.end();
    }
    unsafe { DefSubclassProc(window, message, w, l) }
}

fn reason_of(text: &str) -> Reason {
    let text = text.to_lowercase();
    if ["memory", "oom"].iter().any(|word| text.contains(word)) {
        Reason::OutOfMemory
    } else if text.contains("kill") {
        Reason::Killed
    } else {
        Reason::Crashed
    }
}

fn web_address(text: &str) -> Option<String> {
    let text = text.trim();
    address::openable(text).or_else(|| address::openable(&format!("https://{text}"))).filter(|url| url.has_host() || url.scheme() == "file").map(String::from)
}

fn put(places: &mut Places, name: &str, place: Rect) {
    places.insert(name.to_owned(), [place.center().x, place.center().y]);
}

fn press(ui: &mut Ui, places: &mut Places, name: &str, text: &str) -> bool {
    let response = ui.add(Button::new(text).min_size(vec2(0.0, 30.0)));
    put(places, name, response.rect);
    response.clicked()
}

fn quiet(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(Label::new(RichText::new(text).color(look.quiet)).wrap());
}

enum Lead {
    Open(bool),
    Site(Option<TextureHandle>),
}

pub fn draw_site(ui: &Ui, look: &Look, icon: Option<&TextureHandle>, place: egui::Pos2) {
    match icon {
        Some(icon) => {
            let area = Rect::from_center_size(place, vec2(16.0, 16.0));
            Image::from_texture((icon.id(), area.size())).paint_at(ui, area);
        }
        None => draw::icon(ui.painter(), "globe", place, 14.0, look.quiet),
    }
}

fn row(ui: &mut Ui, look: &Look, lead: Lead, title: &str, facts: &str, add: impl FnOnce(&mut Ui)) -> Response {
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    if response.hovered() || response.contains_pointer() || matches!(lead, Lead::Open(true)) {
        ui.painter().rect_filled(area, look.small_corners(), look.surface);
    }
    let inside = area.shrink2(vec2(6.0, 5.0));
    let mut buttons = ui.new_child(UiBuilder::new().max_rect(inside).layout(Layout::right_to_left(Align::Center)));
    add(&mut buttons);
    let end = buttons.min_rect().min.x.min(inside.max.x) - 12.0;
    let mut x = area.min.x + 12.0;
    let place = pos2(x + 7.0, area.center().y);
    match lead {
        Lead::Open(open) => draw::icon(ui.painter(), if open { "chevron-up" } else { "chevron-down" }, place, 14.0, look.quiet),
        Lead::Site(icon) => draw_site(ui, look, icon.as_ref(), place),
    }
    x += 26.0;
    let title_text = line(ui, title, 14.0, look.ink, (end - x) * if facts.is_empty() { 1.0 } else { 0.6 });
    let after = x + title_text.size().x + 12.0;
    ui.painter().galley(pos2(x, area.center().y - title_text.size().y / 2.0), title_text, look.ink);
    let facts = line(ui, facts, 12.5, look.quiet, end - after);
    ui.painter().galley(pos2(after, area.center().y - facts.size().y / 2.0), facts, look.quiet);
    ring(ui, look, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    response
}

fn host_of(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

fn small([width, height]: [usize; 2], pixels: Vec<u8>) -> Option<([usize; 2], Vec<u8>)> {
    if width.max(height) <= ICON {
        return Some(([width, height], pixels));
    }
    let picture = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
    let by = ICON as f32 / width.max(height) as f32;
    let size = [width, height].map(|side| (side as f32 * by).round().max(1.0) as u32);
    let picture = image::imageops::resize(&picture, size[0], size[1], image::imageops::FilterType::Triangle);
    Some((size.map(|side| side as usize), picture.into_raw()))
}

impl Browser {
    pub fn write(&mut self, key: &str, value: &impl Serialize) -> bool {
        let Ok(text) = serde_json::to_string(value) else {
            return false;
        };
        let written = self.store.set_setting(key, &text).is_ok();
        if !written && !self.features.saved.unwritten {
            self.tell_user(t(UNWRITTEN).to_owned());
        }
        self.features.saved.unwritten = !written;
        written
    }

    pub fn save_settings(&mut self) {
        if !self.private {
            let settings = self.settings.clone();
            self.features.saved.settings_unwritten = !self.write("settings", &settings);
        }
    }

    fn picture(&self, host: &str, size: [usize; 2], pixels: &[u8]) -> Option<TextureHandle> {
        let picture = ColorImage::from_rgba_unmultiplied(size, pixels);
        let options = TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR };
        Some(self.egui.as_ref()?.egui_ctx.load_texture(format!("icon-{host}"), picture, options))
    }

    pub fn site_icon(&mut self, url: &str) -> Option<TextureHandle> {
        let host = host_of(url)?;
        if let Some(known) = self.features.saved.icons.get(&host) {
            return known.clone();
        }
        let kept = self.store.icon(&host).ok().flatten().filter(|(width, pixels)| *width > 0 && !pixels.is_empty() && pixels.len() % (width * 4) == 0);
        let icon = kept.and_then(|(width, pixels)| self.picture(&host, [width, pixels.len() / width / 4], &pixels));
        self.features.saved.icons.insert(host, icon.clone());
        icon
    }

    pub fn set_icon(&mut self, index: usize, picture: Option<([usize; 2], Vec<u8>)>) {
        let host = host_of(&self.tabs[index].url).unwrap_or_default();
        let Some((size, pixels)) = picture.and_then(|(size, pixels)| small(size, pixels)) else {
            self.tabs[index].icon = None;
            return;
        };
        let icon = self.picture(&host, size, &pixels);
        self.tabs[index].icon = icon.clone();
        if !host.is_empty() && self.settings.remember_history {
            let _ = self.store.set_icon(&host, size[0], &pixels);
            self.features.saved.icons.insert(host, icon);
        }
    }

    pub fn forget_icons(&mut self, goes: impl Fn(&str) -> bool) {
        let _ = self.store.forget_icons(goes);
        self.features.saved.icons.clear();
    }

    fn forget_most_icons(&mut self) {
        let bookmarks = self.marks().bookmarks("", usize::MAX >> 1).unwrap_or_default();
        let kept: HashSet<String> = bookmarks.iter().filter_map(|entry| host_of(&entry.url)).collect();
        self.forget_icons(|host| !kept.contains(host));
    }

    fn words(&self) -> Words {
        Words { language: odin_lang::language(), clock_24h: self.worn.look.clock_24h, t }
    }

    pub fn remembers(&self) -> bool {
        self.settings.remember_history && !self.settings.clear_on_exit.history
    }

    fn earlier_kept(&self) -> usize {
        if self.remembers() { self.settings.keep_sessions as usize } else { 0 }
    }

    fn keep(&self, job: impl FnOnce(&mut Kept) -> Said + Send + 'static) {
        if let Some((worker, _)) = &self.features.saved.worker {
            let _ = worker.send(Box::new(job));
        }
    }

    pub fn clean_leftovers(&mut self) {
        if self.private {
            return;
        }
        if self.settings.clear_on_exit.history {
            let _ = self.store.clear_history();
            self.forget_most_icons();
            self.forget_zooms();
        }
        self.forget_sites_in_gungnir();
    }

    pub fn forget_sites_in_gungnir(&self) {
        let sites = Sites::new(None, &self.settings.keep_cookies, []);
        if self.private || !self.settings.clear_on_exit.cookies || sites == Sites::All {
            return;
        }
        let data = self.servo.site_data_manager();
        let types = StorageType::Cookies | StorageType::Local | StorageType::Session;
        let names: Vec<String> = data.site_data(types).iter().map(servo::SiteData::name).filter(|name| sites.takes(name)).collect();
        data.clear_site_data(&names.iter().map(String::as_str).collect::<Vec<_>>(), types);
    }

    pub fn last_sweep(&self) -> Option<Sweep> {
        let sweep = || Sweep { databases: self.features.cleaning.databases.clone(), ..Sweep::of(&self.profile, &self.settings, self.features.saved.history_gone) };
        (!self.private).then(sweep)
    }

    pub fn start_saved(&mut self) {
        let previous = std::mem::take(&mut self.features.saved.previous);
        if self.private {
            return;
        }
        let open_again = self.settings.restore && !previous.tabs.is_empty();
        let journal = Arc::new(Journal::open(&self.profile, About { version: env!("CARGO_PKG_VERSION").into(), engine: "Gungnir, Chromium".into() }));
        let tabs = if self.settings.restore { TabsAfter::OpenedAgain } else { TabsAfter::KeptAside };
        let report = journal.begin(Ending { last_seen: Some(previous.time).filter(|time| *time > 0), tabs });
        if report.is_some() {
            let until = Instant::now() + NOTICE;
            self.features.saved.notice = Some(Notice { until, text: odin_keep::unexpected_end(open_again), report });
            self.wake_by(until);
        }
        odin_keep::install_panic_hook(journal.clone());
        self.listen_for_shutdown(&journal);
        self.features.saved.journal = Some(journal);

        let (worker, jobs) = channel::<Work>();
        let (profile, later) = (self.profile.clone(), self.later());
        let thread = std::thread::spawn(move || {
            let (mut kept, opened) = Kept::open(&profile);
            let mut news = opened.text();
            while let Ok(job) = jobs.recv() {
                let said = job(&mut kept);
                let (saved, earlier) = (kept.saved().to_vec(), kept.earlier().to_vec());
                let news = news.take();
                later(Box::new(move |browser| {
                    browser.sets_changed(saved, earlier, said);
                    if let Some(text) = news {
                        browser.tell_user(t(text).to_owned());
                    }
                }));
            }
            kept.write_the_rest();
        });
        self.features.saved.worker = Some((worker, thread));
        let most = self.earlier_kept();
        self.features.saved.most = self.settings.keep_sessions as usize;
        let time = if previous.time > 0 { previous.time } else { odin_keep::now() };
        let active = previous.active as u64;
        let past: Vec<Past> = previous.tabs.into_iter().zip(0..).map(|(tab, id)| Past { id, tab }).collect();
        let window = KeptWindow::of(&previous.workspaces, &past, active, t);
        self.keep(move |kept| match window {
            _ if most == 0 && kept.earlier().is_empty() => Ok(None),
            _ if most == 0 => kept.forget_earlier().map(|()| None),
            window => kept.put_away(window.into_iter().collect(), time, most).map(|()| None),
        });
    }

    fn listen_for_shutdown(&self, journal: &Arc<Journal>) {
        if let Ok(handle) = self.window.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            let journal = Arc::into_raw(journal.clone()) as usize;
            unsafe { SetWindowSubclass(handle.hwnd.get() as HWND, Some(watch_for_shutdown), 1, journal) };
        }
    }

    fn sets_changed(&mut self, saved: Vec<TabSet>, earlier: Vec<TabSet>, said: Said) {
        let state = &mut self.features.saved;
        state.saved = saved;
        state.earlier = earlier;
        match said {
            Ok(Some(text)) => self.tell_user(text),
            Ok(None) => {}
            Err(trouble) => self.tell_user(trouble.message(t)),
        }
    }

    pub fn saved_changed(&mut self) {
        let most = self.settings.keep_sessions as usize;
        if self.remembers() && most < self.features.saved.most {
            self.keep(move |kept| kept.keep_earlier(most).map(|()| None));
        }
        self.features.saved.most = most;
        if !self.remembers() {
            self.save_session();
        }
    }

    pub fn tick_saved(&mut self, now: Instant) {
        let state = &mut self.features.saved;
        state.sure.take_if(|(_, until)| *until <= now);
        state.copied.take_if(|(_, until)| *until <= now);
        state.notice.take_if(|notice| notice.until <= now);
        let next = [state.sure.as_ref().map(|sure| sure.1), state.copied.as_ref().map(|copied| copied.1), state.notice.as_ref().map(|notice| notice.until)];
        for until in next.into_iter().flatten() {
            self.wake_by(until);
        }
    }

    pub fn end_saved(&mut self) {
        if self.private {
            return;
        }
        if self.settings.clear_on_exit.history {
            self.forget_zooms();
            let _ = self.store.clear_history();
            self.forget_most_icons();
        }
        if self.earlier_kept() == 0 && !self.features.saved.earlier.is_empty() {
            self.keep(|kept| kept.forget_earlier().map(|()| None));
        }
        if let Some((worker, thread)) = self.features.saved.worker.take() {
            drop(worker);
            let _ = thread.join();
        }
        if let Some(journal) = &self.features.saved.journal {
            journal.end();
        }
    }

    pub fn run_saved(&mut self, command: crate::keys::Command) -> bool {
        if command != crate::keys::Command::SaveTabs {
            return false;
        }
        self.show_page(Page::SavedTabs);
        self.features.saved.fresh = true;
        true
    }

    pub fn forget_sessions(&mut self, since: Option<i64>) {
        self.keep(move |kept| match since {
            None => kept.forget_earlier().map(|()| None),
            Some(since) => {
                let gone: Vec<u64> = kept.earlier().iter().filter(|set| (set.time / 1000) as i64 >= since).map(|set| set.id).collect();
                gone.into_iter().try_for_each(|id| kept.remove(id)).map(|()| None)
            }
        });
    }

    pub fn history_cleared_since(&mut self, since: Option<i64>) {
        self.closed.clear();
        self.tabs.iter_mut().for_each(Tab::forget_trail);
        self.features.saved.history_gone = true;
        let _ = self.store.set_setting(HISTORY_GONE, "yes");
        self.forget_sessions(since);
        self.forget_most_icons();
        if since.is_none() {
            self.forget_zooms();
        }
        self.save_session();
    }

    pub fn history_cleared(&mut self) {
        self.history_cleared_since(None);
    }

    fn forget_zooms(&mut self) {
        if !self.settings.zooms.is_empty() {
            self.settings.zooms.clear();
            self.save_settings();
        }
    }

    pub fn note_crash(&mut self, index: usize, broken: &Broken) {
        let Some(journal) = self.features.saved.journal.clone() else {
            return;
        };
        let (reason, detail, is_part) = match broken {
            Broken::Crash(text) => (reason_of(text), text.clone(), false),
            Broken::NoChromium(text) => (Reason::LaunchFailed, text.clone(), true),
            Broken::ChromiumGone => (Reason::Crashed, String::new(), true),
            Broken::Error { .. } => return,
        };
        let address = self.tabs[index].url.clone();
        let later = self.later();
        std::thread::spawn(move || {
            let gone = Gone { reason, code: None, detail: &detail };
            journal.record(if is_part { Incident::PartStopped { part: "Chromium", gone } } else { Incident::PageGone { address: &address, gone } });
            later(Box::new(Browser::reports_changed));
        });
    }

    fn open_tabs(&self) -> Option<KeptWindow> {
        let past: Vec<Past> = self.tabs.iter().filter(|tab| tab.page == Page::Web && !tab.is_aside()).map(|tab| Past { id: tab.id, tab: tab.saved() }).collect();
        KeptWindow::of(&self.workspaces, &past, self.tab().id, t)
    }

    fn save_tabs(&mut self) {
        let Some(window) = self.open_tabs() else {
            self.tell_user(Trouble::NothingToSave.message(t));
            return;
        };
        let (name, words) = (std::mem::take(&mut self.features.saved.name), self.words());
        self.keep(move |kept| kept.save(vec![window], &name, Scope::Window, words).map(|_| Some(t("Saved.").to_owned())));
    }

    fn replace_set(&mut self, id: u64) {
        let Some(window) = self.open_tabs() else {
            self.tell_user(Trouble::NothingToSave.message(t));
            return;
        };
        let count = window.tabs.len() as u64;
        self.keep(move |kept| kept.replace(id, vec![window]).map(|()| Some(n(count, "Now it holds 1 tab.", "Now it holds {n} tabs."))));
    }

    fn open_set(&mut self, set: &TabSet, here: bool) {
        let current = self.workspaces.current();
        let was_active = self.tab().id;
        let (mut front, mut count) = (None, 0);
        for window in &set.windows {
            let mut places = BTreeMap::new();
            for (index, tab) in window.tabs.iter().enumerate() {
                if address::openable(&tab.url).is_none() {
                    continue;
                }
                let workspace = if here { current } else { *places.entry(tab.workspace).or_insert_with(|| self.workspace_for(window, tab)) };
                let KeptTab { url, title, pinned, .. } = tab.clone();
                let made = self.from_saved(SavedTab { url, title, workspace, pinned, ..SavedTab::default() });
                if index == window.active || front.is_none() {
                    front = Some(made.id);
                }
                self.tabs.push(made);
                count += 1;
            }
        }
        self.workspaces.select(current, &self.tabs);
        odin_keep::pinned_first(&mut self.tabs);
        self.active = self.place(was_active).unwrap_or(0);
        if here {
            self.tell_user(n(count, "1 tab added to this window.", "{n} tabs added to this window."));
        } else if let Some(index) = front.and_then(|id| self.place(id)) {
            self.select(index);
        }
        self.save_session();
    }

    fn workspace_for(&mut self, window: &KeptWindow, tab: &KeptTab) -> u32 {
        let Some(space) = window.workspaces.get(tab.workspace) else {
            return self.workspaces.current();
        };
        if let Some(known) = self.workspaces.list().iter().find(|workspace| workspace.shown(t) == space.name) {
            return known.id;
        }
        self.workspaces.create(&space.name, &space.icon, t);
        self.workspaces.current()
    }

    fn ask_file(
        &mut self,
        title: &'static str,
        kind: &'static str,
        ends: &'static [&'static str],
        name: Option<String>,
        then: impl FnOnce(&mut Browser, PathBuf) + Send + 'static,
    ) {
        if let Some(path) = self.test_files.take().and_then(|paths| paths.into_iter().next()) {
            then(self, path);
            return;
        }
        if self.test || self.features.saved.asking {
            return;
        }
        self.features.saved.asking = true;
        let mut dialog = rfd::FileDialog::new().set_parent(&*self.window).set_title(t(title)).add_filter(t(kind), ends);
        if let Some(name) = &name {
            dialog = dialog.set_file_name(name);
        }
        let later = self.later();
        std::thread::spawn(move || {
            let chosen = if name.is_some() { dialog.save_file() } else { dialog.pick_file() };
            later(Box::new(move |browser| {
                browser.features.saved.asking = false;
                if let Some(path) = chosen {
                    then(browser, path);
                }
            }));
        });
    }

    fn export_set(&mut self, set: TabSet) {
        let name = set.export_name(self.words());
        self.ask_file("Export saved tabs", "Saved tabs", &["json"], Some(name), |browser, path| {
            browser.keep(move |_| set.export(&path).map(|()| Some(t("Exported.").to_owned())));
        });
    }

    fn import_set(&mut self) {
        self.ask_file("Choose a file with saved tabs", "Saved tabs", &["json"], None, |browser, path| {
            let words = browser.words();
            browser.keep(move |kept| {
                let id = kept.import(&path, words)?;
                let count = kept.get(id).map_or(0, |set| set.tabs().count() as u64);
                Ok(Some(n(count, "Imported 1 tab.", "Imported {n} tabs.")))
            });
        });
    }

    fn sure(&mut self, ui: &mut Ui, places: &mut Places, name: &str, text: &'static str) -> bool {
        let asked = self.features.saved.sure.as_ref().is_some_and(|(key, _)| key == name);
        if !press(ui, places, name, if asked { t("Click again") } else { t(text) }) {
            return false;
        }
        self.features.saved.sure = (!asked).then(|| (name.to_owned(), Instant::now() + SURE_FOR));
        self.wake_by(Instant::now() + SURE_FOR);
        asked
    }

    pub fn draw_saved(&mut self, ui: &mut Ui) {
        let mut places = Places::new();
        self.column(ui, |this, ui| {
            let look = this.look;
            ui.horizontal(|ui| {
                heading(ui, t("Saved tabs"));
                if !this.private {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if press(ui, &mut places, "import", t("Import")) {
                            this.actions.push(Action::Do(Box::new(Browser::import_set)));
                        }
                    });
                }
            });
            ui.add_space(10.0);
            if this.private {
                quiet(ui, &look, t("Tabs of private windows are never saved."));
            } else {
                this.draw_saver(ui, &mut places);
                ui.add_space(10.0);
                field(&look).show(ui, |ui| {
                    this.fonts.for_text(ui.ctx(), &this.features.saved.search);
                    let search = &mut this.features.saved.search;
                    let edit = TextEdit::singleline(search).frame(Frame::NONE).desired_width(f32::INFINITY).hint_text(t("Search"));
                    put(&mut places, "search", ui.add(edit).rect);
                });
                let search = Search::new(&this.features.saved.search);

                section(ui, t("Saved"));
                let sets = std::mem::take(&mut this.features.saved.saved);
                if sets.is_empty() {
                    quiet(ui, &look, t("Give the open tabs a name above, and they wait here until you need them."));
                }
                this.draw_sets(ui, &mut places, &sets, &search, false);
                this.features.saved.saved = sets;

                this.draw_earlier(ui, &mut places, &search);
            }
            this.draw_closed(ui, &mut places);
        });
        self.features.saved.places = places;
    }

    fn draw_saver(&mut self, ui: &mut Ui, places: &mut Places) {
        let look = self.look;
        let count = self.open_tabs().map_or(0, |window| window.tabs.len() as u64);
        let text = if count == 0 { t("No pages to save").to_owned() } else { n(count, "Save 1 tab", "Save {n} tabs") };
        let mut save = false;
        let row = |ui: &mut Ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = Button::new(RichText::new(text).color(look.on_accent)).fill(look.accent).min_size(vec2(0.0, 30.0));
                let button = ui.add_enabled(count > 0, button);
                put(places, "save", button.rect);
                save |= button.clicked();
                let state = &mut self.features.saved;
                self.fonts.for_text(ui.ctx(), &state.name);
                let edit = TextEdit::singleline(&mut state.name).frame(Frame::NONE).desired_width(f32::INFINITY).hint_text(t("Name, for example Trip to Norway"));
                let edit = ui.add(edit);
                put(places, "name", edit.rect);
                if std::mem::take(&mut state.fresh) {
                    edit.request_focus();
                }
                save |= count > 0 && edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            });
        };
        field(&look).show(ui, |ui| ui.horizontal(row));
        if save {
            self.actions.push(Action::Do(Box::new(Browser::save_tabs)));
        }
    }

    fn draw_earlier(&mut self, ui: &mut Ui, places: &mut Places, search: &Search) {
        let look = self.look;
        let remembers = self.remembers();
        let most = self.settings.keep_sessions;
        let mut wish = most;
        ui.add_space(22.0);
        let usual = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 30.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Earlier sessions")).font(FontId::new(16.0, fonts::strong())));
            if remembers {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = |most: u32| if most == 0 { t("Keep none").to_owned() } else { tf("Keep the last {n}", &[("n", &most.to_string())]) };
                    let combo = ComboBox::from_id_salt("earlier sessions").selected_text(text(most)).show_ui(ui, |ui| {
                        for choice in CHOICES {
                            let response = ui.selectable_value(&mut wish, choice, text(choice));
                            put(places, &format!("keep {choice}"), response.rect);
                        }
                    });
                    let label = t("How many earlier sessions to keep");
                    combo.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, label));
                    put(places, "keep", combo.response.rect);
                });
            }
        });
        ui.spacing_mut().interact_size.y = usual;
        ui.add_space(6.0);
        if wish != most {
            let mut settings = self.settings.clone();
            settings.keep_sessions = wish;
            self.actions.push(Action::Change(settings));
        }
        if !remembers {
            quiet(ui, &look, t("Odin does not remember history, so it keeps no earlier sessions either."));
            return;
        }
        let sets = std::mem::take(&mut self.features.saved.earlier);
        if sets.is_empty() {
            quiet(ui, &look, t("What was open before Odin was closed will appear here."));
        }
        self.draw_sets(ui, places, &sets, search, true);
        self.features.saved.earlier = sets;
    }

    fn draw_sets(&mut self, ui: &mut Ui, places: &mut Places, sets: &[TabSet], search: &Search, earlier: bool) {
        let (look, words, now) = (self.look, self.words(), odin_keep::now());
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut found = sets.is_empty();
        for (place, set) in sets.iter().enumerate() {
            let when = odin_keep::when(set.time, now, words);
            let title = if set.name.is_empty() { &when } else { &set.name };
            if !search.fits_set(title, set) {
                continue;
            }
            found = true;
            self.fonts.for_text(ui.ctx(), title);
            let count = n(set.tabs().count() as u64, "1 tab", "{n} tabs");
            let facts = if set.name.is_empty() { format!("{count} · {}", set.sites(SHOWN_SITES).join(", ")) } else { format!("{count} · {when}") };
            let open = self.features.saved.open == Some(set.id);
            let name = format!("{} {place}", if earlier { "earlier" } else { "saved" });
            let mut opened = false;
            let response = row(ui, &look, Lead::Open(open), title, &facts, |ui| opened = press(ui, places, &format!("open {name}"), t("Open")));
            put(places, &name, response.rect);
            if opened {
                let set = set.clone();
                self.actions.push(Action::Do(Box::new(move |browser| browser.open_set(&set, false))));
            } else if response.clicked() {
                self.features.saved.open = (!open).then_some(set.id);
                self.features.saved.renaming = None;
                self.features.saved.sure = None;
            }
            if open {
                self.draw_set(ui, places, set, title, earlier);
            }
        }
        if !found {
            quiet(ui, &look, t("Nothing found."));
        }
    }

    fn draw_set(&mut self, ui: &mut Ui, places: &mut Places, set: &TabSet, title: &str, earlier: bool) {
        let look = self.look;
        let id = set.id;
        Frame::new().inner_margin(Margin { left: 38, right: 6, top: 8, bottom: 14 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if let Some(mut rename) = self.features.saved.renaming.take_if(|rename| rename.id == id) {
                let (mut done, mut cancel) = (false, false);
                ui.horizontal(|ui| {
                    self.fonts.for_text(ui.ctx(), &rename.name);
                    let edit = ui.add(TextEdit::singleline(&mut rename.name).desired_width(280.0).margin(Margin::symmetric(11, 7)).hint_text(t("Name")));
                    put(places, "new name", edit.rect);
                    if std::mem::take(&mut rename.fresh) {
                        edit.request_focus();
                    }
                    done = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                    done |= press(ui, places, "rename done", if earlier { t("Keep") } else { t("Save") });
                    cancel = press(ui, places, "rename cancel", t("Cancel")) || ui.input(|input| input.key_pressed(Key::Escape));
                });
                if done {
                    let (name, words) = (rename.name, self.words());
                    self.keep(move |kept| if earlier { kept.keep(id, &name, words) } else { kept.rename(id, &name) }.map(|()| None));
                } else if !cancel {
                    self.features.saved.renaming = Some(rename);
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    if press(ui, places, "add", t("Add to this window")) {
                        let set = set.clone();
                        self.actions.push(Action::Do(Box::new(move |browser| browser.open_set(&set, true))));
                    }
                    if press(ui, places, "rename", if earlier { t("Keep under a name") } else { t("Rename") }) {
                        self.features.saved.renaming = Some(Rename { id, name: if earlier { String::new() } else { title.to_owned() }, fresh: true });
                    }
                    if !earlier && self.sure(ui, places, "replace", "Replace with open tabs") {
                        self.actions.push(Action::Do(Box::new(move |browser| browser.replace_set(id))));
                    }
                    if press(ui, places, "export", t("Export")) {
                        let set = set.clone();
                        self.actions.push(Action::Do(Box::new(move |browser| browser.export_set(set))));
                    }
                    if self.sure(ui, places, "delete", "Delete") {
                        self.features.saved.open = None;
                        self.keep(move |kept| kept.remove(id).map(|()| None));
                    }
                });
            }
            let groups = set.groups();
            ui.spacing_mut().item_spacing.y = 2.0;
            for group in &groups {
                if groups.len() > 1 {
                    ui.add_space(4.0);
                    self.fonts.for_text(ui.ctx(), group.workspace);
                    ui.label(RichText::new(group.workspace).size(12.5).color(look.quiet));
                }
                for (index, tab) in group.tabs.iter().enumerate() {
                    self.draw_kept_tab(ui, places, &format!("tab {index}"), &tab.url, &tab.title, &look);
                }
            }
        });
    }

    fn draw_kept_tab(&mut self, ui: &mut Ui, places: &mut Places, name: &str, url: &str, title: &str, look: &Look) -> bool {
        self.fonts.for_text(ui.ctx(), title);
        let site = address::site(url).unwrap_or_default();
        let icon = self.site_icon(url);
        let response = row(ui, look, Lead::Site(icon), if title.is_empty() { url } else { title }, &site, |_| {}).on_hover_text(url);
        put(places, name, response.rect);
        if name.starts_with("tab") && (response.clicked() || response.middle_clicked()) {
            self.actions.push(Action::OpenInNewTab(url.to_owned()));
        }
        response.clicked()
    }

    fn draw_closed(&mut self, ui: &mut Ui, places: &mut Places) {
        let look = self.look;
        section(ui, t("Closed in this window"));
        if self.closed.is_empty() {
            quiet(ui, &look, t("Tabs you close will appear here."));
            return;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        let closed = std::mem::take(&mut self.closed);
        for (index, tab) in closed.iter().enumerate().rev() {
            if self.draw_kept_tab(ui, places, &format!("closed {index}"), &tab.url, &tab.title, &look) {
                self.actions.push(Action::Do(Box::new(move |browser| {
                    if index < browser.closed.len() {
                        let tab = browser.closed.remove(index);
                        browser.closed.push(tab);
                        browser.run(crate::keys::Command::ReopenTab);
                    }
                })));
            }
        }
        self.closed = closed;
    }

    fn read_reports(&mut self) {
        let Some(journal) = self.features.saved.journal.clone() else {
            self.features.saved.reports = Some(Vec::new());
            return;
        };
        self.features.saved.reading = true;
        let later = self.later();
        std::thread::spawn(move || {
            let reports = journal.list().into_iter().map(|report| (journal.read(&report.id).unwrap_or_default(), report)).map(|(text, report)| (report, text)).collect();
            later(Box::new(move |browser| {
                let state = &mut browser.features.saved;
                state.reading = false;
                state.reports = (!std::mem::take(&mut state.outdated)).then_some(reports);
            }));
        });
    }

    fn reports_changed(&mut self) {
        let state = &mut self.features.saved;
        state.reports = None;
        state.outdated = state.reading;
    }

    pub fn change_reports(&mut self, change: impl FnOnce(&Journal) + Send + 'static) {
        if let Some(journal) = self.features.saved.journal.clone() {
            let later = self.later();
            std::thread::spawn(move || {
                change(&journal);
                later(Box::new(Browser::reports_changed));
            });
        }
    }

    pub fn draw_crashes(&mut self, ui: &mut Ui) {
        if self.features.saved.reports.is_none() && !self.features.saved.reading {
            self.read_reports();
        }
        let mut places = Places::new();
        self.column(ui, |this, ui| {
            let look = this.look;
            let reports = this.features.saved.reports.take();
            let some = reports.as_ref().is_some_and(|reports| !reports.is_empty());
            ui.horizontal(|ui| {
                heading(ui, t("Crash reports"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if some && this.sure(ui, &mut places, "delete all", "Delete all") {
                        this.change_reports(Journal::clear);
                    }
                    if !this.private && press(ui, &mut places, "folder", t("Open the folder")) {
                        this.open_reports_folder();
                    }
                });
            });
            ui.add_space(6.0);
            quiet(
                ui,
                &look,
                t("Reports stay on this computer. Odin sends nothing to anybody, so if you want to show one, copy it yourself. A report names the site but never the full address, and private windows leave nothing here."),
            );
            ui.add_space(18.0);
            if reports.is_some() && !some {
                quiet(ui, &look, t("Nothing has crashed. If something does, a report will appear here."));
            }
            let (words, now) = (this.words(), odin_keep::now());
            ui.spacing_mut().item_spacing.y = 2.0;
            for (place, (report, text)) in reports.iter().flatten().enumerate() {
                let open = this.features.saved.report.as_ref() == Some(&report.id);
                let when = odin_keep::when(report.time, now, words);
                let facts = if report.place.is_empty() { when } else { format!("{} · {when}", report.place) };
                let response = row(ui, &look, Lead::Open(open), t(report.kind.text()), &facts, |_| {});
                put(&mut places, &format!("report {place}"), response.rect);
                if response.clicked() {
                    this.features.saved.report = (!open).then(|| report.id.clone());
                }
                if open {
                    this.draw_report(ui, &mut places, &report.id, text);
                }
            }
            if this.features.saved.reports.is_none() {
                this.features.saved.reports = reports;
            }
        });
        self.features.saved.places = places;
    }

    fn draw_report(&mut self, ui: &mut Ui, places: &mut Places, id: &str, text: &str) {
        let look = self.look;
        Frame::new().inner_margin(Margin { left: 38, right: 6, top: 8, bottom: 14 }).show(ui, |ui| {
            self.fonts.for_text(ui.ctx(), text);
            Frame::new().fill(look.surface).corner_radius(look.small_corners()).inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(text.trim_end().replace('\r', "")).font(FontId::monospace(12.0)).color(look.ink)).wrap().selectable(true));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let copied = self.features.saved.copied.as_ref().is_some_and(|(key, _)| key == id);
                if press(ui, places, "copy", if copied { t("Copied") } else { t("Copy") }) {
                    if !self.test {
                        self.copy(text.to_owned());
                    }
                    let until = Instant::now() + SURE_FOR;
                    self.features.saved.copied = Some((id.to_owned(), until));
                    self.wake_by(until);
                }
                if press(ui, places, "delete", t("Delete")) {
                    let id = id.to_owned();
                    self.change_reports(move |journal| {
                        journal.remove(&id);
                    });
                }
            });
        });
    }

    fn open_reports_folder(&self) {
        if let Some(journal) = self.features.saved.journal.as_ref().filter(|_| !self.test) {
            let mut explorer = Process::new("explorer.exe");
            explorer.arg(journal.folder());
            let _ = system::start_apart(explorer);
        }
    }

    pub fn draw_saved_popup(&mut self, ui: &mut Ui) {
        self.draw_bookmark_editor(ui);
        let Some(notice) = self.features.saved.notice.take_if(|notice| notice.until > Instant::now()) else {
            return;
        };
        let look = self.look;
        let mut places = std::mem::take(&mut self.features.saved.places);
        let (mut show, mut close) = (false, false);
        Area::new(Id::new("unclean end")).order(Order::Foreground).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -72.0)).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.spacing_mut().button_padding = vec2(12.0, 6.0);
                ui.spacing_mut().interact_size.y = 30.0;
                let text = RichText::new(t(notice.text)).color(look.ink);
                let room = ui.ctx().content_rect().width() - 64.0;
                let narrow = room < 690.0;
                if narrow {
                    ui.set_max_width(room);
                    ui.add(Label::new(text.clone()).wrap());
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    if !narrow {
                        ui.add(Label::new(text).extend());
                        ui.add_space(8.0);
                    }
                    show = press(ui, &mut places, "show report", t("Show the report"));
                    close = press(ui, &mut places, "close notice", t("Close"));
                });
            });
        });
        self.features.saved.places = places;
        if show {
            self.features.saved.report = notice.report;
            self.actions.push(Action::Do(Box::new(|browser| browser.show_page(Page::Crashes))));
        } else if !close {
            self.features.saved.notice = Some(notice);
        }
    }

    fn import_bookmarks(&mut self) {
        self.ask_file("Choose a bookmarks file exported from another browser", "Bookmarks", &["html", "htm"], None, |browser, path| {
            let later = browser.later();
            std::thread::spawn(move || {
                let found = odin_keep::read_bookmarks(&path);
                later(Box::new(move |browser| browser.bookmarks_read(found)));
            });
        });
    }

    fn bookmarks_read(&mut self, found: Result<Vec<(String, String)>, Trouble>) {
        let text = match found.map(|list| self.marks().import_bookmarks(&list)) {
            Ok(Ok(0)) => t("No new bookmarks in that file.").to_owned(),
            Ok(Ok(count)) => n(count as u64, "Imported 1 bookmark.", "Imported {n} bookmarks."),
            Ok(Err(_)) => t(UNWRITTEN).to_owned(),
            Err(trouble) => trouble.message(t),
        };
        self.refresh_lists();
        self.show_address();
        self.tell_user(text);
    }

    pub fn draw_import_bookmarks(&mut self, ui: &mut Ui) {
        let mut places = std::mem::take(&mut self.features.saved.places);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if press(ui, &mut places, "import bookmarks", t("Import")) {
                self.actions.push(Action::Do(Box::new(Browser::import_bookmarks)));
            }
        });
        self.features.saved.places = places;
    }

    pub fn draw_bookmark_pencil(&mut self, ui: &mut Ui, place: Rect, id: Id, entry: &Entry) {
        let look = self.look;
        let pencil = ui.interact(place, id.with("edit"), Sense::click()).on_hover_text(t("Edit"));
        if pencil.hovered() {
            ui.painter().rect_filled(place, 6.0, look.line);
        }
        draw::icon(ui.painter(), "pencil", place.center(), 12.0, look.quiet);
        put(&mut self.features.saved.places, "edit bookmark", place);
        if pencil.clicked() {
            let Entry { url, title, .. } = entry.clone();
            let name = if title.is_empty() { address::short(&url) } else { title.clone() };
            self.features.saved.bookmark = Some(BookmarkEditor { old: url.clone(), url, title, name, fresh: true });
        }
    }

    fn draw_bookmark_editor(&mut self, ui: &mut Ui) {
        let Some(mut editor) = self.features.saved.bookmark.take() else {
            return;
        };
        let look = self.look;
        let (mut save, mut cancel) = (false, false);
        let mut places = std::mem::take(&mut self.features.saved.places);
        let frame = Frame::popup(&ui.ctx().global_style()).inner_margin(20.0);
        let shown = Modal::new(Id::new("edit bookmark")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.spacing_mut().button_padding = vec2(14.0, 6.0);
            self.fonts.for_text(ui.ctx(), &editor.name);
            let title = line(ui, &tf("Edit {name}", &[("name", &editor.name)]), 17.0, look.ink, 380.0);
            ui.add(Label::new(title));
            let fresh = std::mem::take(&mut editor.fresh);
            for (name, value, hint) in [("bookmark name", &mut editor.title, t("Name")), ("bookmark address", &mut editor.url, t("Address"))] {
                self.fonts.for_text(ui.ctx(), value);
                let edit = ui.add(TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY).margin(Margin::symmetric(11, 8)));
                put(&mut places, name, edit.rect);
                if fresh && name == "bookmark name" {
                    edit.request_focus();
                }
                save |= edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            }
            ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = Button::new(RichText::new(t("Save")).color(look.on_accent)).fill(look.accent).min_size(vec2(0.0, 30.0));
                let button = ui.add(button);
                put(&mut places, "bookmark save", button.rect);
                save |= button.clicked();
                cancel = press(ui, &mut places, "bookmark cancel", t("Cancel"));
            }));
        });
        self.features.saved.places = places;
        if let Some(url) = save.then(|| web_address(&editor.url)).flatten() {
            let title = if editor.title.trim().is_empty() { url.clone() } else { editor.title.trim().to_owned() };
            self.actions.push(Action::Do(Box::new(move |browser| {
                let trouble = match browser.marks().change_bookmark(&editor.old, &url, &title) {
                    Ok(true) => None,
                    Ok(false) => Some("You already have a bookmark with this address."),
                    Err(_) => Some(UNWRITTEN),
                };
                if let Some(text) = trouble {
                    browser.tell_user(t(text).to_owned());
                    browser.features.saved.bookmark = Some(editor);
                }
                browser.refresh_lists();
                browser.show_address();
            })));
        } else if !cancel && !shown.should_close() {
            self.features.saved.bookmark = Some(editor);
        }
    }

    pub fn draw_exit_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let clear = &mut settings.clear_on_exit;
        switch(ui, &mut clear.history, t("Delete history on exit"));
        let cookies = switch(ui, &mut clear.cookies, t("Delete cookies on exit"));
        if settings.keep_cookies.is_empty() {
            cookies.on_hover_text(t("You will be signed out everywhere."));
        }
        switch(ui, &mut clear.cache, t("Delete cached files on exit"));
    }

    pub fn saved_facts(&self) -> serde_json::Value {
        let state = &self.features.saved;
        let sets = |list: &[TabSet]| {
            list.iter()
                .map(|set| serde_json::json!({ "name": set.name, "time": set.time, "tabs": set.tabs().map(|tab| &tab.url).collect::<Vec<_>>() }))
                .collect::<Vec<_>>()
        };
        serde_json::json!({
            "saved": sets(&state.saved), "earlier": sets(&state.earlier), "closed": self.closed.iter().map(|tab| &tab.url).collect::<Vec<_>>(),
            "reports": state.reports.as_ref().map(|reports| reports.iter().map(|(report, text)| serde_json::json!({
                "kind": report.kind.text(), "place": report.place, "text": text,
            })).collect::<Vec<_>>()),
            "report": state.report, "notice": state.notice.as_ref().map(|notice| notice.text), "toast": self.toast.as_ref().map(|toast| &toast.0),
            "places": state.places,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_tells_its_host() {
        assert_eq!(host_of_database("https_www.example.org_0.indexeddb.leveldb"), Some("www.example.org"));
        assert_eq!(host_of_database("http_localhost_8000.indexeddb.blob"), Some("localhost"));
        assert_eq!(host_of_database("something"), None);
    }

    #[test]
    fn a_bookmark_needs_an_address() {
        assert_eq!(web_address(" example.org ").as_deref(), Some("https://example.org/"));
        assert_eq!(web_address("http://example.org/a").as_deref(), Some("http://example.org/a"));
        assert_eq!(web_address("two words"), None);
        assert_eq!(web_address("about:blank"), None);
        assert_eq!(web_address(""), None);
    }
}
