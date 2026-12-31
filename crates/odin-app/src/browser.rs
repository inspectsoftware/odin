use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command as Process;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Id, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use egui_glow::EguiGlow;
use egui_winit::accesskit_winit;
use euclid::{Point2D, Scale};
use odin_lang::t;
use odin_keep::Workspaces;
use odin_link::{Edit, Pick};
use odin_mods::{Wallpaper, Worn};
use odin_profile::{Entry, Store, Trouble};
use servo::{
    Code, CompositionEvent, CompositionState, DeviceIntPoint, DeviceIntRect, DeviceIntSize,
    EmbedderControl, EmbedderControlId, EventLoopWaker, ImeEvent, InputEvent, Key, KeyState, KeyboardEvent, LoadStatus, Location, Modifiers, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, NamedKey, OffscreenRenderingContext, Opts, PixelFormat,
    Preferences, RenderingContext, Servo, ServoBuilder, WebViewBuilder, WebViewId, WebViewPoint, WheelDelta, WheelEvent,
    WheelMode, WindowRenderingContext,
};
use url::Url;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton as WinitButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::platform::windows::{Color, WindowAttributesExtWindows, WindowExtWindows};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};
use winit::window::{CursorIcon, Fullscreen, Icon, Window, WindowId};

use crate::address;
use crate::chromium::{self, Link, Pictures};
use crate::fallback::{Broken, Control, GOODBYE, Picker, SpotChoice};
use crate::fonts::Fonts;
use crate::keys::{self, Command};
use crate::features::Features;
use crate::panels::Aside;
use crate::page::{Delegate, Guard, PageEvent};
use crate::ravens::Ravens;
use crate::remote::{self, Order};
use crate::route::Engine;
use crate::settings::{SavedTab, Session, Settings};
use crate::start::DialEditor;
use crate::system;
use crate::theme::Look;
use crate::view::Offer;
use crate::view::ADDRESS;
use crate::web::{Web, WebId};

const LINE: f64 = 76.0;
const ZOOMS: [f32; 15] = [0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
pub const CLEAN: &str = "odin://clean";
const KEPT_CLOSED: usize = 25;
const KEPT_BEHIND: usize = 10;
const KEPT_AHEAD: usize = 5;
const CLICK_COUNTS_FOR: Duration = Duration::from_secs(5);
const LIST_CLOSES_ITSELF_WITHIN: Duration = Duration::from_secs(1);
const NOTICE_LASTS: Duration = Duration::from_secs(4);
const LONGEST_EXIT: Duration = Duration::from_secs(10);
const LOAD_BEGINS_WITHIN: Duration = Duration::from_secs(2);
const KEPT: Duration = Duration::from_secs(10);
const SESSION_RESTS: Duration = Duration::from_millis(1500);
pub const LINGER: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub enum UserEvent {
    Wake,
    Repaint(Duration),
    Order(Order),
    Open(Vec<String>, Sender<()>),
    Files(Option<Vec<PathBuf>>),
    Access(accesskit_winit::Event),
    Chromium(u64, chromium::Event),
    Run(Job),
}

pub struct Job(pub Box<dyn FnOnce(&mut Browser) + Send>);

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Job")
    }
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

#[derive(Clone)]
struct Waker(EventLoopProxy<UserEvent>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.send_event(UserEvent::Wake);
    }
}

pub struct Options {
    pub profile: PathBuf,
    pub private: bool,
    pub test: bool,
    pub urls: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Start,
    Web,
    History,
    Bookmarks,
    Downloads,
    SavedTabs,
    Crashes,
    Control,
    Cleaner,
    Player,
    Extensions,
    Studio,
    Settings,
}

impl Page {
    const OWN: [(Self, &str, &str); 11] = [
        (Self::History, "odin://history", "History"),
        (Self::Bookmarks, "odin://bookmarks", "Bookmarks"),
        (Self::Downloads, "odin://downloads", "Downloads"),
        (Self::SavedTabs, "odin://tabs", "Saved tabs"),
        (Self::Crashes, "odin://crashes", "Crash reports"),
        (Self::Control, "odin://control", "Control"),
        (Self::Cleaner, "odin://cleaner", "Cleaner"),
        (Self::Player, "odin://player", "Player"),
        (Self::Extensions, "odin://extensions", "Extensions"),
        (Self::Studio, "odin://studio", "Builder and mods"),
        (Self::Settings, "odin://settings", "Settings"),
    ];

    pub fn address(self) -> &'static str {
        Self::OWN.iter().find(|page| page.0 == self).map_or("", |page| page.1)
    }

    pub fn name(self) -> &'static str {
        Self::OWN.iter().find(|page| page.0 == self).map_or("New tab", |page| page.2)
    }

    pub fn from_address(text: &str) -> Option<Self> {
        match text.trim().trim_end_matches('/') {
            "odin://start" => Some(Self::Start),
            text => Self::OWN.iter().find(|page| page.1 == text).map(|page| page.0),
        }
    }
}

pub struct Load {
    pub url: String,
    pub visit: bool,
    pub again: bool,
    pub by_page: bool,
    pub begin_by: Option<Instant>,
}

impl Load {
    pub fn new(url: Url, visit: bool) -> Self {
        let begin_by = (url.scheme() != "about").then(|| Instant::now() + LOAD_BEGINS_WITHIN);
        Self { url: url.into(), visit, again: false, by_page: false, begin_by }
    }
}

pub struct Tab {
    pub id: u64,
    pub view: Option<Web>,
    pub page: Page,
    pub url: String,
    pub title: String,
    pub icon: Option<TextureHandle>,
    pub loading: bool,
    pub broken: Option<Broken>,
    pub zoom: f32,
    pub going: Option<Load>,
    pub committed: bool,
    pub named: bool,
    pub stopped: bool,
    pub rename: Option<Rename>,
    pub place: usize,
    pub touched: Option<Instant>,
    pub arrived: bool,
    pub behind: Vec<String>,
    pub ahead: Vec<String>,
    pub trail: Trail,
    pub media: bool,
    pub workspace: u32,
    pub pinned: bool,
    pub muted: bool,
    pub audible: bool,
    pub used: Instant,
    pub opened: Instant,
    pub context: Option<Rc<OffscreenRenderingContext>>,
    pub panel: Option<String>,
    pub upgraded: Option<Url>,
}

impl odin_keep::Tab for Tab {
    fn id(&self) -> u64 {
        self.id
    }

    fn workspace(&self) -> u32 {
        self.workspace
    }

    fn pinned(&self) -> bool {
        self.pinned
    }

    fn address(&self) -> &str {
        Tab::address(self)
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn set_workspace(&mut self, workspace: u32) {
        self.workspace = workspace;
    }

    fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rename {
    IfNamed,
    Always,
}

#[derive(Default)]
pub struct Trail {
    urls: Vec<String>,
    place: usize,
    forgotten: usize,
}

impl Tab {
    pub fn on_chromium(&self) -> bool {
        self.page == Page::Web && self.view.as_ref().is_some_and(|view| view.chromium().is_some())
    }

    pub fn leave_behind(&mut self) {
        self.behind = self.around().0;
        self.ahead.clear();
        if self.page == Page::Web && self.committed && !self.url.is_empty() {
            self.behind.push(self.url.clone());
        }
        self.trail = Trail::default();
    }

    pub fn around(&self) -> (Vec<String>, Vec<String>) {
        let Trail { urls, place, forgotten } = &self.trail;
        let behind = self.behind.iter().chain(urls.iter().take(*place).skip(*forgotten)).cloned().collect();
        let ahead = self.ahead.iter().chain(urls.iter().skip((place + 1).max(*forgotten)).rev()).cloned().collect();
        (behind, ahead)
    }

    pub fn follow_trail(&mut self, urls: Vec<String>, place: usize) {
        if place == self.trail.place + 1 && !self.trail.urls.is_empty() && self.trail.urls.get(place) != urls.get(place) {
            self.ahead.clear();
        }
        self.trail = Trail { urls, place, forgotten: self.trail.forgotten };
    }

    pub fn forget_trail(&mut self) {
        self.behind.clear();
        self.ahead.clear();
        self.trail.forgotten = self.trail.urls.len();
    }

    pub fn address(&self) -> &str {
        match (&self.going, self.page) {
            (Some(load), Page::Web) if !load.by_page || self.url.is_empty() => &load.url,
            (_, Page::Web) => &self.url,
            _ => self.page.address(),
        }
    }

    pub fn saved(&self) -> SavedTab {
        let url = if self.page == Page::Web && !self.url.is_empty() { &self.url } else { self.address() };
        let (mut behind, mut ahead) = self.around();
        for (list, most) in [(&mut behind, KEPT_BEHIND), (&mut ahead, KEPT_AHEAD)] {
            list.retain(|url| Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "file")));
            list.drain(..list.len().saturating_sub(most));
        }
        SavedTab { url: url.to_owned(), title: self.title.clone(), workspace: self.workspace, pinned: self.pinned, muted: self.muted, behind, ahead }
    }

    pub fn name(&self) -> String {
        match self.page {
            Page::Web if self.title.is_empty() => address::short(self.address()),
            Page::Web => self.title.clone(),
            page => t(page.name()).to_owned(),
        }
    }
}

pub enum Action {
    Run(Command),
    Do(Box<dyn FnOnce(&mut Browser)>),
    Stop,
    Go(String),
    GoInNewTab(String),
    Open(String),
    OpenInNewTab(String),
    Select(usize),
    Close(usize),
    MoveBefore(u64, Option<u64>),
    Toggle(Aside),
    CloseAside,
    Forget(String),
    ClearHistory,
    RemoveBookmark(String),
    ChoosePicture,
    Change(Settings),
    ControlDone,
    SpotChoice(SpotChoice),
    UseEngine(Engine),
}

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    options: Option<Options>,
    browser: Rc<RefCell<Option<Browser>>>,
}

struct Shutdown {
    proxy: EventLoopProxy<UserEvent>,
    browser: Rc<RefCell<Option<Browser>>>,
}

unsafe extern "system" fn end_with_windows(window: HWND, message: u32, w: WPARAM, l: LPARAM, _id: usize, shutdown: usize) -> LRESULT {
    if message == WM_ENDSESSION && w != 0 {
        let shutdown = unsafe { &*(shutdown as *const Shutdown) };
        if let Some(browser) = shutdown.browser.try_borrow_mut().ok().and_then(|mut browser| browser.take()) {
            browser.end();
            let _ = shutdown.proxy.send_event(UserEvent::Wake);
            return 0;
        }
    }
    unsafe { DefSubclassProc(window, message, w, l) }
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>, options: Options) -> Self {
        Self { proxy, options: Some(options), browser: Rc::default() }
    }
}

#[derive(Default)]
pub struct Listing {
    pub search: String,
    pub list: Option<Vec<Entry>>,
    pub asking: bool,
}

pub type Answer = Box<dyn FnOnce(&mut Browser, Option<String>)>;

pub struct Browser {
    pub window: Rc<Window>,
    pub window_context: Rc<WindowRenderingContext>,
    pub page_context: Rc<OffscreenRenderingContext>,
    pub egui: Option<EguiGlow>,
    pub delegate: Rc<Delegate>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub closed: Vec<SavedTab>,
    pub store: Store,
    pub kept: Option<Store>,
    pub settings: Settings,
    pub worn: Worn,
    pub shelf: odin_mods::Shelf,
    pub look: Look,
    pub workspaces: Workspaces,
    pub aside: Option<Aside>,
    pub aside_area: Rect,
    pub in_aside: bool,
    pub spaces: crate::spaces::Spaces,
    pub find: crate::find::Find,
    pub covered: Vec<Rect>,
    pub fonts: Fonts,
    pub logo: Option<TextureHandle>,
    pub marks: Option<(TextureHandle, TextureHandle)>,
    pub private: bool,
    pub test: bool,
    pub profile: PathBuf,
    pub next_id: u64,
    pub page_area: Rect,
    pub page_focus: bool,
    pub pointer: Pos2,
    pub pointer_over: Option<u64>,
    pub pressed: Vec<(WebId, MouseButton)>,
    pub last_press: Option<(WebId, WebViewPoint, Instant)>,
    pub keys_in_page: Vec<Code>,
    pub held: Modifiers,
    pub window_focus: bool,
    pub away: Option<Instant>,
    pub opened: bool,
    pub hold: Option<f32>,
    pub ravens: Arc<Mutex<Ravens>>,
    pub dial_editor: Option<DialEditor>,
    pub field: Option<(EmbedderControlId, DeviceIntRect)>,
    pub ime: bool,
    pub composing: bool,
    pub picker: Option<Picker>,
    pub test_files: Option<Vec<PathBuf>>,
    pub address: String,
    pub editing_address: bool,
    pub focus_address: bool,
    pub suggestions: Vec<Offer>,
    pub chosen: usize,
    pub search: String,
    pub listings: HashMap<Page, Listing>,
    pub settings_part: crate::prefs::Part,
    pub tiles: Vec<Pos2>,
    pub features: Features,
    pub answers: HashMap<u64, (u64, Answer)>,
    pub next_question: u64,
    pub bookmarked: bool,
    pub control: Option<Control>,
    pub hint: Option<(Option<EmbedderControlId>, String)>,
    pub control_at: u64,
    pub control_of: u64,
    pub status: Option<String>,
    pub trouble: Option<Trouble>,
    pub notice_until: Option<Instant>,
    pub window_full: bool,
    pub page_full: Option<WebId>,
    pub actions: Vec<Action>,
    pub wake_at: Option<Instant>,
    pub shot: Option<PathBuf>,
    pub frames: u64,
    pub chromium: Option<Rc<Link>>,
    pub chromium_runs: u64,
    pub chromium_idle: Option<Instant>,
    pub chromium_over: Option<Receiver<()>>,
    pub titles: HashMap<String, String>,
    pub session_due: Option<Instant>,
    pub pictures: Pictures,
    pub shown_pictures: Vec<(u64, egui::TextureId, egui::Vec2)>,
    pub toast: Option<(String, Instant)>,
    pub quit: bool,
    pub proxy: EventLoopProxy<UserEvent>,
    pub servo: Servo,
}

fn preferences(private: bool) -> Preferences {
    Preferences {
        dom_adoptedstylesheet_enabled: true,
        dom_exec_command_enabled: true,
        dom_fontface_enabled: true,
        dom_indexeddb_enabled: !private,
        dom_intersection_observer_enabled: true,
        dom_offscreen_canvas_enabled: true,
        dom_permissions_enabled: true,
        dom_visual_viewport_enabled: true,
        dom_webgl2_enabled: true,
        layout_css_columns_enabled: true,
        layout_css_container_queries_enabled: true,
        layout_css_font_variations_enabled: true,
        layout_css_writing_mode_enabled: true,
        ..Preferences::default()
    }
}

fn system_language(setting: &str) -> &'static str {
    let system: Vec<String> = sys_locale::get_locales().collect();
    odin_lang::pick(setting, system.iter().map(String::as_str))
}

fn window_icon() -> Option<Icon> {
    let picture = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.into_rgba8();
    let (width, height) = picture.dimensions();
    Icon::from_rgba(picture.into_raw(), width, height).ok()
}

fn mark(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let picture = image::load_from_memory(bytes).ok()?.into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    let picture = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
    let options = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
    Some(ctx.load_texture(name, picture, options))
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(options) = self.options.take() {
            let browser = Browser::new(event_loop, self.proxy.clone(), options);
            if let Ok(RawWindowHandle::Win32(handle)) = browser.window.window_handle().map(|handle| handle.as_raw()) {
                let shutdown = Box::leak(Box::new(Shutdown { proxy: self.proxy.clone(), browser: self.browser.clone() }));
                unsafe { SetWindowSubclass(handle.hwnd.get() as HWND, Some(end_with_windows), 2, std::ptr::from_mut(shutdown) as usize) };
            }
            self.browser.replace(Some(browser));
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(browser)) = (cause, &mut *self.browser.borrow_mut()) {
            browser.wake_at = None;
            browser.check_loads();
            browser.check_chromium();
            browser.check_session();
            browser.tick();
            browser.window.request_redraw();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let mut browser = self.browser.borrow_mut();
        let Some(browser) = &mut *browser else {
            event_loop.exit();
            return;
        };
        match event {
            UserEvent::Wake => browser.spin(),
            UserEvent::Repaint(delay) if delay.is_zero() => browser.window.request_redraw(),
            UserEvent::Repaint(delay) => {
                if let Some(at) = Instant::now().checked_add(delay) {
                    browser.wake_by(at);
                }
            }
            UserEvent::Order(order) => browser.obey(order),
            UserEvent::Open(..) if browser.quit => {}
            UserEvent::Open(urls, taken) => {
                browser.open_from_outside(&urls);
                let _ = taken.send(());
            }
            UserEvent::Files(paths) => browser.files_chosen(paths),
            UserEvent::Access(event) => browser.on_access(event.window_event),
            UserEvent::Chromium(run, event) => browser.on_chromium(run, event),
            UserEvent::Run(job) => {
                job.0(browser);
                browser.window.request_redraw();
            }
        }
        browser.after(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(browser) = &mut *self.browser.borrow_mut() {
            if id == browser.window.id() {
                browser.on_window_event(event);
            } else {
                browser.on_small_event(id, event);
            }
            browser.after(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let wake_at = self.browser.borrow().as_ref().and_then(|browser| browser.wake_at);
        event_loop.set_control_flow(wake_at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        let browser = self.browser.take();
        if let Some(browser) = browser {
            browser.end();
        }
    }
}

impl Browser {
    fn end(mut self) {
        system::end_within(LONGEST_EXIT, self.private);
        self.window.set_visible(false);
        self.save_session();
        self.end_features();
        if let Some(Control::Dialog(dialog)) = self.control.take() {
            dialog.let_go();
        }
        self.picker = None;
        self.tabs.clear();
        self.end_chromium();
        let chromium = self.chromium_over.take();
        self.forget_sites_in_gungnir();
        let sweep = self.last_sweep();
        if let Some(mut egui) = self.egui.take() {
            let _ = self.window_context.make_current();
            self.pictures.keep(&mut egui.painter, |_| false);
            egui.destroy();
        }
        drop(self);
        if let Some(chromium) = chromium {
            let _ = chromium.recv_timeout(GOODBYE);
        }
        if let Some(sweep) = sweep {
            sweep.carry_out();
        }
    }

    fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<UserEvent>, options: Options) -> Self {
        let file = options.profile.join("odin.sqlite");
        let (store, trouble) = if options.private { (Store::in_memory(), None) } else { Store::open_or_replace(&file) };
        let saved = if options.private { Store::open(&file).ok() } else { None };
        let settings: Settings = saved
            .as_ref()
            .unwrap_or(&store)
            .setting("settings")
            .ok()
            .flatten()
            .map(|text| crate::settings::read(&text))
            .unwrap_or_default();
        odin_lang::set_language(system_language(&settings.language));
        let shelf = odin_mods::Shelf::open(options.profile.join("mods"));
        let worn = settings.appearance.worn(&shelf.switched_on(&settings.appearance.own.mods));
        let look = Look::new(&worn.look, options.private);

        let mut attributes = Window::default_attributes()
            .with_title("Odin")
            .with_window_icon(window_icon())
            .with_inner_size(LogicalSize::new(1280.0, 820.0))
            .with_min_inner_size(LogicalSize::new(480.0, 360.0))
            .with_class_name("OdinBrowserWindow")
            .with_visible(false);
        if options.test {
            let main = event_loop.primary_monitor();
            let other = event_loop.available_monitors().find(|monitor| Some(monitor) != main.as_ref());
            attributes = attributes.with_active(false).with_skip_taskbar(true);
            if let Some(other) = other {
                attributes = attributes.with_position(other.position());
            }
        }
        let window = Rc::new(event_loop.create_window(attributes).expect("the window opens"));
        if options.test {
            let _ = window.set_cursor_hittest(false);
            system::make_invisible(&window);
        }
        let window_context = Rc::new(
            WindowRenderingContext::new(
                event_loop.display_handle().expect("the display has a handle"),
                window.window_handle().expect("the window has a handle"),
                window.inner_size(),
            )
            .expect("the graphics card can draw the window"),
        );
        window_context.make_current().expect("the window can be drawn to");
        let page_context = Rc::new(window_context.offscreen_context(window.inner_size()));
        let mut egui = EguiGlow::new(event_loop, page_context.glow_gl_api(), None, None, true);
        egui.egui_winit.init_accesskit(event_loop, &window, proxy.clone());
        let repaint = proxy.clone();
        egui.egui_ctx.set_request_repaint_callback(move |info| {
            let _ = repaint.send_event(UserEvent::Repaint(info.delay));
        });
        if options.test {
            egui.egui_winit.egui_input_mut().focused = true;
        }
        egui.egui_ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let logo = mark(&egui.egui_ctx, "logo", include_bytes!("../assets/logo.png"));
        let marks = mark(&egui.egui_ctx, "mark-small", include_bytes!("../assets/mark-small.png"))
            .zip(mark(&egui.egui_ctx, "mark-large", include_bytes!("../assets/mark-large.png")));

        if !options.private {
            crate::saved::first_sweep(&options.profile, &settings, &store);
        }
        let mut preferences = preferences(options.private);
        let limits = crate::limits::before_start(&settings, &mut preferences, options.test);
        let servo = ServoBuilder::default()
            .opts(Opts {
                multiprocess: !options.test || std::env::var_os("ODIN_ONE_PROCESS").is_none(),
                hard_fail: false,
                config_dir: (!options.private).then(|| options.profile.join("gungnir")),
                temporary_storage: false,
                ..Opts::default()
            })
            .preferences(preferences)
            .event_loop_waker(Box::new(Waker(proxy.clone())))
            .build();
        servo.set_delegate(Rc::new(Guard));

        let mut browser = Self {
            window,
            window_context,
            page_context,
            egui: Some(egui),
            delegate: Rc::new(Delegate::default()),
            tabs: Vec::new(),
            active: 0,
            closed: Vec::new(),
            store,
            kept: saved,
            settings,
            worn,
            shelf,
            look,
            workspaces: Workspaces::default(),
            aside: None,
            aside_area: Rect::NOTHING,
            in_aside: false,
            spaces: crate::spaces::Spaces::default(),
            find: crate::find::Find::default(),
            covered: Vec::new(),
            fonts: Fonts::default(),
            logo,
            marks,
            private: options.private,
            test: options.test,
            profile: options.profile,
            next_id: 0,
            page_area: Rect::NOTHING,
            page_focus: false,
            pointer: Pos2::ZERO,
            pointer_over: None,
            pressed: Vec::new(),
            last_press: None,
            keys_in_page: Vec::new(),
            held: Modifiers::empty(),
            window_focus: true,
            away: None,
            opened: false,
            hold: None,
            ravens: Arc::new(Mutex::new(Ravens::new())),
            dial_editor: None,
            field: None,
            ime: false,
            composing: false,
            picker: None,
            test_files: None,
            address: String::new(),
            editing_address: false,
            focus_address: false,
            suggestions: Vec::new(),
            chosen: 0,
            search: String::new(),
            listings: HashMap::new(),
            settings_part: crate::prefs::Part::default(),
            tiles: Vec::new(),
            features: Features { limits, ..Features::default() },
            answers: HashMap::new(),
            next_question: 1,
            bookmarked: false,
            control: None,
            hint: None,
            control_at: 0,
            control_of: 0,
            status: None,
            trouble,
            notice_until: None,
            window_full: false,
            page_full: None,
            actions: Vec::new(),
            wake_at: None,
            shot: None,
            frames: 0,
            chromium: None,
            chromium_runs: 0,
            chromium_idle: None,
            chromium_over: None,
            titles: HashMap::new(),
            session_due: None,
            pictures: Pictures::default(),
            shown_pictures: Vec::new(),
            toast: None,
            quit: false,
            proxy,
            servo,
        };
        browser.dress();
        browser.start_shield();
        browser.clean_leftovers();
        browser.restore(&options.urls);
        browser.start_features();
        if browser.tab().page == Page::Start && browser.worn.look.wallpaper == Wallpaper::Eye {
            browser.ravens.lock().expect("the mark is whole").prepare();
        }
        browser.redraw();
        browser.window.set_visible(true);
        browser
    }

    pub fn dress(&mut self) {
        self.worn = self.settings.appearance.worn(&self.shelf.switched_on(&self.settings.appearance.own.mods));
        self.look = Look::new(&self.worn.look, self.private);
        self.delegate.choices.replace(self.settings.engines.clone());
        odin_lang::set_language(system_language(&self.settings.language));
        if let Some(egui) = &self.egui {
            self.look.apply(&egui.egui_ctx);
            self.fonts.wear(self.worn.look.font, self.look.shape.font_size);
            self.fonts.for_language(&egui.egui_ctx, odin_lang::language());
        }
        let base = self.look.base;
        self.window.set_title_background_color(Some(Color::from_rgb(base.r(), base.g(), base.b())));
        let own = if self.look.dark { winit::window::Theme::Dark } else { winit::window::Theme::Light };
        self.window.set_theme((!self.worn.look.follow_system).then_some(own));
    }

    pub fn restore(&mut self, urls: &[String]) {
        let session: Session = self
            .store
            .setting("session")
            .ok()
            .flatten()
            .map(|text| crate::settings::read(&text))
            .unwrap_or_default();
        self.features.saved.previous = session.clone();
        let mut active = session.active;
        self.workspaces = session.workspaces;
        if self.settings.restore {
            self.closed = session.closed;
            for (index, saved) in session.tabs.into_iter().enumerate() {
                if Page::from_address(&saved.url).is_none() && address::openable(&saved.url).is_none() {
                    active -= usize::from(index < session.active);
                    continue;
                }
                let tab = self.from_saved(saved);
                self.tabs.push(tab);
            }
        }
        let clean = urls.iter().any(|url| url == CLEAN);
        let urls: Vec<&String> = urls.iter().filter(|url| *url != CLEAN).collect();
        for url in &urls {
            let tab = self.blank(Page::Start);
            self.tabs.push(tab);
            self.active = self.tabs.len() - 1;
            self.go(url);
        }
        let current = self.workspaces.current();
        if urls.is_empty() && self.tabs.get(active).is_none_or(|tab| tab.workspace != current) {
            active = self.tabs.len();
            let tab = self.blank(Page::Start);
            self.tabs.push(tab);
        }
        self.select(if urls.is_empty() { active } else { self.tabs.len() - 1 });
        if clean {
            self.show_quick_cleaning();
        }
    }

    pub fn from_saved(&mut self, saved: SavedTab) -> Tab {
        let page = Page::from_address(&saved.url).unwrap_or(Page::Web);
        let mut tab = self.blank(page);
        if page == Page::Web {
            tab.icon = self.site_icon(&saved.url);
            tab.url = saved.url;
            tab.title = saved.title;
            tab.behind = saved.behind;
            tab.ahead = saved.ahead;
        }
        tab.workspace = self.workspaces.known_or_current(saved.workspace);
        tab.pinned = saved.pinned;
        tab.muted = saved.muted;
        tab
    }

    pub fn save_session_soon(&mut self) {
        if self.session_due.is_none() {
            let at = Instant::now() + SESSION_RESTS;
            self.session_due = Some(at);
            self.wake_by(at);
        }
    }

    pub fn check_session(&mut self) {
        match self.session_due {
            Some(at) if at > Instant::now() => self.wake_by(at),
            Some(_) => self.save_session(),
            None => {}
        }
    }

    pub fn save_session(&mut self) {
        self.session_due = None;
        for (url, title) in self.titles.drain() {
            let _ = self.store.set_title(&url, &title);
        }
        if self.private {
            return;
        }
        if self.features.saved.settings_unwritten {
            self.save_settings();
        }
        let remembers = self.remembers();
        let saved = |tab: SavedTab| if remembers { tab } else { SavedTab { behind: Vec::new(), ahead: Vec::new(), ..tab } };
        let kept: Vec<(usize, &Tab)> = self.tabs.iter().enumerate().filter(|(_, tab)| tab.page != Page::Start && !tab.is_aside()).collect();
        let session = Session {
            active: kept.iter().position(|(index, _)| *index == self.active).unwrap_or(kept.len()),
            tabs: kept.iter().map(|(_, tab)| saved(tab.saved())).collect(),
            workspaces: self.workspaces.clone(),
            time: odin_keep::now(),
            closed: if remembers { self.closed.clone() } else { Vec::new() },
        };
        self.write("session", &session);
    }

    pub fn blank(&mut self, page: Page) -> Tab {
        self.next_id += 1;
        Tab {
            id: self.next_id,
            view: None,
            page,
            url: String::new(),
            title: String::new(),
            icon: None,
            loading: false,
            broken: None,
            zoom: 1.0,
            going: None,
            committed: false,
            named: false,
            stopped: false,
            rename: None,
            place: 0,
            touched: None,
            arrived: false,
            behind: Vec::new(),
            ahead: Vec::new(),
            trail: Trail::default(),
            media: false,
            workspace: self.workspaces.current(),
            pinned: false,
            muted: false,
            audible: false,
            used: Instant::now(),
            opened: Instant::now(),
            context: None,
            panel: None,
            upgraded: None,
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub fn view(&self) -> Option<&Web> {
        self.view_of(self.active)
    }

    pub fn view_of(&self, index: usize) -> Option<&Web> {
        self.tabs.get(index).filter(|tab| tab.page == Page::Web && tab.broken.is_none())?.view.as_ref()
    }

    pub fn place(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn is_shown(&self, index: usize) -> bool {
        index == self.active || Some(index) == self.aside_tab() || self.is_popped(index)
    }

    pub fn front(&self) -> usize {
        self.aside_tab().filter(|_| self.in_aside).unwrap_or(self.active)
    }

    pub fn front_view(&self) -> Option<&Web> {
        self.view_of(self.front()).filter(|_| !self.is_popped(self.front()))
    }

    pub fn area_of(&self, index: usize) -> Rect {
        self.popped_area(index).unwrap_or_else(|| self.main_area(index))
    }

    pub fn main_area(&self, index: usize) -> Rect {
        if self.tabs.get(index).is_some_and(Tab::is_aside) { self.aside_area } else { self.page_area }
    }

    pub fn control_area(&self) -> Rect {
        self.place(self.control_of).map_or(self.page_area, |index| self.area_of(index))
    }

    pub fn context_of(&mut self, index: usize) -> Rc<OffscreenRenderingContext> {
        if !self.tabs[index].is_aside() && !self.is_popped(index) && self.tabs[index].context.is_none() {
            return self.page_context.clone();
        }
        let size = self.size_of(index);
        let window = self.window_context.clone();
        self.tabs[index].context.get_or_insert_with(|| Rc::new(window.offscreen_context(size))).clone()
    }

    pub fn size_of(&self, index: usize) -> PhysicalSize<u32> {
        let scale = self.scale_of(index);
        let area = self.area_of(index);
        let size = if area.is_positive() { area.size() * scale } else { vec2(800.0, 600.0) };
        PhysicalSize::new(size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32)
    }

    pub fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    pub fn scale_of(&self, index: usize) -> f32 {
        self.popped_scale(index).unwrap_or_else(|| self.scale())
    }

    pub fn open_view(&mut self, index: usize, url: Url, visit: bool) {
        let url = self.ask_securely(index, url);
        self.tabs[index].zoom = self.settings.zoom_of(url.as_str(), self.tabs[index].zoom);
        if self.engine_for(&url) == Engine::Chromium {
            self.open_chromium(index, url, visit);
            return;
        }
        let context = self.context_of(index);
        let view = WebViewBuilder::new(&self.servo, context)
            .delegate(self.delegate.clone())
            .user_content_manager(self.page_scripts())
            .hidpi_scale_factor(Scale::new(self.scale_of(index)))
            .url(url.clone())
            .build();
        self.delegate.trust_file(view.id(), &url);
        view.set_page_zoom(self.tabs[index].zoom);
        let tab = &mut self.tabs[index];
        tab.view = Some(Web::Gungnir(view));
        tab.loading = true;
        tab.broken = None;
        tab.media = false;
        tab.committed = false;
        tab.stopped = false;
        tab.place = 0;
        self.await_load(index, Load::new(url, visit));
        if !self.is_shown(index) {
            self.hide(index);
        }
    }

    pub fn await_load(&mut self, index: usize, load: Load) {
        if let Some(at) = load.begin_by {
            self.wake_by(at);
        }
        self.tabs[index].going = Some(load);
    }

    pub fn refresh_lists(&mut self) {
        self.listings.values_mut().for_each(|listing| listing.list = None);
    }

    pub fn wake_by(&mut self, at: Instant) {
        self.wake_at = Some(self.wake_at.map_or(at, |other| other.min(at)));
    }

    pub fn check_loads(&mut self) {
        for index in 0..self.tabs.len() {
            let tab = &mut self.tabs[index];
            let (Some(load), Some(view)) = (&mut tab.going, tab.view.as_ref().and_then(Web::gungnir)) else {
                continue;
            };
            let (Some(at), Ok(url)) = (load.begin_by, Url::parse(&load.url)) else {
                continue;
            };
            if !tab.committed || self.delegate.load_begun(view.id(), &url) {
                load.begin_by = None;
            } else if at > Instant::now() {
                self.wake_by(at);
            } else {
                let visit = load.visit;
                tab.leave_behind();
                self.start_over(index, url, visit);
            }
        }
    }

    pub fn start_over(&mut self, index: usize, url: Url, visit: bool) {
        self.forget_view(index);
        let tab = &mut self.tabs[index];
        tab.url.clear();
        tab.title.clear();
        tab.icon = None;
        self.open_view(index, url, visit);
        if self.is_shown(index) {
            self.control = None;
            self.field = None;
            self.hint = None;
            self.status = None;
            let (size, scale) = (self.size_of(index), self.scale_of(index));
            if let Some(view) = self.view_of(index) {
                view.resize(size, scale);
                view.show();
                view.set_focused(self.page_focus && self.window_focus && index == self.front());
            }
            self.show_address();
        }
        self.window.request_redraw();
    }

    pub fn wake(&mut self, index: usize) {
        let tab = &self.tabs[index];
        if tab.page == Page::Web
            && tab.view.is_none()
            && let Some(url) = address::openable(&tab.saved().url)
        {
            self.open_view(index, url, false);
        }
    }

    pub fn hide(&self, index: usize) {
        if let Some(view) = &self.tabs[index].view {
            view.hide();
            view.set_focused(false);
        }
    }

    pub fn select(&mut self, index: usize) {
        let index = index.min(self.tabs.len() - 1);
        self.release_buttons();
        if self.page_full.is_some_and(|id| self.tabs[index].view.as_ref().is_none_or(|view| view.id() != id)) {
            self.leave_page_fullscreen();
        }
        if self.tabs[index].is_aside() {
            return;
        }
        if let Some(left) = self.tabs.get_mut(self.active) {
            left.used = Instant::now();
        }
        self.active = index;
        self.in_aside = false;
        self.workspaces.tab_shown(&self.tabs[index]);
        for other in 0..self.tabs.len() {
            if !self.is_shown(other) {
                self.hide(other);
            }
        }
        self.lay_login_aside();
        self.control = None;
        self.hint = None;
        self.status = None;
        self.field = None;
        self.keys_in_page.clear();
        self.search.clear();
        self.listings.clear();
        if self.tab().broken.is_none() {
            self.wake(index);
        }
        self.tab_mut().used = Instant::now();
        self.plan_rest(Instant::now());
        let (size, scale) = (self.size_of(index), self.scale_of(index));
        if let Some(view) = self.view() {
            view.resize(size, scale);
            view.show();
        }
        self.focus_page(self.tab().page == Page::Web);
        self.editing_address = false;
        self.focus_address = false;
        self.show_address();
        self.window.request_redraw();
    }

    pub fn focus_page(&mut self, focus: bool) {
        self.page_focus = focus && self.front_view().is_some() && !self.palette_shown();
        self.share_focus();
        if self.page_focus
            && let Some(egui) = &self.egui
        {
            egui.egui_ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
        }
    }

    pub fn type_into(&mut self, field: Id) {
        self.focus_page(false);
        if let Some(egui) = &self.egui {
            egui.egui_ctx.memory_mut(|memory| memory.request_focus(field));
        }
        self.window.request_redraw();
    }

    pub fn edit_address(&mut self) {
        self.focus_address = true;
        self.type_into(Id::new(ADDRESS));
    }

    pub fn share_focus(&self) {
        for index in [Some(self.active), self.aside_tab()].into_iter().flatten() {
            if let Some(view) = self.view_of(index).filter(|_| !self.is_popped(index)) {
                view.set_focused(self.page_focus && self.window_focus && index == self.front());
            }
        }
    }

    pub fn show_address(&mut self) {
        let tab = self.tab();
        let text = tab.address().to_owned();
        self.bookmarked = tab.page == Page::Web && self.marks().is_bookmarked(&tab.url).unwrap_or(false);
        if !self.editing_address {
            self.address = text;
        }
        let name = self.tab().name();
        self.window.set_title(&if self.private { format!("{name} - {} - Odin", t("Private")) } else { format!("{name} - Odin") });
    }

    pub fn go(&mut self, text: &str) {
        if let Some(page) = Page::from_address(text) {
            self.show_page(page);
            return;
        }
        if let Some(url) = address::resolve(text, &self.search_address()) {
            self.load(url);
        }
    }

    pub fn open(&mut self, text: &str) {
        match (Page::from_address(text), address::openable(text)) {
            (Some(page), _) => self.show_page(page),
            (None, Some(url)) => self.load(url),
            _ => {}
        }
    }

    pub fn load(&mut self, url: Url) {
        self.leave_page_fullscreen();
        self.load_in(self.active, url);
        self.select(self.active);
    }

    pub fn load_in(&mut self, index: usize, url: Url) {
        self.tabs[index].upgraded = None;
        let url = self.ask_securely(index, url);
        let engine = self.engine_for(&url);
        let tab = &mut self.tabs[index];
        let free = tab.going.is_none() && tab.broken.is_none();
        let kept = match &tab.view {
            Some(Web::Gungnir(view)) => free && engine == Engine::Gungnir && !self.delegate.is_moving(view.id()),
            Some(Web::Chromium(_)) => engine == Engine::Chromium,
            None => false,
        };
        match tab.view.as_ref().filter(|_| kept) {
            Some(view) => {
                if let Some(view) = view.gungnir() {
                    self.delegate.trust_file(view.id(), &url);
                    self.delegate.forget_load(view.id());
                }
                view.show();
                view.load(url.clone());
                tab.page = Page::Web;
                tab.ahead.clear();
                tab.loading = true;
                tab.stopped = false;
                tab.broken = None;
                let load = Load::new(url, true);
                let begin_by = load.begin_by.filter(|_| engine == Engine::Gungnir);
                self.await_load(index, Load { begin_by, ..load });
            }
            None => {
                tab.leave_behind();
                tab.page = Page::Web;
                self.start_over(index, url, true);
            }
        }
    }

    pub fn forget_view(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        (tab.behind, tab.ahead) = tab.around();
        tab.trail = Trail::default();
        tab.going = None;
        tab.loading = false;
        tab.committed = false;
        tab.audible = false;
        if let Some(view) = tab.view.take() {
            let id = view.id();
            if let WebId::Gungnir(id) = id {
                self.delegate.forget_view(id);
            }
            self.pressed.retain(|(pressed, _)| *pressed != id);
            if self.page_full == Some(id) {
                self.page_full = None;
                self.notice_until = None;
                self.apply_fullscreen();
            }
            self.let_view_go(index, view);
            self.rest_chromium();
        }
    }

    pub fn open_from_outside(&mut self, urls: &[String]) {
        for url in urls {
            if url == CLEAN {
                self.show_quick_cleaning();
            } else {
                self.new_tab(Some(url));
            }
        }
        self.come_forward();
    }

    pub fn come_forward(&self) {
        if !self.test {
            self.window.set_minimized(false);
            self.window.focus_window();
        }
    }

    pub fn marks(&self) -> &Store {
        self.kept.as_ref().unwrap_or(&self.store)
    }

    pub fn stop(&mut self) {
        let index = self.active;
        if self.tab().committed {
            let mut moving = self.tab().going.is_some();
            if let Some(view) = self.view() {
                view.stop();
                moving |= view.gungnir().is_some_and(|view| self.delegate.is_moving(view.id()));
            }
            let tab = self.tab_mut();
            tab.stopped = moving && !tab.on_chromium();
            tab.going = None;
            tab.loading = false;
            self.show_address();
        } else if self.tab().view.is_some() {
            self.forget_view(index);
            if self.tab().url.is_empty() {
                self.tab_mut().page = Page::Start;
            }
            self.release_buttons();
            self.focus_page(false);
            self.show_address();
        }
    }

    pub fn show_page(&mut self, page: Page) {
        let index = self.active;
        let kept = matches!(self.tab().page, Page::Start) || self.tab().page == page;
        if kept || page == Page::Start {
            self.forget_view(index);
            let tab = self.tab_mut();
            tab.page = page;
            tab.arrived = false;
            tab.url.clear();
            tab.title.clear();
            tab.icon = None;
            tab.broken = None;
            tab.behind.clear();
            tab.ahead.clear();
            self.select(index);
        } else if let Some(open) = self.open_page(page) {
            self.select(open);
        } else {
            let tab = self.blank(page);
            let place = self.place_beside(index);
            self.tabs.insert(place, tab);
            self.select(place);
        }
        self.save_session();
    }

    pub fn open_page(&self, page: Page) -> Option<usize> {
        let here = self.workspaces.current();
        let open = |tab: &Tab| tab.page == page && !tab.is_aside();
        self.tabs.iter().position(|tab| open(tab) && tab.workspace == here).or_else(|| self.tabs.iter().position(open))
    }

    pub fn place_beside(&self, index: usize) -> usize {
        let pinned = self.tabs.iter().take_while(|tab| tab.pinned).count();
        (index + 1).max(pinned)
    }

    pub fn new_tab(&mut self, text: Option<&str>) {
        let tab = self.blank(Page::Start);
        self.tabs.push(tab);
        self.select(self.tabs.len() - 1);
        match text {
            Some(text) => self.go(text),
            None => self.edit_address(),
        }
    }

    pub fn close(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = &self.tabs[index];
        if tab.is_aside() {
            self.forget_aside(index);
            return;
        }
        if tab.page == Page::Web {
            self.closed.push(tab.saved());
            if self.closed.len() > KEPT_CLOSED {
                self.closed.remove(0);
            }
        }
        let next = odin_keep::after_closing(&self.tabs, tab.id).filter(|_| index == self.active);
        let active = self.tab().id;
        self.forget_view(index);
        self.tabs.remove(index);
        match next {
            Some(next) => {
                self.active = 0;
                self.follow(next);
            }
            None => self.active = self.place(active).unwrap_or(0),
        }
        self.save_session();
        self.window.request_redraw();
    }

    pub fn follow(&mut self, next: odin_keep::Next) {
        let index = match next {
            odin_keep::Next::Tab(id) => self.place(id),
            odin_keep::Next::NewTab(_) => None,
        };
        let index = index.unwrap_or_else(|| {
            let mut tab = self.blank(Page::Start);
            if let odin_keep::Next::NewTab(workspace) = next {
                tab.workspace = workspace;
            }
            self.tabs.push(tab);
            self.tabs.len() - 1
        });
        self.select(index);
    }

    pub fn run_key(&mut self, action: keys::Action) {
        let next = match action {
            keys::Action::Run(command) => {
                self.run(command);
                return;
            }
            keys::Action::Tab(index) => odin_keep::nth(&self.tabs, self.workspaces.current(), index + 1),
            keys::Action::LastTab => odin_keep::nth(&self.tabs, self.workspaces.current(), 9),
            keys::Action::Workspace(index) => {
                if let Some(id) = self.workspaces.list().get(index).map(|workspace| workspace.id) {
                    self.go_to_workspace(id);
                }
                return;
            }
        };
        if let Some(index) = next.and_then(|id| self.place(id)) {
            self.select(index);
        }
    }

    pub fn run(&mut self, command: Command) {
        match command {
            Command::NewTab => {
                self.leave_fullscreen();
                self.new_tab(None);
            }
            Command::NewWindow => {
                self.leave_fullscreen();
                self.new_tab(None);
                self.tell_user(t("Odin has one window for now, so this is a new tab.").to_owned());
            }
            Command::PrivateWindow => {
                if let Ok(program) = std::env::current_exe() {
                    let mut other = Process::new(program);
                    other.arg("--private").env("ODIN_PROFILE", &self.profile);
                    let _ = system::start_apart(other);
                }
            }
            Command::CloseTab => self.ask_to_close(self.active),
            Command::ReopenTab => {
                if let Some(saved) = self.closed.pop() {
                    let active = self.tab().id;
                    let tab = self.from_saved(saved);
                    self.tabs.push(tab);
                    odin_keep::pinned_first(&mut self.tabs);
                    self.active = self.place(active).unwrap_or(0);
                    let id = self.next_id;
                    if let Some(index) = self.place(id) {
                        self.select(index);
                    }
                    self.save_session();
                }
            }
            Command::NextTab | Command::PreviousTab => {
                let by = if command == Command::NextTab { 1 } else { -1 };
                if let Some(index) = odin_keep::step(&self.tabs, self.workspaces.current(), self.tab().id, by).and_then(|id| self.place(id)) {
                    self.select(index);
                }
            }
            Command::Address => {
                self.leave_fullscreen();
                self.edit_address();
            }
            Command::Back => {
                match self.tab().view.as_ref().filter(|view| view.can_go_back()) {
                    Some(view) => view.go_back(),
                    None => self.step(true),
                }
            }
            Command::Forward => {
                match self.tab().view.as_ref().filter(|view| view.can_go_forward()) {
                    Some(view) => view.go_forward(),
                    None => self.step(false),
                }
            }
            Command::Reload | Command::HardReload => {
                if let Some(view) = self.view() {
                    view.reload(command == Command::HardReload);
                } else if self.tab().page == Page::Web {
                    self.repair(self.active);
                }
            }
            Command::Home => self.show_page(Page::Start),
            Command::Bookmark => {
                let (url, title) = (self.tab().url.clone(), self.tab().name());
                if self.tab().page == Page::Web && !url.is_empty() {
                    let _ = if self.bookmarked { self.marks().remove_bookmark(&url) } else { self.marks().add_bookmark(&url, &title) };
                    self.refresh_lists();
                    self.show_address();
                }
            }
            Command::Bookmarks => self.show_page(Page::Bookmarks),
            Command::History => self.show_page(Page::History),
            Command::Downloads => self.show_page(Page::Downloads),
            Command::SavedTabs => self.show_page(Page::SavedTabs),
            Command::Crashes => self.show_page(Page::Crashes),
            Command::Control => self.show_page(Page::Control),
            Command::Cleaner => self.show_page(Page::Cleaner),
            Command::Player => self.toggle_aside(Aside::Own(Page::Player)),
            Command::Extensions => self.show_page(Page::Extensions),
            Command::Studio => self.show_page(Page::Studio),
            Command::Settings => self.show_page(Page::Settings),
            Command::ZoomIn => self.zoom(ZOOMS.iter().copied().find(|zoom| *zoom > self.tab().zoom + 0.001)),
            Command::ZoomOut => self.zoom(ZOOMS.iter().copied().rev().find(|zoom| *zoom < self.tab().zoom - 0.001)),
            Command::ZoomReset => self.zoom(Some(1.0)),
            Command::Fullscreen => {
                self.window_full = !self.full();
                self.leave_page_fullscreen();
                self.apply_fullscreen();
            }
            Command::Quit => self.ask_to_quit(),
            Command::Find => self.open_find(),
            other => self.run_more(other),
        }
        let stays = matches!(
            command,
            Command::Back
                | Command::Forward
                | Command::Reload
                | Command::HardReload
                | Command::Bookmark
                | Command::ZoomIn
                | Command::ZoomOut
                | Command::ZoomReset
                | Command::Fullscreen
        );
        if stays {
            self.return_to_page();
        }
        self.window.request_redraw();
    }

    pub fn edit(&self, action: Edit) {
        if let Some(view) = self.front_view() {
            view.edit(action);
        }
    }

    pub fn zoom(&mut self, zoom: Option<f32>) {
        let Some(zoom) = zoom else {
            return;
        };
        self.zoom_tab(self.active, zoom);
        if let Some(site) = address::site(&self.tab().url).filter(|_| self.tab().page == Page::Web) {
            for index in 0..self.tabs.len() {
                if self.tabs[index].page == Page::Web && address::site(&self.tabs[index].url).as_ref() == Some(&site) {
                    self.zoom_tab(index, zoom);
                }
            }
            if zoom == 1.0 {
                self.settings.zooms.remove(&site);
            } else {
                self.settings.zooms.insert(site, zoom);
            }
            self.save_settings();
        }
    }

    fn zoom_tab(&mut self, index: usize, zoom: f32) {
        self.tabs[index].zoom = zoom;
        if let Some(view) = &self.tabs[index].view {
            view.set_zoom(zoom);
        }
    }

    pub fn zoom_arrived(&mut self, index: usize) {
        let zoom = self.settings.zoom_of(&self.tabs[index].url, self.tabs[index].zoom);
        if zoom != self.tabs[index].zoom || self.tabs[index].on_chromium() {
            self.zoom_tab(index, zoom);
        }
    }

    pub fn full(&self) -> bool {
        self.window_full || self.page_full.is_some()
    }

    pub fn apply_fullscreen(&mut self) {
        let full = self.full();
        if full {
            self.editing_address = false;
            self.focus_address = false;
            self.suggestions.clear();
            self.show_address();
        }
        if !self.test {
            self.window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
        }
        self.window.request_redraw();
    }

    pub fn leave_page_fullscreen(&mut self) {
        if let Some(id) = self.page_full.take() {
            self.notice_until = None;
            if let Some(view) = self.view_by_id(id) {
                view.exit_fullscreen();
            }
            self.apply_fullscreen();
        }
    }

    pub fn leave_fullscreen(&mut self) {
        if self.full() {
            self.window_full = false;
            self.leave_page_fullscreen();
            self.apply_fullscreen();
        }
    }

    pub fn view_by_id(&self, id: WebId) -> Option<&Web> {
        self.tabs.iter().filter_map(|tab| tab.view.as_ref()).find(|view| view.id() == id)
    }

    pub fn return_to_page(&mut self) {
        if !self.editing_address && !self.focus_address && self.control.is_none() && self.front_view().is_some() {
            self.focus_page(true);
        }
    }

    pub fn act(&mut self, action: Action) {
        match action {
            Action::Run(command) => self.run(command),
            Action::Do(job) => job(self),
            Action::Stop => {
                self.stop();
                self.return_to_page();
            }
            Action::Toggle(aside) => self.toggle_aside(aside),
            Action::CloseAside => self.close_aside(),
            Action::Go(text) => self.go(&text),
            Action::GoInNewTab(text) => self.new_tab(Some(&text)),
            Action::Open(url) => self.open(&url),
            Action::OpenInNewTab(url) => {
                self.new_tab(None);
                self.focus_address = false;
                self.open(&url);
            }
            Action::Select(index) => self.select(index),
            Action::Close(index) => self.ask_to_close(index),
            Action::MoveBefore(id, before) => {
                let active = self.tab().id;
                odin_keep::move_before(&mut self.tabs, id, before);
                self.active = self.place(active).unwrap_or(0);
                self.save_session();
            }
            Action::Forget(url) => {
                let _ = self.store.forget(&url);
                self.refresh_lists();
            }
            Action::ClearHistory => {
                let _ = self.store.clear_history();
                self.history_cleared();
                self.refresh_lists();
            }
            Action::RemoveBookmark(url) => {
                let _ = self.marks().remove_bookmark(&url);
                self.refresh_lists();
                self.show_address();
            }
            Action::Change(settings) => {
                let before = std::mem::replace(&mut self.settings, settings);
                self.save_settings();
                self.dress();
                self.features_changed();
                self.look_changed(&before);
                self.hear_change(&before);
                self.show_address();
            }
            Action::ChoosePicture => self.choose_picture(odin_mods::Place::Wallpaper),
            Action::ControlDone => {
                self.control = None;
                self.return_to_page();
            }
            Action::SpotChoice(choice) => self.spot_chosen(choice),
            Action::UseEngine(engine) => self.use_engine(engine),
        }
        self.window.request_redraw();
    }

    pub fn spin(&mut self) {
        self.servo.spin_event_loop();
        for (id, event) in self.delegate.take() {
            self.on_page_event(id, event);
        }
        for index in 0..self.tabs.len() {
            if !self.tabs[index].loading
                && self.tabs[index].going.is_none()
                && let Some(rename) = self.tabs[index].rename.take()
            {
                self.take_title(index, rename);
            }
        }
    }

    pub fn on_page_event(&mut self, id: WebViewId, event: PageEvent) {
        let Some(index) = self.tabs.iter().position(|tab| tab.view.as_ref().is_some_and(|view| view.id() == WebId::Gungnir(id))) else {
            return;
        };
        self.page_speaks(index);
        let shown = self.is_shown(index);
        match event {
            PageEvent::Address { url, place, arrived, trail } => {
                self.tabs[index].follow_trail(trail, place);
                self.address_changed(index, url, place, arrived);
            }
            PageEvent::Title(title) => {
                let mut title = title.unwrap_or_default();
                if self.is_engine_error(index, &title, true) {
                    title.clear();
                }
                let tab = &mut self.tabs[index];
                tab.named = !title.is_empty();
                tab.title = title;
                tab.rename = tab.rename.max(Some(Rename::IfNamed));
                if shown {
                    self.show_address();
                }
                self.save_session_soon();
            }
            PageEvent::Load(status) => {
                if status == LoadStatus::Started {
                    self.asks_started(index);
                }
                let tab = &mut self.tabs[index];
                tab.loading = !matches!(status, LoadStatus::Complete | LoadStatus::Stopped);
                if !tab.loading {
                    tab.rename = Some(Rename::Always);
                    if let Some(view) = tab.view.as_ref().and_then(Web::gungnir) {
                        self.delegate.look_for_media(view);
                    }
                    if status == LoadStatus::Complete {
                        self.page_loaded(index);
                    }
                }
                if shown {
                    self.show_address();
                }
            }
            PageEvent::Icon => self.take_icon(index),
            PageEvent::Frame if !shown || self.is_popped(index) => return,
            PageEvent::Frame if self.holds_frame() => return,
            PageEvent::Frame => {}
            PageEvent::Cursor => {
                self.set_cursor();
                return;
            }
            PageEvent::Status(status) if shown && !self.is_popped(index) => self.status = status.filter(|text| !text.is_empty()),
            PageEvent::Status(_) => {}
            PageEvent::Media(found) => self.tabs[index].media = found,
            PageEvent::Reroute(url) => {
                self.tabs[index].leave_behind();
                self.start_over(index, url, true);
            }
            PageEvent::Better(url) => self.load_better(index, url),
            PageEvent::File { url, from, whole } => self.file_met(index, url, from, whole),
            PageEvent::Save => self.save_wanted(index),
            PageEvent::Outside(url) => self.page_opens_outside(index, url),
            PageEvent::Sent => {
                self.page_sends(index);
                return;
            }
            PageEvent::Shielded(event) => {
                self.shielded(index, event);
                return;
            }
            PageEvent::Login(request) => {
                let site = request.url().host_str().unwrap_or_default().to_owned();
                self.ask_login(index, Control::login(site, String::new(), request.for_proxy(), crate::fallback::Gate::Gungnir(request)));
            }
            PageEvent::Permission(request) => self.ask_gungnir(index, request),
            PageEvent::Closed => self.close(index),
            PageEvent::Crashed(reason) => {
                self.tabs[index].url = self.tabs[index].saved().url;
                self.forget_view(index);
                self.broke(index, Broken::Crash(reason));
            }
            PageEvent::New(request) => {
                let clicked = self.tabs[index].touched.take().is_some_and(|at| at.elapsed() < CLICK_COUNTS_FOR && self.was_on_this_page(index, at));
                if !clicked && self.settings.block_popups {
                    self.catch_window(index, request);
                    return;
                }
                let view = request
                    .builder(self.page_context.clone())
                    .delegate(self.delegate.clone())
                    .user_content_manager(self.page_scripts())
                    .hidpi_scale_factor(Scale::new(self.scale()))
                    .build();
                if self.tabs[index].url.starts_with("file:") {
                    self.delegate.opened_by_file(view.id());
                }
                let mut tab = self.blank(Page::Web);
                tab.url = view.url().map(String::from).unwrap_or_else(|| "about:blank".into());
                tab.view = Some(Web::Gungnir(view));
                tab.committed = true;
                self.put_beside(index, tab, true);
            }
            PageEvent::Control(control) if shown => match control {
                EmbedderControl::InputMethod(input) => {
                    if index == self.front() {
                        self.field = Some((input.id(), input.position()));
                    }
                }
                EmbedderControl::ContextMenu(menu) => self.open_menu(index, menu),
                EmbedderControl::Tooltip(tooltip) => self.hint = Some((Some(tooltip.id), tooltip.text)),
                EmbedderControl::FilePicker(picker) => {
                    let kinds = picker.filter_patterns().iter().map(|kind| kind.0.trim_start_matches('.').to_owned()).collect();
                    let pick = match (picker.select_directory(), picker.allow_select_multiple()) {
                        (true, _) => Pick::Folder,
                        (false, true) => Pick::Many,
                        (false, false) => Pick::One,
                    };
                    self.choose_files(Picker::Gungnir(picker), pick, String::new(), kinds);
                }
                EmbedderControl::SimpleDialog(_) if !self.may_speak(index) => {}
                other => {
                    let keeps_focus =
                        matches!(other, EmbedderControl::SelectElement(_) | EmbedderControl::ColorPicker(_));
                    if !keeps_focus {
                        self.focus_page(false);
                    }
                    self.control = Some(Control::Gungnir(other));
                    self.control_at = self.frames;
                    self.control_of = self.tabs[index].id;
                }
            },
            PageEvent::Control(_) => {}
            PageEvent::HideControl(id) => {
                if matches!(&self.control, Some(Control::Gungnir(control)) if control.id() == id) {
                    let list = matches!(self.control.take(), Some(Control::Gungnir(EmbedderControl::SelectElement(_))));
                    self.return_to_page();
                    if list {
                        self.open_list_again();
                    }
                }
                if self.field.as_ref().is_some_and(|(field, _)| *field == id) {
                    self.field = None;
                }
                if self.hint.as_ref().is_some_and(|(hint, _)| *hint == Some(id)) {
                    self.hint = None;
                }
            }
            PageEvent::Fullscreen(on) if self.is_popped(index) => self.fill_screen(index, on),
            PageEvent::Fullscreen(true) if index == self.active => {
                self.page_full = Some(WebId::Gungnir(id));
                self.notice_until = Some(Instant::now() + NOTICE_LASTS);
                self.apply_fullscreen();
            }
            PageEvent::Fullscreen(true) => {
                if let Some(view) = &self.tabs[index].view {
                    view.exit_fullscreen();
                }
            }
            PageEvent::Fullscreen(false) => {
                if self.page_full == Some(WebId::Gungnir(id)) {
                    self.page_full = None;
                    self.notice_until = None;
                    self.apply_fullscreen();
                }
            }
        }
        self.sync_ime(false);
        self.window.request_redraw();
    }

    pub fn address_changed(&mut self, index: usize, url: Url, place: usize, arrived: bool) {
        let text = String::from(address::without_password(url.clone()));
        let tab = &mut self.tabs[index];
        if arrived
            && std::mem::take(&mut tab.stopped)
            && place > tab.place
            && let Some(view) = tab.view.as_ref().and_then(Web::gungnir)
        {
            view.go_back(place - tab.place);
            return;
        }
        tab.place = place;
        if arrived != tab.loading
            && let Some(view) = tab.view.as_ref().and_then(Web::gungnir)
        {
            self.delegate.ask_if_ready(view);
        }
        let mut again = None;
        let asked = tab.going.take();
        let new = tab.url != text;
        let web = matches!(url.scheme(), "http" | "https");
        let visit = web && self.settings.remember_history && asked.as_ref().map_or(new, |load| load.visit || tab.committed && new);
        if new {
            if !tab.named {
                tab.title.clear();
            }
            if address::site(&tab.url) != address::site(&text) {
                tab.icon = None;
            }
        }
        tab.url = text;
        tab.committed = true;
        if let (Some(load), Some(view)) = (asked, tab.view.as_ref().and_then(Web::gungnir))
            && load.url != tab.url
            && !load.again
            && let Ok(url) = Url::parse(&load.url)
            && !self.delegate.load_begun(view.id(), &url)
        {
            view.load(url.clone());
            again = Some(Load { again: true, by_page: load.by_page, ..Load::new(url, load.visit) });
        }
        tab.rename = tab.rename.max(Some(Rename::IfNamed));
        if let Some(load) = again {
            self.await_load(index, load);
        }
        if visit {
            let _ = self.store.visit(&self.tabs[index].url);
        }
        self.arrived_at(index);
        if arrived {
            self.page_begun(index);
        }
        if index == self.active {
            self.show_address();
        }
        self.save_session();
    }

    pub fn take_title(&mut self, index: usize, rename: Rename) {
        let tab = &mut self.tabs[index];
        let Some(view) = tab.view.as_ref().and_then(Web::gungnir) else {
            return;
        };
        let title = view.page_title().unwrap_or_default();
        if self.is_engine_error(index, &title, false) {
            return;
        }
        let tab = &mut self.tabs[index];
        if !title.is_empty() || rename == Rename::Always {
            self.titles.insert(tab.url.clone(), title.clone());
            tab.title = title;
            self.save_session_soon();
            if index == self.active {
                self.show_address();
            }
        }
    }

    pub fn choose_files(&mut self, picker: Picker, pick: Pick, name: String, kinds: Vec<String>) {
        if let Some(paths) = self.test_files.take() {
            picker.choose(Some(paths));
            return;
        }
        if self.test || self.picker.is_some() {
            picker.choose(None);
            return;
        }
        let mut dialog = rfd::FileDialog::new().set_parent(&*self.window);
        if !kinds.is_empty() {
            dialog = dialog.add_filter(kinds.join(", "), &kinds).add_filter("*.*", &["*"]);
        }
        if !name.is_empty() {
            dialog = dialog.set_file_name(name);
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let chosen = match pick {
                Pick::Folder => dialog.pick_folder().map(|path| vec![path]),
                Pick::Many => dialog.pick_files(),
                Pick::One => dialog.pick_file().map(|path| vec![path]),
                Pick::Save => dialog.save_file().map(|path| vec![path]),
            };
            let _ = proxy.send_event(UserEvent::Files(chosen));
        });
        self.picker = Some(picker);
    }

    pub fn screen_rate(&self) -> f32 {
        self.window.current_monitor().and_then(|monitor| monitor.refresh_rate_millihertz()).map_or(60.0, |rate| rate as f32 / 1000.0)
    }

    pub fn files_chosen(&mut self, paths: Option<Vec<PathBuf>>) {
        if let Some(picker) = self.picker.take() {
            picker.choose(paths);
        }
    }

    pub fn on_access(&mut self, event: accesskit_winit::WindowEvent) {
        let Some(egui) = &mut self.egui else {
            return;
        };
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => egui.egui_ctx.enable_accesskit(),
            accesskit_winit::WindowEvent::ActionRequested(request) => egui.egui_winit.on_accesskit_action_request(request),
            accesskit_winit::WindowEvent::AccessibilityDeactivated => egui.egui_ctx.disable_accesskit(),
        }
        self.window.request_redraw();
    }

    pub fn sync_ime(&mut self, egui_let_go: bool) {
        let place = match self.front_view() {
            Some(Web::Chromium(page)) => page.typing_place(),
            _ => self.field.map(|(_, place)| place),
        };
        let Some(place) = place.filter(|_| self.page_focus && self.control.is_none()) else {
            if std::mem::take(&mut self.ime) && self.egui.as_ref().is_some_and(|egui| !egui.egui_winit.allow_ime()) {
                self.window.set_ime_allowed(false);
            }
            return;
        };
        if !self.ime || egui_let_go {
            self.ime = true;
            self.window.set_ime_allowed(true);
        }
        let corner = self.area_of(self.front()).min * self.scale();
        self.window.set_ime_cursor_area(
            PhysicalPosition::new(corner.x as i32 + place.min.x, corner.y as i32 + place.min.y),
            PhysicalSize::new(place.width().max(1) as u32, place.height().max(1) as u32),
        );
    }

    pub fn take_icon(&mut self, index: usize) {
        let Some(view) = self.tabs[index].view.as_ref().and_then(Web::gungnir) else {
            return;
        };
        let picture = view.favicon().and_then(|icon| {
            let size = [icon.width as usize, icon.height as usize];
            let bytes = icon.data().get(..size[0] * size[1] * 4)?;
            let mut pixels = bytes.to_vec();
            match icon.format {
                PixelFormat::RGBA8 => {}
                PixelFormat::BGRA8 => pixels.chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2)),
                _ => return None,
            }
            Some((size, pixels))
        });
        self.set_icon(index, picture);
    }

    pub fn set_cursor(&self) {
        self.set_small_cursors();
        if let Some(view) = self.pointer_over.and_then(|id| self.place(id)).and_then(|index| self.view_of(index)) {
            let cursor = view.cursor();
            self.window.set_cursor_visible(cursor.is_some());
            self.window.set_cursor(cursor.unwrap_or_default());
        }
    }

    pub fn page_under(&self, at: Pos2) -> Option<usize> {
        let egui = self.egui.as_ref()?;
        let free = self.control.is_none()
            && !self.covered.iter().any(|area| area.contains(at))
            && egui.egui_ctx.layer_id_at(at).is_none_or(|layer| layer.order == egui::Order::Background);
        let pages = [Some((self.active, self.page_area)), self.aside_tab().map(|index| (index, self.aside_area))];
        pages.into_iter().flatten().filter(|_| free).find(|(index, area)| area.contains(at) && self.view_of(*index).is_some() && !self.is_popped(*index)).map(|(index, _)| index)
    }

    pub fn page_point(&self, index: usize, at: Pos2) -> WebViewPoint {
        let point = (at - self.area_of(index).min) * self.scale_of(index);
        let size = self.size_of(index);
        let inside = |value: f32, length: u32| value.min(length as f32 - 1.0).max(0.0);
        WebViewPoint::Device(Point2D::new(inside(point.x, size.width), inside(point.y, size.height)))
    }

    pub fn tell(&self, index: usize, event: InputEvent) {
        if let Some(view) = self.view_of(index) {
            view.tell(event, self.held);
        }
    }

    pub fn tell_page(&self, event: InputEvent) {
        self.tell(self.front(), event);
    }

    pub fn holder(&self, id: WebId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.view.as_ref().is_some_and(|view| view.id() == id))
    }

    pub fn pointer_moved(&mut self, at: Pos2) {
        self.pointer = at;
        let held = self.pressed.first().filter(|_| self.control.is_none()).and_then(|(id, _)| self.holder(*id));
        let Some(index) = held.or_else(|| self.page_under(at)) else {
            self.pointer_left();
            return;
        };
        let id = self.tabs[index].id;
        if self.pointer_over.is_some_and(|other| other != id) {
            self.pointer_left();
        }
        self.tell(index, InputEvent::MouseMove(MouseMoveEvent::new(self.page_point(index, at))));
        if self.pointer_over != Some(id) {
            self.pointer_over = Some(id);
            self.set_cursor();
        }
    }

    pub fn pointer_left(&mut self) {
        if let Some(id) = self.pointer_over.take() {
            if let Some(index) = self.place(id) {
                self.tell(index, InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()));
            }
            self.window.set_cursor_visible(true);
            self.window.set_cursor(CursorIcon::Default);
        }
    }

    pub fn pointer_button(&mut self, button: MouseButton, pressed: bool) {
        if button == MouseButton::Back || button == MouseButton::Forward {
            if pressed {
                self.run(if button == MouseButton::Back { Command::Back } else { Command::Forward });
            }
            return;
        }
        let keys = self.held;
        let tell = |view: &Web, action, point| view.tell(InputEvent::MouseButton(MouseButtonEvent::new(action, button, point)), keys);
        if pressed {
            let under = self.page_under(self.pointer);
            self.hear_pointer(under, button == MouseButton::Primary);
            if self.control.is_none() {
                if let Some(index) = under {
                    self.in_aside = Some(index) == self.aside_tab();
                }
                self.focus_page(under.is_some());
            }
            if let Some(index) = under
                && let Some(view) = self.view_of(index)
            {
                let held = (view.id(), button);
                let point = self.page_point(index, self.pointer);
                tell(view, MouseButtonAction::Down, point);
                if !self.pressed.contains(&held) {
                    self.pressed.push(held);
                }
                self.last_press = (button == MouseButton::Primary).then(|| (held.0, point, Instant::now()));
                self.tabs[index].touched = Some(Instant::now());
                self.shield_touched(index);
            }
        } else if let Some(found) = self.pressed.iter().position(|(_, held)| *held == button) {
            let (id, _) = self.pressed.remove(found);
            if let Some(index) = self.holder(id)
                && let Some(view) = &self.tabs[index].view
            {
                tell(view, MouseButtonAction::Up, self.page_point(index, self.pointer));
            }
        }
    }

    pub fn open_list_again(&mut self) {
        let Some((id, point, at)) = self.last_press.take() else {
            return;
        };
        if at.elapsed() > LIST_CLOSES_ITSELF_WITHIN {
            return;
        }
        if let Some(view) = self.view_by_id(id) {
            let tell = |action| view.tell(InputEvent::MouseButton(MouseButtonEvent::new(action, MouseButton::Primary, point)), self.held);
            tell(MouseButtonAction::Down);
            if !self.pressed.contains(&(id, MouseButton::Primary)) {
                tell(MouseButtonAction::Up);
            }
        }
    }

    pub fn release_buttons(&mut self) {
        for (id, button) in std::mem::take(&mut self.pressed) {
            let Some(index) = self.holder(id) else {
                continue;
            };
            let area = self.area_of(index);
            let middle = area.center();
            let far = pos2(
                if self.pointer.x < middle.x { area.max.x } else { area.min.x },
                if self.pointer.y < middle.y { area.max.y } else { area.min.y },
            );
            let point = self.page_point(index, far);
            if let Some(view) = &self.tabs[index].view {
                view.tell(InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Up, button, point)), self.held);
            }
        }
    }

    pub fn wheel(&mut self, x: f64, y: f64) {
        let Some(index) = self.page_under(self.pointer) else {
            return;
        };
        if self.held.contains(Modifiers::CONTROL) {
            if y == 0.0 {
                return;
            }
            self.run(if y > 0.0 { Command::ZoomIn } else { Command::ZoomOut });
            return;
        }
        self.shield_touched(index);
        let delta = WheelDelta { x, y, z: 0.0, mode: WheelMode::DeltaPixel };
        self.tell(index, InputEvent::Wheel(WheelEvent::new(delta, self.page_point(index, self.pointer), self.held)));
    }

    fn finish_typing(&mut self) {
        let typed = |event: &egui::Event| {
            matches!(event, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(_) | egui::Event::Key { pressed: true, .. })
        };
        let waiting = self.egui.as_mut().is_some_and(|egui| egui.egui_winit.egui_input_mut().events.iter().any(typed));
        if waiting || !self.actions.is_empty() {
            self.redraw();
        }
    }

    pub fn key(&mut self, event: KeyboardEvent, code: Code, pressed: bool) -> bool {
        if pressed && keys::action(&self.settings.shortcuts, keys::meaning(code, &event.event.key), self.held).is_some() {
            self.finish_typing();
        }
        if event.event.key != Key::Named(NamedKey::Process) && self.palette_key(code, &event, pressed) {
            return true;
        }
        let to_page = self.page_focus && self.control.is_none();
        if pressed {
            self.hear_key(&event, to_page);
        }
        let composed = event.event.key == Key::Named(NamedKey::Process);
        let repeated = event.event.repeat;
        if pressed && !composed {
            let meant = keys::meaning(code, &event.event.key);
            if to_page && let Some(edit) = keys::edit(meant, self.held) {
                self.edit(edit);
                self.note_edit(self.front(), edit);
                return true;
            }
            if let Some(action) = keys::action(&self.settings.shortcuts, meant, self.held).filter(|_| !self.takes_keys()) {
                if !repeated || action.repeats() {
                    self.run_key(action);
                }
                return true;
            }
        }
        if pressed && !composed && code == Code::Escape && self.control.is_none() && !self.editing_address {
            if let Some(egui) = &self.egui
                && egui::Popup::is_any_open(&egui.egui_ctx)
            {
                egui::Popup::close_all(&egui.egui_ctx);
                self.window.request_redraw();
                return true;
            }
            if self.find.open {
                self.close_find();
                return true;
            }
            if self.full() {
                self.leave_fullscreen();
                return true;
            }
            if self.tab().going.is_some() {
                self.act(Action::Stop);
                return true;
            }
        }
        if pressed && to_page {
            if !self.keys_in_page.contains(&code) {
                self.keys_in_page.push(code);
            }
            let front = self.front();
            self.tabs[front].touched = Some(Instant::now());
            self.shield_touched(front);
            let writes = matches!(event.event.key, Key::Character(_)) && !self.held.intersects(Modifiers::CONTROL | Modifiers::META);
            self.tell_page(InputEvent::Keyboard(event));
            if writes {
                self.note_typing(front);
            }
            return true;
        }
        if !pressed && let Some(found) = self.keys_in_page.iter().position(|held| *held == code) {
            self.keys_in_page.remove(found);
            self.tell_page(InputEvent::Keyboard(event));
            return true;
        }
        if pressed && code == Code::Escape && !self.takes_keys() {
            self.actions.push(Action::Do(Box::new(|browser| browser.return_to_page())));
        }
        false
    }

    pub fn compose(&mut self, index: usize, ime: &Ime) {
        let composition = |state, data: &str| ImeEvent::Composition(CompositionEvent { state, data: data.to_owned() });
        let event = match ime {
            Ime::Enabled => composition(CompositionState::Start, ""),
            Ime::Preedit(text, _) => composition(CompositionState::Update, text),
            Ime::Commit(text) => {
                self.tell(index, InputEvent::Ime(composition(CompositionState::Update, text)));
                composition(CompositionState::End, text)
            }
            Ime::Disabled if self.composing => composition(CompositionState::End, ""),
            Ime::Disabled => return,
        };
        self.composing = matches!(ime, Ime::Enabled | Ime::Preedit(..));
        self.tell(index, InputEvent::Ime(event));
        if matches!(ime, Ime::Commit(_)) {
            self.note_typing(index);
        }
    }

    pub fn on_window_event(&mut self, event: WindowEvent) {
        match &event {
            WindowEvent::RedrawRequested => {
                self.redraw();
                return;
            }
            WindowEvent::CloseRequested => {
                self.ask_to_quit();
                return;
            }
            WindowEvent::ThemeChanged(_) if self.worn.look.follow_system => self.dress(),
            WindowEvent::Focused(_) if self.test => return,
            WindowEvent::Focused(focused) => {
                self.window_focus = *focused;
                self.away = (!*focused).then(Instant::now);
                self.share_focus();
                if !*focused {
                    self.stop_recording(false);
                    self.release_buttons();
                }
            }
            WindowEvent::ModifiersChanged(state) => self.held = keys::modifiers(state.state()),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if *is_synthetic && pressed {
                    return;
                }
                if self.key(keys::event(event, self.held), keys::code(event.physical_key), pressed) {
                    return;
                }
            }
            WindowEvent::Ime(ime) if self.page_focus => {
                self.compose(self.front(), ime);
                return;
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                self.window_context.resize(*size);
                self.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                for (_, tab) in self.tabs.iter().enumerate().filter(|(index, _)| !self.is_popped(*index)) {
                    let Some(view) = &tab.view else {
                        continue;
                    };
                    view.set_scale(*scale_factor as f32);
                }
            }
            _ => {}
        }
        if let Some(egui) = &mut self.egui
            && egui.on_window_event(&self.window, &event).repaint
        {
            self.window.request_redraw();
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.scale();
                self.pointer_moved(pos2(position.x as f32 / scale, position.y as f32 / scale));
            }
            WindowEvent::CursorLeft { .. } => self.pointer_left(),
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    WinitButton::Left => MouseButton::Primary,
                    WinitButton::Right => MouseButton::Secondary,
                    WinitButton::Middle => MouseButton::Auxiliary,
                    WinitButton::Back => MouseButton::Back,
                    WinitButton::Forward => MouseButton::Forward,
                    WinitButton::Other(other) => MouseButton::Other(other),
                };
                self.pointer_button(button, state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(x, y) => self.wheel(x as f64 * LINE, y as f64 * LINE),
                MouseScrollDelta::PixelDelta(by) => self.wheel(by.x, by.y),
            },
            _ => {}
        }
    }

    pub fn redraw(&mut self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let Some(mut egui) = self.egui.take() else {
            return;
        };
        self.measure_screen();
        let window = self.window.clone();
        self.take_picture(&mut egui);
        let typing = egui.egui_winit.allow_ime();
        egui.run(&window, |ui| self.draw(ui));
        let egui_let_go = typing && !egui.egui_winit.allow_ime();
        self.frames += 1;

        for index in [Some(self.active), self.aside_tab()].into_iter().flatten() {
            let context = self.tabs[index].context.as_ref().unwrap_or(&self.page_context);
            if let Some(view) = self.view_of(index).and_then(Web::gungnir).filter(|_| !self.is_popped(index)) {
                let _ = context.make_current();
                view.paint();
                context.present();
            }
        }
        self.window_context.prepare_for_rendering();
        let base = self.look.base;
        let window_size: [u32; 2] = self.window.inner_size().into();
        egui.painter.clear(window_size, egui::Rgba::from(base).to_array());
        egui.paint(&window);
        if let Some(path) = self.shot.take() {
            let picture = egui.painter.read_screen_rgba(window_size);
            let bytes: Vec<u8> = picture.pixels.iter().flat_map(|pixel| [pixel.r(), pixel.g(), pixel.b()]).collect();
            let saved = image::RgbImage::from_raw(window_size[0], window_size[1], bytes).map(|picture| picture.save(&path));
            remote::answer(&serde_json::json!({ "shot": matches!(saved, Some(Ok(()))) }));
        }
        self.rest_the_mark(egui.painter.gl());
        self.window_context.present();
        self.egui = Some(egui);
        for action in std::mem::take(&mut self.actions) {
            self.act(action);
        }
        self.hear_tabs();
        if self.editing_address && self.page_focus {
            self.focus_page(false);
        }
        self.sync_ime(egui_let_go);
    }

    pub fn rest_the_mark(&mut self, gl: &egui_glow::glow::Context) {
        let mut ravens = self.ravens.lock().expect("the mark is whole");
        if let Some(used) = ravens.unused_since() {
            if used.elapsed() > KEPT || self.away.is_some_and(|away| away.elapsed() > LINGER) {
                ravens.rest(gl);
            } else {
                drop(ravens);
                self.wake_by(used + KEPT + Duration::from_millis(100));
            }
        }
    }

    pub fn fit_page(&self) {
        for index in [Some(self.active), self.aside_tab()].into_iter().flatten() {
            let size = self.size_of(index);
            if let Some(view) = self.view_of(index).filter(|view| !view.fits(size)) {
                view.resize(size, self.scale_of(index));
            }
        }
    }

    pub fn measure_screen(&self) {
        let (Some(monitor), Some(work)) = (self.window.current_monitor(), system::work_area(&self.window)) else {
            return;
        };
        let corner = self.window.outer_position().unwrap_or_default();
        let outer = self.window.outer_size();
        let corner = DeviceIntPoint::new(corner.x, corner.y);
        let window = DeviceIntRect::from_origin_and_size(corner, DeviceIntSize::new(outer.width as i32, outer.height as i32));
        let size = DeviceIntSize::new(monitor.size().width as i32, monitor.size().height as i32);
        self.delegate.screen.set(Some((size, DeviceIntSize::new(work[2] - work[0], work[3] - work[1]), window)));
    }

    pub fn page_painter(&self, index: usize) -> Option<egui::PaintCallback> {
        self.view_of(index)?.gungnir()?;
        if self.hides_engine_error(index) {
            return None;
        }
        let render = self.tabs[index].context.as_ref().unwrap_or(&self.page_context).render_to_parent_callback()?;
        Some(egui::PaintCallback {
            rect: self.area_of(index),
            callback: std::sync::Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let area = info.viewport_in_pixels();
                let target = euclid::Rect::new(
                    Point2D::new(area.left_px, area.from_bottom_px),
                    euclid::Size2D::new(area.width_px, area.height_px),
                );
                render(painter.gl(), target);
            })),
        })
    }

    pub fn after(&mut self, event_loop: &ActiveEventLoop) {
        self.features.popout.speaking = None;
        self.mind_small(event_loop);
        self.mind_videos();
        if self.quit {
            event_loop.exit();
        }
    }

    pub fn obey(&mut self, order: Order) {
        let done = serde_json::json!({ "done": true });
        match order {
            Order::State => {
                let tabs: Vec<_> = self
                    .tabs
                    .iter()
                    .map(|tab| {
                        serde_json::json!({
                            "title": tab.name(), "url": tab.address(), "committed": tab.url, "loading": tab.loading, "crashed": tab.broken.as_ref().map(Broken::reason),
                            "engine": tab.view.as_ref().map(|view| if view.gungnir().is_some() { Engine::Gungnir } else { Engine::Chromium }), "media": tab.media,
                            "page": format!("{:?}", tab.page), "icon": tab.icon.is_some(), "zoom": tab.zoom, "awake": tab.view.is_some(), "behind": tab.behind.len(), "ahead": tab.ahead.len(),
                            "workspace": tab.workspace, "pinned": tab.pinned, "muted": tab.muted, "audible": tab.audible, "id": tab.id, "aside": tab.is_aside(),
                        })
                    })
                    .collect();
                remote::answer(&serde_json::json!({
                    "tabs": tabs, "active": self.active, "address": self.address, "bookmarked": self.bookmarked,
                    "page_focus": self.page_focus, "language": odin_lang::language(), "frames": self.frames,
                    "suggestions": self.suggestions.len(), "control": self.control.is_some(), "chromium": self.chromium.is_some(), "picture": !self.shown_pictures.is_empty(), "status": self.status,
                    "full": self.full(), "editing": self.editing_address, "pressed": self.pressed.len(), "trouble": self.trouble.is_some(), "toast": self.toast.as_ref().map(|(text, _)| text),
                    "animations": system::animations(), "mark": self.ravens.lock().expect("the mark is whole").facts(), "dials": self.settings.dials.iter().map(|dial| &dial.name).collect::<Vec<_>>(), "engine": self.settings.engine,
                    "area": [self.page_area.min.x, self.page_area.min.y, self.page_area.max.x, self.page_area.max.y],
                    "aside_area": self.aside.as_ref().map(|_| [self.aside_area.min.x, self.aside_area.min.y, self.aside_area.max.x, self.aside_area.max.y]),
                    "workspace": self.workspaces.current(), "workspaces": self.workspaces.list(), "find": self.find.facts(), "tiles": self.tiles.iter().map(|at| [at.x, at.y]).collect::<Vec<_>>(), "panel": self.aside.as_ref().map(|aside| format!("{aside:?}")), "sidebar": self.worn.look.sidebar_visible,
                    "features": self.facts_of_features(),
                }));
                return;
            }
            Order::Open { text } => self.go(&text),
            Order::Key { keys } => {
                if let Some((code, held)) = keys::parse(&keys) {
                    self.held = held;
                    self.press(code);
                    self.held = Modifiers::empty();
                }
            }
            Order::Type { text } => {
                if self.page_focus {
                    for c in text.chars() {
                        for state in [KeyState::Down, KeyState::Up] {
                            let key = Key::Character(c.to_string());
                            let event = KeyboardEvent::new_without_event(state, key, Code::Unidentified, Location::Standard, self.held, false, false);
                            self.tell_page(InputEvent::Keyboard(event));
                        }
                    }
                    self.note_typing(self.front());
                } else {
                    self.interface_event(egui::Event::Text(text));
                }
            }
            Order::Compose { steps, text } => {
                self.compose(self.front(), &Ime::Enabled);
                for step in steps {
                    self.compose(self.front(), &Ime::Preedit(step, None));
                }
                self.compose(self.front(), &Ime::Preedit(String::new(), None));
                self.compose(self.front(), &Ime::Commit(text));
                self.compose(self.front(), &Ime::Disabled);
            }
            Order::Move { x, y } => self.remote_pointer(pos2(x, y)),
            Order::Click { x, y, right, middle, ctrl, times } => {
                let (button, page_button) = match (right, middle) {
                    (true, _) => (egui::PointerButton::Secondary, MouseButton::Secondary),
                    (_, true) => (egui::PointerButton::Middle, MouseButton::Auxiliary),
                    _ => (egui::PointerButton::Primary, MouseButton::Primary),
                };
                let at = pos2(x, y);
                self.remote_pointer(at);
                self.redraw();
                let modifiers = egui::Modifiers { ctrl, command: ctrl, ..egui::Modifiers::NONE };
                if let Some(egui) = &mut self.egui {
                    egui.egui_winit.egui_input_mut().modifiers = modifiers;
                }
                for pressed in [true, false].repeat(times.unwrap_or(1)) {
                    self.interface_event(egui::Event::PointerButton {
                        pos: at,
                        button,
                        pressed,
                        modifiers,
                    });
                    self.pointer_button(page_button, pressed);
                    self.redraw();
                }
                if let Some(egui) = &mut self.egui {
                    egui.egui_winit.egui_input_mut().modifiers = egui::Modifiers::NONE;
                }
            }
            Order::Drag { x, y, to_x, to_y } => {
                let (from, to) = (pos2(x, y), pos2(to_x, to_y));
                let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
                self.remote_pointer(from);
                self.redraw();
                self.interface_event(press(from, true));
                self.redraw();
                for step in 1..=8 {
                    self.remote_pointer(from + (to - from) * (step as f32 / 8.0));
                    self.redraw();
                }
                self.interface_event(press(to, false));
                self.redraw();
            }
            Order::Wheel { x, y, by } => {
                self.remote_pointer(pos2(x, y));
                let (unit, phase) = (egui::MouseWheelUnit::Point, egui::TouchPhase::Move);
                self.interface_event(egui::Event::MouseWheel { unit, delta: egui::vec2(0.0, by), phase, modifiers: egui::Modifiers::NONE });
                self.wheel(0.0, by as f64);
            }
            Order::Resize { width, height } => {
                let _ = self.window.request_inner_size(LogicalSize::new(width, height));
            }
            Order::Script { code } => {
                match self.front_view() {
                    Some(Web::Chromium(page)) => page.tell(odin_link::Order::Ask { page: page.id, question: 0, code }),
                    Some(Web::Gungnir(view)) => view.evaluate_javascript(code, |result| {
                        remote::answer(&match result {
                            Ok(value) => serde_json::json!({ "value": format!("{value:?}") }),
                            Err(error) => serde_json::json!({ "error": format!("{error:?}") }),
                        });
                    }),
                    None => remote::answer(&serde_json::json!({ "error": "no page" })),
                }
                return;
            }
            Order::Shot { path } => {
                self.redraw();
                self.shot = Some(path);
                self.redraw();
                return;
            }
            Order::Small { index, click, key, shot } => {
                self.obey_small(index, click, key, shot);
                return;
            }
            Order::Set { settings } => {
                if let Ok(settings) = serde_json::from_value(settings) {
                    self.act(Action::Change(settings));
                }
            }
            Order::Run { command } => {
                if let Some(command) = Command::from_id(&command) {
                    self.run(command);
                }
            }
            Order::Hold { at } => self.hold = at,
            Order::Files { paths } => self.test_files = Some(paths),
            Order::Quit => self.quit = true,
        }
        self.window.request_redraw();
        remote::answer(&done);
    }

    pub fn interface_event(&mut self, event: egui::Event) {
        if let Some(egui) = &mut self.egui {
            egui.egui_winit.egui_input_mut().events.push(event);
        }
    }

    pub fn remote_pointer(&mut self, at: Pos2) {
        self.interface_event(egui::Event::PointerMoved(at));
        self.pointer_moved(at);
    }

    pub fn press(&mut self, code: Code) {
        let name = format!("{code:?}");
        let key = match (code, name.strip_prefix("Key")) {
            (_, Some(letter)) => Key::Character(letter.to_lowercase()),
            _ => name.parse().map(Key::Named).unwrap_or(Key::Character(name.clone())),
        };
        for state in [KeyState::Down, KeyState::Up] {
            let pressed = state == KeyState::Down;
            let event = KeyboardEvent::new_without_event(state, key.clone(), code, Location::Standard, self.held, false, false);
            if !self.key(event, code, pressed)
                && let Some(key) = egui::Key::from_name(name.strip_prefix("Key").unwrap_or(&name))
            {
                let ctrl = self.held.contains(Modifiers::CONTROL);
                let modifiers = egui::Modifiers { alt: self.held.contains(Modifiers::ALT), ctrl, shift: self.held.contains(Modifiers::SHIFT), mac_cmd: false, command: ctrl };
                self.interface_event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
            }
        }
    }
}
