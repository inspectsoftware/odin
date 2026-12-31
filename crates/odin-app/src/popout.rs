use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::{Align, Button, CursorIcon, FontId, Frame, Id, Label, Layout, Pos2, Rect, Response, RichText, Sense, Slider, TextEdit, TextureId, Ui, Vec2, pos2, vec2};
use egui_glow::EguiGlow;
use egui_glow::glow::{self, HasContext};
use mozangle::egl::ffi as egl;
use odin_lang::{t, tf};
use serde_json::{Value, json};
use servo::{
    Code, InputEvent, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton, MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, RenderingContext, WheelDelta, WheelEvent, WheelMode,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton as WinitButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Fullscreen, ResizeDirection, Window, WindowId, WindowLevel};

use crate::address;
use crate::browser::{Action, Browser, Page};
use crate::chromium::Pictures;
use crate::draw;
use crate::fallback::SpotChoice;
use crate::keys::{self, Command};
use crate::over::{self, Front, Program};
use crate::remote;
use crate::settings::{PopoutMode, Settings};
use crate::system;
use crate::view::{button, field, line, section, switch};
use crate::web::Web;

const AGENT: &str = include_str!("popout.js");
const BAR: f32 = 38.0;
const ROW: f32 = 30.0;
const RIM: f32 = 5.0;
const EDGE: f32 = 12.0;
const SNAP: f32 = 40.0;
const SMALLEST: Vec2 = vec2(236.0, 100.0);
const FILM_WIDTH: f32 = 440.0;
const TAB_SIZE: Vec2 = vec2(460.0, 620.0);
const FILM_SHAPE: f32 = 16.0 / 9.0;
const LOOK: Duration = Duration::from_millis(250);
const REST: Duration = Duration::from_millis(150);
const BAR_LASTS: Duration = Duration::from_millis(2500);
const LINE: f64 = 76.0;
const NEVER: u64 = u64::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Video,
    Piece,
    Tab,
}

struct Wanted {
    tab: u64,
    kind: Kind,
    size: Vec2,
    path: String,
}

struct Small {
    number: u64,
    tab: u64,
    kind: Kind,
    lost: bool,
    path: String,
    address: String,
    ratio: f32,
    paused: bool,
    heard: Value,
    window: Rc<Window>,
    display: egl::types::EGLDisplay,
    surface: egl::types::EGLSurface,
    egui: Option<EguiGlow>,
    again: Arc<AtomicU64>,
    paint_at: Option<Instant>,
    fonts: u64,
    pictures: Pictures,
    picture: Option<(TextureId, Vec2)>,
    pointer: Option<Pos2>,
    moved: Option<Instant>,
    over_page: bool,
    pressed: Vec<MouseButton>,
    settle: Option<Instant>,
    sliding: bool,
    behind: bool,
    full: bool,
    frames: u64,
    shot: Option<PathBuf>,
    spots: Vec<(&'static str, [f32; 2])>,
}

#[derive(Default)]
pub struct State {
    small: Vec<Small>,
    wanted: Vec<Wanted>,
    picking: Option<(u64, Instant)>,
    pub speaking: Option<u64>,
    look_at: Option<Instant>,
    front: Option<isize>,
    last: Option<[i32; 4]>,
    number: u64,
    programs: Option<Vec<Program>>,
    asked: bool,
    typed: String,
    wrong: bool,
    spots: Vec<(String, [f32; 2])>,
}

fn agent() -> String {
    format!("(w => w[Symbol.for('odin.pop')] ??= {}())(window)", AGENT.trim_end())
}

fn call(method: &str, args: &Value) -> String {
    format!("JSON.stringify({}.{method}(...{args}) ?? null)", agent())
}

fn listen(known: &Value) -> String {
    format!("{}.watch({known}).then((heard) => JSON.stringify(heard))", agent())
}

fn edge_at(at: Pos2, size: Vec2) -> Option<ResizeDirection> {
    let (left, right) = (at.x < RIM, at.x >= size.x - RIM);
    let (top, bottom) = (at.y < RIM, at.y >= size.y - RIM);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (_, _, _, true) => ResizeDirection::South,
        _ => return None,
    })
}

fn snapped([x, y, width, height]: [i32; 4], [left, top, right, bottom]: [i32; 4], edge: i32, snap: i32) -> [i32; 2] {
    let along = |at: i32, length: i32, from: i32, to: i32| {
        if at - from <= snap {
            from + edge
        } else if to - (at + length) <= snap {
            to - length - edge
        } else {
            at
        }
    };
    [along(x, width, left, right), along(y, height, top, bottom)]
}

fn place_for([width, height]: [i32; 2], [left, top, right, bottom]: [i32; 4], last: Option<[i32; 4]>, others: &[[i32; 4]], edge: i32) -> [i32; 2] {
    let keep = |at: i32, length: i32, from: i32, to: i32| at.min(to - length - edge).max(from + edge);
    let wish = match last {
        Some([x, y, w, h]) => {
            let to_right = x + w / 2 > (left + right) / 2;
            let to_bottom = y + h / 2 > (top + bottom) / 2;
            [if to_right { x + w - width } else { x }, if to_bottom { y + h - height } else { y }]
        }
        None => [right, bottom],
    };
    let [x, y] = [keep(wish[0], width, left, right), keep(wish[1], height, top, bottom)];
    let free = |[x, y]: [i32; 2]| {
        x >= left && y >= top && x + width <= right && y + height <= bottom && !others.iter().any(|[ox, oy, ow, oh]| x < ox + ow && ox < &(x + width) && y < oy + oh && oy < &(y + height))
    };
    let beside = others.iter().flat_map(|[ox, oy, ow, oh]| {
        [[ox + ow - width, oy - edge - height], [ox + ow - width, oy + oh + edge], [ox - edge - width, oy + oh - height], [ox + ow + edge, oy + oh - height]]
    });
    std::iter::once([x, y]).chain(beside).find(|place| free(*place)).unwrap_or([x, y])
}

fn covers(mode: PopoutMode, files: &[String], file: &str) -> bool {
    let listed = files.iter().any(|other| other == file);
    match mode {
        PopoutMode::Never => false,
        PopoutMode::Except => !listed,
        PopoutMode::Only => listed,
    }
}

fn program_file(typed: &str) -> Option<String> {
    let mut file = typed.trim().trim_matches('"').rsplit(['/', '\\']).next()?.to_lowercase();
    if !file.is_empty() && !file.contains('.') {
        file.push_str(".exe");
    }
    let name = file.strip_suffix(".exe")?;
    (!name.is_empty() && name.chars().count() <= 100 && !name.contains([':', '*', '?', '"', '<', '>', '|'])).then_some(file)
}

fn surface_for(window: &Window) -> Option<(egl::types::EGLDisplay, egl::types::EGLSurface)> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    unsafe {
        let (display, context) = (egl::GetCurrentDisplay(), egl::GetCurrentContext());
        let mut id = 0;
        egl::QueryContext(display, context, egl::CONFIG_ID as i32, &mut id);
        let wishes = [egl::CONFIG_ID as i32, id, egl::NONE as i32];
        let (mut config, mut found) = (std::ptr::null(), 0);
        if egl::ChooseConfig(display, wishes.as_ptr(), &mut config, 1, &mut found) == egl::FALSE || found == 0 {
            return None;
        }
        let surface = egl::CreateWindowSurface(display, config, handle.hwnd.get() as *const _, [egl::NONE as i32].as_ptr());
        (surface != egl::NO_SURFACE).then_some((display, surface))
    }
}

impl Small {
    fn is_film(&self) -> bool {
        self.kind == Kind::Video && !self.lost
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn size(&self) -> Vec2 {
        let size = self.window.inner_size();
        vec2(size.width as f32, size.height as f32) / self.scale()
    }

    fn page(&self) -> Rect {
        let top = if self.is_film() || self.full { 0.0 } else { BAR };
        let size = self.size();
        Rect::from_min_max(pos2(0.0, top), pos2(size.x.max(1.0), size.y.max(top + 1.0)))
    }

    fn place(&self) -> [i32; 4] {
        let corner = self.window.outer_position().unwrap_or_default();
        let size = self.window.inner_size();
        [corner.x, corner.y, size.width as i32, size.height as i32]
    }

    fn edge(&self, at: Pos2) -> Option<ResizeDirection> {
        edge_at(at, self.size()).filter(|_| !self.full)
    }

    fn shows_bar(&self) -> bool {
        !self.is_film() && !self.full || self.sliding || self.is_film() && self.pointer.is_some() && self.moved.is_some_and(|at| at.elapsed() < BAR_LASTS)
    }

    fn keep_shape(&self) {
        if self.is_film() && !self.full && self.ratio > 0.0 {
            let size = self.window.inner_size();
            let height = ((size.width as f32 / self.ratio).round() as u32).max((SMALLEST.y * self.scale()) as u32);
            if height.abs_diff(size.height) > 1 {
                let _ = self.window.request_inner_size(PhysicalSize::new(size.width, height));
            }
        }
    }
}

impl Browser {
    pub fn start_popout(&mut self) {}

    fn small_at(&self, index: usize) -> Option<usize> {
        let id = self.tabs.get(index)?.id;
        self.features.popout.small.iter().position(|small| small.tab == id)
    }

    fn small_of(&self, index: usize) -> Option<&Small> {
        self.small_at(index).map(|at| &self.features.popout.small[at])
    }

    pub fn is_popped(&self, index: usize) -> bool {
        self.small_at(index).is_some()
    }

    pub fn popped_area(&self, index: usize) -> Option<Rect> {
        self.small_of(index).map(Small::page)
    }

    pub fn popped_scale(&self, index: usize) -> Option<f32> {
        self.small_of(index).map(Small::scale)
    }

    pub fn page_speaks(&mut self, index: usize) {
        let small = self.small_of(index);
        if let Some(small) = small {
            small.window.request_redraw();
        }
        self.features.popout.speaking = small.map(|small| small.tab);
    }

    pub fn window_of_control(&self) -> u64 {
        self.place(self.control_of).and_then(|index| self.small_of(index)).map_or(0, |small| small.number)
    }

    fn ask_agent(&mut self, index: usize, method: &str, args: &Value, job: impl FnOnce(&mut Browser, Value) + 'static) {
        self.ask_page(index, &call(method, args), move |browser, answer| {
            job(browser, answer.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default());
        });
    }

    fn tell_agent(&self, index: usize, method: &str, args: &Value) {
        if let Some(view) = self.view_of(index) {
            view.run(&call(method, args));
        }
    }

    pub fn run_popout(&mut self, command: Command) -> bool {
        let index = self.front();
        let popped = self.is_popped(index);
        match command {
            Command::PopVideo | Command::PopPiece | Command::PopTab if popped => self.bring_back(self.tabs[index].id, true),
            Command::PopVideo => self.pop_film(index, ""),
            Command::PopPiece => self.pop_piece(index),
            Command::PopTab => self.pop_tab(index),
            Command::BringBack if popped => self.bring_back(self.tabs[index].id, true),
            Command::BringBack => {
                if let Some(id) = self.features.popout.small.last().map(|small| small.tab) {
                    self.bring_back(id, true);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn pop_video(&mut self, index: usize) {
        self.pop_film(index, "");
    }

    pub fn pop_film(&mut self, index: usize, source: &str) {
        let id = self.tabs[index].id;
        let missing = |browser: &mut Browser| {
            let film = browser.features.popout.small.iter().rev().find(|small| small.kind == Kind::Video).map(|small| small.tab);
            match film {
                Some(film) => browser.bring_back(film, true),
                None => browser.tell_user(t("There is no video on this page.").to_owned()),
            }
        };
        if self.view_of(index).and_then(Web::chromium).is_none() {
            missing(self);
            return;
        }
        self.ask_agent(index, "video", &json!([true, source, true]), move |browser, film| {
            if film.is_null() {
                missing(browser);
                return;
            }
            if film["video"] == Value::Bool(false) {
                browser.want_piece(id, &film);
                return;
            }
            let ratio = film["ratio"].as_f64().filter(|ratio| *ratio > 0.0).map_or(FILM_SHAPE, |ratio| ratio as f32);
            browser.want(id, Kind::Video, vec2(FILM_WIDTH, FILM_WIDTH / ratio), String::new());
        });
    }

    pub fn pop_piece(&mut self, index: usize) {
        if self.view_of(index).is_none() {
            return;
        }
        if let Some((id, _)) = self.features.popout.picking.take() {
            if let Some(index) = self.place(id) {
                self.tell_agent(index, "cancelPick", &json!([]));
            }
            return;
        }
        let color = |color: egui::Color32| format!("rgb({} {} {})", color.r(), color.g(), color.b());
        let hint = t("Click the piece you want in a small window. Arrow up takes more, Esc cancels.");
        let args = json!([{ "hint": hint, "accent": color(self.look.accent), "back": color(self.look.base), "ink": color(self.look.ink) }]);
        self.tell_agent(index, "pick", &args);
        self.focus_page(true);
        let at = Instant::now() + LOOK;
        self.features.popout.picking = Some((self.tabs[index].id, at));
        self.wake_by(at);
    }

    fn look_for_pick(&mut self, id: u64) {
        let Some(index) = self.place(id).filter(|index| self.view_of(*index).is_some()) else {
            self.features.popout.picking = None;
            return;
        };
        let code = "(agent => agent ? JSON.stringify(agent.picked()) : 'false')(window[Symbol.for('odin.pop')])";
        self.ask_page(index, code, move |browser, answer| {
            if browser.features.popout.picking.is_none_or(|(picking, _)| picking != id) {
                return;
            }
            let picked: Value = answer.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
            if picked.is_null() {
                return;
            }
            browser.features.popout.picking = None;
            let Some(index) = browser.place(id).filter(|_| picked.is_object()) else {
                return;
            };
            if browser.tabs[index].on_chromium() {
                browser.tell_agent(index, "isolate", &json!([]));
            }
            browser.want_piece(id, &picked);
        });
    }

    fn want_piece(&mut self, id: u64, piece: &Value) {
        let Some(zoom) = self.place(id).map(|index| self.tabs[index].zoom) else {
            return;
        };
        let side = |name: &str| piece[name].as_f64().unwrap_or(0.0) as f32 * zoom;
        let size = vec2(side("width"), side("height") + BAR);
        self.want(id, Kind::Piece, size, piece["path"].as_str().unwrap_or_default().to_owned());
    }

    pub fn pop_tab(&mut self, index: usize) {
        if self.tabs[index].page != Page::Web || self.tabs[index].broken.is_some() {
            return;
        }
        self.wake(index);
        let size = self.settings.popout.tab_size.map_or(TAB_SIZE, Vec2::from);
        self.want(self.tabs[index].id, Kind::Tab, size, String::new());
    }

    fn want(&mut self, tab: u64, kind: Kind, size: Vec2, path: String) {
        let state = &mut self.features.popout;
        if !state.small.iter().any(|small| small.tab == tab) && !state.wanted.iter().any(|wanted| wanted.tab == tab) {
            state.wanted.push(Wanted { tab, kind, size, path });
        }
    }

    pub fn mind_small(&mut self, event_loop: &ActiveEventLoop) {
        for wanted in std::mem::take(&mut self.features.popout.wanted) {
            self.open_small(event_loop, wanted);
        }
        let gone = |browser: &Browser, small: &Small| browser.place(small.tab).is_none_or(|index| browser.view_of(index).is_none());
        while let Some(at) = self.features.popout.small.iter().position(|small| gone(self, small)) {
            self.drop_small(at);
            self.window.request_redraw();
        }
    }

    fn open_small(&mut self, event_loop: &ActiveEventLoop, wanted: Wanted) {
        let Some(index) = self.place(wanted.tab).filter(|index| self.view_of(*index).is_some()) else {
            return;
        };
        if let Some(view) = self.view_of(index).filter(|view| self.page_full == Some(view.id())) {
            view.exit_fullscreen();
            self.leave_page_fullscreen();
        }
        let mut attributes = Window::default_attributes()
            .with_title(self.tabs[index].name())
            .with_class_name("OdinSmallWindow")
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_skip_taskbar(true)
            .with_active(false)
            .with_visible(false)
            .with_min_inner_size(LogicalSize::new(SMALLEST.x, SMALLEST.y))
            .with_inner_size(LogicalSize::new(wanted.size.x, wanted.size.y));
        if !self.test {
            attributes = attributes.with_window_level(if self.settings.popout.mode == PopoutMode::Never { WindowLevel::Normal } else { WindowLevel::AlwaysOnTop });
        }
        if let Ok(corner) = self.window.outer_position() {
            attributes = attributes.with_position(corner);
        }
        let release = |browser: &Browser| browser.tell_agent(index, "release", &json!([]));
        let Ok(window) = event_loop.create_window(attributes).map(Rc::new) else {
            release(self);
            return;
        };
        if self.test {
            let _ = window.set_cursor_hittest(false);
            system::make_invisible(&window);
        }
        let _ = self.window_context.make_current();
        let Some((display, surface)) = surface_for(&window) else {
            release(self);
            return;
        };
        let mut egui = EguiGlow::new(event_loop, self.page_context.glow_gl_api(), None, None, true);
        let again = Arc::new(AtomicU64::new(NEVER));
        let asked = again.clone();
        egui.egui_ctx.set_request_repaint_callback(move |info| {
            asked.fetch_min(info.delay.as_millis().min(NEVER.into()) as u64, Ordering::Relaxed);
        });
        egui.egui_ctx.options_mut(|options| options.zoom_with_keyboard = false);
        if self.test {
            egui.egui_winit.egui_input_mut().focused = true;
        }
        self.look.apply(&egui.egui_ctx);
        self.features.popout.number += 1;
        let number = self.features.popout.number;
        draw::name_window(&egui.egui_ctx, number);

        let film = wanted.kind == Kind::Video;
        let small = Small {
            number,
            tab: wanted.tab,
            kind: wanted.kind,
            lost: false,
            path: wanted.path,
            address: self.tabs[index].url.clone(),
            ratio: if film { wanted.size.x / wanted.size.y } else { 0.0 },
            paused: false,
            heard: Value::Null,
            window,
            display,
            surface,
            egui: Some(egui),
            again,
            paint_at: None,
            fonts: 0,
            pictures: Pictures::default(),
            picture: None,
            pointer: None,
            moved: None,
            over_page: false,
            pressed: Vec::new(),
            settle: None,
            sliding: false,
            behind: false,
            full: false,
            frames: 0,
            shot: None,
            spots: Vec::new(),
        };
        self.put_in_place(&small, wanted.size);
        let window = small.window.clone();
        self.release_buttons();
        self.pointer_left();
        self.features.popout.small.push(small);
        if index == self.front() {
            self.focus_page(false);
        }
        if self.tabs[index].on_chromium() {
            self.fit_small(index);
        } else if self.tabs[index].context.is_none() {
            let url = self.tabs[index].saved().url;
            self.forget_view(index);
            if let Some(url) = address::openable(&url) {
                self.open_view(index, url, false);
            }
        }
        if film {
            self.listen_to_film(index);
        }
        self.redraw_small(self.features.popout.small.len() - 1);
        window.set_visible(true);
        if !self.test {
            over::see_through(&window, self.settings.popout.opacity);
        }
        self.features.popout.front = None;
        self.watch_front();
        self.window.request_redraw();
    }

    fn put_in_place(&self, small: &Small, size: Vec2) {
        let state = &self.features.popout;
        let last = state.last.or(self.settings.popout.place);
        let Some(work) = last.map_or_else(|| system::work_area(&self.window), system::work_area_near) else {
            return;
        };
        let scale = small.scale();
        let mut size = size * scale;
        if small.kind == Kind::Video {
            let width = self.settings.popout.film_width.map_or(size.x, |width| width * scale);
            size = vec2(width, width / small.ratio);
        }
        let most = vec2((work[2] - work[0]) as f32, (work[3] - work[1]) as f32) * 0.8;
        let fit = (most.x / size.x).min(most.y / size.y).min(1.0);
        size = if small.kind == Kind::Video { size * fit } else { size.min(most) }.max(SMALLEST * scale);
        let size = [size.x.round() as i32, size.y.round() as i32];
        let others: Vec<[i32; 4]> = state.small.iter().map(Small::place).collect();
        let [x, y] = place_for(size, work, last, &others, (EDGE * scale) as i32);
        let _ = small.window.request_inner_size(PhysicalSize::new(size[0] as u32, size[1] as u32));
        small.window.set_outer_position(PhysicalPosition::new(x, y));
    }

    fn fit_small(&self, index: usize) {
        if let Some(view) = self.view_of(index) {
            view.resize(self.size_of(index), self.scale_of(index));
            view.show();
        }
    }

    fn drop_small(&mut self, at: usize) {
        let mut small = self.features.popout.small.remove(at);
        let _ = self.window_context.make_current();
        if let Some(mut egui) = small.egui.take() {
            small.pictures.keep(&mut egui.painter, |_| false);
            egui.destroy();
        }
        unsafe { egl::DestroySurface(small.display, small.surface) };
        draw::forget_window(small.number);
        if self.control_of == small.tab {
            self.control = None;
        }
    }

    pub fn bring_back(&mut self, id: u64, show: bool) {
        let Some(at) = self.features.popout.small.iter().position(|small| small.tab == id) else {
            return;
        };
        self.remember_small(at);
        let full = self.features.popout.small[at].full;
        self.drop_small(at);
        let Some(index) = self.place(id) else {
            return;
        };
        if let Some(view) = self.view_of(index).filter(|_| full) {
            view.exit_fullscreen();
        }
        self.tell_agent(index, "release", &json!([]));
        if self.is_shown(index) {
            self.fit_small(index);
        } else {
            self.hide(index);
        }
        if show {
            match self.tabs[index].panel.clone().map(crate::panels::Aside::Site) {
                Some(panel) if self.aside.as_ref() != Some(&panel) => self.toggle_aside(panel),
                Some(_) => {}
                None => self.select(index),
            }
            if !self.test {
                self.window.set_minimized(false);
                self.window.focus_window();
            }
        }
        self.window.request_redraw();
    }

    fn shut_small(&mut self, id: u64) {
        if let Some(index) = self.place(id) {
            self.tell_agent(index, "control", &json!(["pause"]));
        }
        self.bring_back(id, false);
    }

    pub fn fill_screen(&mut self, index: usize, full: bool) {
        let Some(at) = self.small_at(index) else {
            return;
        };
        let small = &mut self.features.popout.small[at];
        if small.full == full {
            return;
        }
        small.full = full;
        small.sliding = false;
        small.settle = None;
        if !self.test {
            small.window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
        }
        small.window.request_redraw();
        self.fit_small(index);
    }

    fn turn_full(&mut self, index: usize) {
        let Some(small) = self.small_of(index) else {
            return;
        };
        let full = !small.full;
        if let Some(view) = self.view_of(index).filter(|_| !full) {
            view.exit_fullscreen();
        }
        self.fill_screen(index, full);
    }

    fn remember_small(&mut self, at: usize) {
        let small = &self.features.popout.small[at];
        if small.full || self.features.popout.last == Some(small.place()) {
            return;
        }
        let (place, kind, size) = (small.place(), small.kind, small.size());
        self.features.popout.last = Some(place);
        let mut settings = self.settings.clone();
        settings.popout.place = Some(place);
        match kind {
            Kind::Video => settings.popout.film_width = Some(size.x),
            Kind::Tab => settings.popout.tab_size = Some(size.into()),
            Kind::Piece => {}
        }
        self.act(Action::Change(settings));
    }

    pub fn look_for_film(&mut self, index: usize) {
        if self.small_of(index).is_some_and(|small| small.kind == Kind::Video && small.lost) {
            self.popout_loaded(index);
        }
    }

    fn listen_to_film(&mut self, index: usize) {
        let Some(at) = self.small_at(index) else {
            return;
        };
        let small = &self.features.popout.small[at];
        let (id, number) = (small.tab, small.number);
        let code = listen(&small.heard);
        self.ask_page(index, &code, move |browser, answer| {
            let heard: Value = answer.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
            let Some(small) = browser.features.popout.small.iter_mut().find(|small| small.number == number && !heard.is_null()) else {
                return;
            };
            small.lost = heard["lost"].as_bool().unwrap_or(false);
            small.paused = heard["paused"].as_bool().unwrap_or(false);
            if let Some(ratio) = heard["ratio"].as_f64().filter(|ratio| *ratio > 0.0) {
                small.ratio = ratio as f32;
            }
            small.heard = heard;
            small.keep_shape();
            small.window.request_redraw();
            let lost = small.lost;
            if let Some(index) = browser.place(id) {
                if lost {
                    browser.tell_agent(index, "release", &json!([]));
                    browser.fit_small(index);
                } else {
                    browser.listen_to_film(index);
                }
            }
        });
    }

    pub fn popout_loaded(&mut self, index: usize) {
        let Some(small) = self.small_of(index) else {
            return;
        };
        let (number, kind) = (small.number, small.kind);
        let (method, args) = match kind {
            Kind::Tab => return,
            Kind::Video => ("video", json!([true])),
            Kind::Piece if small.address == self.tabs[index].url => ("take", json!([small.path])),
            Kind::Piece => ("take", json!([""])),
        };
        self.ask_agent(index, method, &args, move |browser, found| {
            let Some(small) = browser.features.popout.small.iter_mut().find(|small| small.number == number) else {
                return;
            };
            small.lost = found.is_null() || found == Value::Bool(false);
            small.heard = Value::Null;
            small.window.request_redraw();
            let (id, listens) = (small.tab, small.is_film());
            if let Some(index) = browser.place(id) {
                browser.fit_small(index);
                if listens {
                    browser.listen_to_film(index);
                }
            }
        });
    }

    pub fn popout_changed(&mut self) {
        for small in &self.features.popout.small {
            if let Some(egui) = &small.egui {
                self.look.apply(&egui.egui_ctx);
            }
            if !self.test {
                over::see_through(&small.window, self.settings.popout.opacity);
            }
            small.window.request_redraw();
        }
        self.features.popout.front = None;
        self.watch_front();
    }

    fn watch_front(&mut self) {
        let popout = &self.settings.popout;
        let needed = !self.test && !self.features.popout.small.is_empty() && (popout.mode != PopoutMode::Except || !popout.apps.is_empty());
        let at = Instant::now() + LOOK;
        self.features.popout.look_at = needed.then_some(at);
        if needed {
            self.wake_by(at);
        } else if !self.test {
            self.put_small_behind(None);
        }
    }

    fn put_small_behind(&mut self, other: Option<isize>) {
        for small in &mut self.features.popout.small {
            if small.behind || other.is_some() {
                over::put_behind(&small.window, other);
            }
            small.behind = other.is_some();
        }
    }

    fn look_in_front(&mut self) {
        let popout = &self.settings.popout;
        match over::front() {
            Front::Shell => {}
            Front::Own => {
                self.features.popout.front = None;
                self.put_small_behind(None);
            }
            Front::Program(window, _) if self.features.popout.front == Some(window) => {}
            Front::Program(window, file) => {
                let over_it = covers(popout.mode, &popout.apps, &file);
                self.features.popout.front = Some(window);
                self.put_small_behind((!over_it).then_some(window));
            }
        }
    }

    pub fn tick_popout(&mut self, now: Instant) {
        if let Some((id, at)) = self.features.popout.picking {
            let place = self.place(id);
            if let Some(index) = place.filter(|index| !self.is_shown(*index)) {
                self.features.popout.picking = None;
                self.tell_agent(index, "cancelPick", &json!([]));
            } else if at <= now {
                self.features.popout.picking = Some((id, now + LOOK));
                self.look_for_pick(id);
            }
            if let Some((_, at)) = self.features.popout.picking {
                self.wake_by(at);
            }
        }
        if self.features.popout.look_at.is_some_and(|at| at <= now) {
            self.look_in_front();
            self.features.popout.look_at = Some(now + LOOK);
        }
        if let Some(at) = self.features.popout.look_at {
            self.wake_by(at);
        }
        let mut next: Option<Instant> = None;
        let mut settled = Vec::new();
        for (at, small) in self.features.popout.small.iter_mut().enumerate() {
            if small.paint_at.is_some_and(|at| at <= now) {
                small.paint_at = None;
                small.window.request_redraw();
            }
            if small.settle.is_some_and(|at| at <= now) {
                let held = !self.test && unsafe { GetAsyncKeyState(VK_LBUTTON.into()) } < 0;
                small.settle = held.then_some(now + REST);
                if !held {
                    settled.push(at);
                }
            }
            next = [next, small.paint_at, small.settle].into_iter().flatten().min();
        }
        if let Some(at) = next {
            self.wake_by(at);
        }
        for at in settled {
            self.settle_small(at);
        }
    }

    fn settle_small(&mut self, at: usize) {
        let small = &self.features.popout.small[at];
        if small.full {
            return;
        }
        small.keep_shape();
        let place = small.place();
        if self.settings.popout.corner
            && let Some(work) = system::work_area(&small.window)
        {
            let [x, y] = snapped(place, work, (EDGE * small.scale()) as i32, (SNAP * small.scale()) as i32);
            if [x, y] != place[..2] {
                small.window.set_outer_position(PhysicalPosition::new(x, y));
                return;
            }
        }
        self.remember_small(at);
    }

    fn settle_soon(&mut self, at: usize) {
        let soon = Instant::now() + REST;
        self.features.popout.small[at].settle = Some(soon);
        self.wake_by(soon);
    }

    pub fn end_popout(&mut self) {
        while !self.features.popout.small.is_empty() {
            self.drop_small(0);
        }
    }

    pub fn on_small_event(&mut self, id: WindowId, event: WindowEvent) {
        let Some(at) = self.features.popout.small.iter().position(|small| small.window.id() == id) else {
            return;
        };
        let small = &self.features.popout.small[at];
        let (tab, window) = (small.tab, small.window.clone());
        let Some(index) = self.place(tab) else {
            return;
        };
        match &event {
            WindowEvent::RedrawRequested => {
                self.redraw_small(at);
                return;
            }
            WindowEvent::CloseRequested => {
                self.shut_small(tab);
                return;
            }
            WindowEvent::Focused(_) if self.test => return,
            WindowEvent::Focused(focused) => {
                let types = *focused && !small.is_film();
                if let Some(view) = self.view_of(index) {
                    view.set_focused(types);
                }
                window.set_ime_allowed(types);
            }
            WindowEvent::ModifiersChanged(state) => self.held = keys::modifiers(state.state()),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if *is_synthetic && pressed || self.small_key(at, index, keys::code(event.physical_key), keys::event(event, self.held), pressed) {
                    return;
                }
            }
            WindowEvent::Ime(ime) if self.control.is_none() => {
                self.compose(index, ime);
                return;
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                self.fit_small(index);
                self.settle_soon(at);
                window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.fit_small(index),
            WindowEvent::Moved(_) => self.settle_soon(at),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: WinitButton::Left, .. } => {
                if let Some(edge) = small.pointer.and_then(|pointer| small.edge(pointer)) {
                    let _ = window.drag_resize_window(edge);
                    return;
                }
            }
            _ => {}
        }
        if let Some(egui) = &mut self.features.popout.small[at].egui
            && egui.on_window_event(&window, &event).repaint
        {
            window.request_redraw();
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = window.scale_factor() as f32;
                self.small_moved(at, index, pos2(position.x as f32 / scale, position.y as f32 / scale));
            }
            WindowEvent::CursorLeft { .. } => {
                self.leave_small_page(at, index);
                self.features.popout.small[at].pointer = None;
                window.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    WinitButton::Left => MouseButton::Primary,
                    WinitButton::Right => MouseButton::Secondary,
                    WinitButton::Middle => MouseButton::Auxiliary,
                    _ => return,
                };
                self.small_button(at, index, button, state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64 * LINE, y as f64 * LINE),
                    MouseScrollDelta::PixelDelta(by) => (by.x, by.y),
                };
                if let Some(pointer) = self.features.popout.small[at].pointer.filter(|pointer| self.over_small_page(at, *pointer)) {
                    let delta = WheelDelta { x, y, z: 0.0, mode: WheelMode::DeltaPixel };
                    self.tell(index, InputEvent::Wheel(WheelEvent::new(delta, self.page_point(index, pointer), self.held)));
                }
            }
            _ => {}
        }
    }

    fn over_small_page(&self, at: usize, pointer: Pos2) -> bool {
        let small = &self.features.popout.small[at];
        !small.is_film()
            && small.page().contains(pointer)
            && small.edge(pointer).is_none()
            && (self.control.is_none() || self.window_of_control() != small.number)
            && small.egui.as_ref().is_some_and(|egui| egui.egui_ctx.layer_id_at(pointer).is_none_or(|layer| layer.order == egui::Order::Background))
    }

    fn small_moved(&mut self, at: usize, index: usize, pointer: Pos2) {
        let over = self.over_small_page(at, pointer);
        let small = &mut self.features.popout.small[at];
        small.pointer = Some(pointer);
        small.moved = Some(Instant::now());
        if small.is_film() {
            let hide = Instant::now() + BAR_LASTS;
            small.paint_at = Some(hide);
            small.window.request_redraw();
            self.wake_by(hide);
        } else if over || !small.pressed.is_empty() {
            small.over_page = true;
            self.tell(index, InputEvent::MouseMove(MouseMoveEvent::new(self.page_point(index, pointer))));
            self.set_small_cursors();
        } else {
            self.leave_small_page(at, index);
        }
    }

    fn leave_small_page(&mut self, at: usize, index: usize) {
        let small = &mut self.features.popout.small[at];
        if std::mem::take(&mut small.over_page) {
            small.window.set_cursor_visible(true);
            small.window.set_cursor(winit::window::CursorIcon::Default);
            self.tell(index, InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()));
        }
    }

    pub fn set_small_cursors(&self) {
        for small in self.features.popout.small.iter().filter(|small| small.over_page) {
            if let Some(view) = self.place(small.tab).and_then(|index| self.view_of(index)) {
                let cursor = view.cursor();
                small.window.set_cursor_visible(cursor.is_some());
                small.window.set_cursor(cursor.unwrap_or_default());
            }
        }
    }

    fn small_button(&mut self, at: usize, index: usize, button: MouseButton, pressed: bool) {
        let Some(pointer) = self.features.popout.small[at].pointer else {
            return;
        };
        let over = self.over_small_page(at, pointer);
        let held = &mut self.features.popout.small[at].pressed;
        let action = if pressed {
            if !over {
                return;
            }
            held.push(button);
            MouseButtonAction::Down
        } else {
            let Some(found) = held.iter().position(|other| *other == button) else {
                return;
            };
            held.remove(found);
            MouseButtonAction::Up
        };
        self.tell(index, InputEvent::MouseButton(MouseButtonEvent::new(action, button, self.page_point(index, pointer))));
    }

    fn small_key(&mut self, at: usize, index: usize, code: Code, event: KeyboardEvent, pressed: bool) -> bool {
        let small = &self.features.popout.small[at];
        let (tab, film, full) = (small.tab, small.is_film(), small.full);
        if self.control.is_some() && self.window_of_control() == small.number {
            return false;
        }
        if pressed {
            let meant = keys::meaning(code, &event.event.key);
            let back = [Command::PopVideo, Command::PopPiece, Command::PopTab, Command::BringBack, Command::CloseTab];
            if let Some(keys::Action::Run(command)) = keys::action(&self.settings.shortcuts, meant, self.held)
                && back.contains(&command)
            {
                self.bring_back(tab, true);
                return true;
            }
            let whole = keys::action(&self.settings.shortcuts, meant, self.held) == Some(keys::Action::Run(Command::Fullscreen));
            if whole && !event.event.repeat || full && code == Code::Escape {
                self.turn_full(index);
                return true;
            }
            if let Some(edit) = keys::edit(meant, self.held).filter(|_| !film) {
                if let Some(view) = self.view_of(index) {
                    view.edit(edit);
                }
                self.note_edit(index, edit);
                return true;
            }
        }
        if film {
            let order = match code {
                Code::Space => json!(["play"]),
                Code::ArrowLeft => json!(["seek", -10]),
                Code::ArrowRight => json!(["seek", 10]),
                _ => return false,
            };
            if pressed {
                self.tell_agent(index, "control", &order);
            }
            return true;
        }
        self.tell(index, InputEvent::Keyboard(event));
        self.note_typing(index);
        true
    }

    pub fn small_chose(&mut self, choice: SpotChoice) -> Option<SpotChoice> {
        let Some(index) = self.place(self.control_of).filter(|index| self.is_popped(*index)) else {
            return Some(choice);
        };
        let view = self.view_of(index)?;
        match choice {
            SpotChoice::Edit(edit) => view.edit(edit),
            SpotChoice::Run(Command::Back) => view.go_back(),
            SpotChoice::Run(Command::Forward) => view.go_forward(),
            SpotChoice::Run(Command::Reload) => view.reload(false),
            SpotChoice::Run(_) => self.bring_back(self.tabs[index].id, true),
            other => return Some(other),
        }
        None
    }

    fn redraw_small(&mut self, at: usize) {
        let Some(small) = self.features.popout.small.get(at) else {
            return;
        };
        let (window, tab) = (small.window.clone(), small.tab);
        let size: [u32; 2] = window.inner_size().into();
        let Some(index) = self.place(tab).filter(|_| size[0] > 0 && size[1] > 0) else {
            return;
        };
        let Some(mut egui) = self.features.popout.small[at].egui.take() else {
            return;
        };
        let _ = self.window_context.make_current();
        let frame = self.view_of(index).and_then(Web::chromium).map(|page| (page.id, page.turn()));
        let small = &mut self.features.popout.small[at];
        small.picture = frame.and_then(|(page, frame)| {
            let frame = frame?;
            let texture = small.pictures.show(&mut egui.painter, page, frame)?;
            Some((texture, vec2(frame.width as f32, frame.height as f32)))
        });
        if small.fonts != self.fonts.version {
            egui.egui_ctx.set_fonts(self.fonts.now.clone());
        }
        let fonts = self.fonts.version;
        small.again.store(NEVER, Ordering::Relaxed);
        small.spots.clear();
        small.frames += 1;
        egui.run(&window, |ui| self.draw_small(ui, at, index));
        self.frames += 1;
        if self.fonts.version != fonts
            && let Some(main) = &self.egui
        {
            main.egui_ctx.set_fonts(self.fonts.now.clone());
        }

        if let Some(view) = self.view_of(index).and_then(Web::gungnir) {
            let context = self.tabs[index].context.as_ref().unwrap_or(&self.page_context);
            let _ = context.make_current();
            view.paint();
            context.present();
        }
        let _ = self.window_context.make_current();
        let small = &mut self.features.popout.small[at];
        small.fonts = self.fonts.version;
        unsafe {
            let context = egl::GetCurrentContext();
            egl::MakeCurrent(small.display, small.surface, small.surface, context);
            egl::SwapInterval(small.display, 0);
            egui.painter.gl().bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        egui.painter.clear(size, egui::Rgba::from(self.look.base).to_array());
        egui.paint(&window);
        if let Some(path) = small.shot.take() {
            let picture = egui.painter.read_screen_rgba(size);
            let bytes: Vec<u8> = picture.pixels.iter().flat_map(|pixel| [pixel.r(), pixel.g(), pixel.b()]).collect();
            let saved = image::RgbImage::from_raw(size[0], size[1], bytes).map(|picture| picture.save(&path));
            remote::answer(&json!({ "shot": matches!(saved, Some(Ok(()))) }));
        }
        unsafe { egl::SwapBuffers(small.display, small.surface) };
        let _ = self.window_context.make_current();
        small.egui = Some(egui);
        match small.again.load(Ordering::Relaxed) {
            0 => window.request_redraw(),
            NEVER => {}
            pause => {
                let wake = Instant::now() + Duration::from_millis(pause.min(60_000));
                let wake = small.paint_at.map_or(wake, |other| other.min(wake));
                small.paint_at = Some(wake);
                self.wake_by(wake);
            }
        }
        for action in std::mem::take(&mut self.actions) {
            self.act(action);
        }
    }

    fn draw_small(&mut self, ui: &mut Ui, at: usize, index: usize) {
        let look = self.look;
        let area = ui.max_rect();
        let small = &self.features.popout.small[at];
        let (film, tab, page, picture) = (small.is_film(), small.tab, small.page(), small.picture);
        let (bar, sliding) = (small.shows_bar(), small.sliding);
        let edge = small.pointer.and_then(|pointer| small.edge(pointer));
        ui.painter().rect_filled(area, 0.0, if film { egui::Color32::BLACK } else { look.base });
        if film {
            let response = ui.interact(page, Id::new("film"), Sense::click_and_drag());
            if response.drag_started() {
                self.drag_small(at);
            }
            if response.clicked() {
                self.film_order(tab, json!(["play"]));
            }
        }
        if let Some(callback) = self.page_painter(index) {
            ui.painter().add(callback);
        }
        if let Some((texture, size)) = picture {
            let place = Rect::from_min_size(page.min, size / ui.ctx().pixels_per_point());
            ui.painter().with_clip_rect(page).image(texture, place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        if bar {
            self.draw_small_bar(ui, at, index);
        }
        if bar && sliding {
            self.draw_opacity(ui, at);
        }
        self.draw_control(ui);
        if let Some(edge) = edge {
            ui.ctx().set_cursor_icon(match edge {
                ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
                ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
            });
        }
    }

    fn drag_small(&self, at: usize) {
        if !self.test && !self.features.popout.small[at].full {
            let _ = self.features.popout.small[at].window.drag_window();
        }
    }

    fn film_order(&mut self, tab: u64, order: Value) {
        self.actions.push(Action::Do(Box::new(move |browser| {
            if let Some(index) = browser.place(tab) {
                browser.tell_agent(index, "control", &order);
            }
        })));
    }

    fn draw_small_bar(&mut self, ui: &mut Ui, at: usize, index: usize) {
        let look = self.look;
        let small = &self.features.popout.small[at];
        let (tab, film, paused) = (small.tab, small.is_film(), small.paused);
        let bar = Rect::from_min_size(Pos2::ZERO, vec2(ui.max_rect().width(), BAR));
        ui.painter().rect_filled(bar, 0.0, if film { look.base.gamma_multiply(0.86) } else { look.base });
        let grip = ui.interact(bar, Id::new("grip"), Sense::click_and_drag());
        if grip.drag_started() {
            self.drag_small(at);
        }
        let place = |x: f32| Rect::from_center_size(pos2(x, bar.center().y), vec2(28.0, 28.0));
        let mut spots: Vec<(&'static str, Response)> = Vec::new();
        let mut left = 8.0;
        if film {
            for (name, icon, hint, order) in [
                ("play", if paused { "play" } else { "pause" }, if paused { t("Play") } else { t("Pause") }, json!(["play"])),
                ("rewind", "rewind", t("Back 10 seconds"), json!(["seek", -10])),
                ("forward", "fast-forward", t("Forward 10 seconds"), json!(["seek", 10])),
            ] {
                let response = button(ui, &look, place(left + 14.0), icon, true, hint);
                if response.clicked() {
                    self.film_order(tab, order);
                }
                spots.push((name, response));
                left += 30.0;
            }
        }
        let mut right = bar.max.x - 8.0;
        for (name, icon, hint) in [("close", "x", t("Close")), ("back", "corner-down-left", t("Back to the tab")), ("opacity", "sliders-horizontal", t("Opacity"))] {
            let response = button(ui, &look, place(right - 14.0), icon, true, hint);
            if response.clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| match name {
                    "close" => browser.shut_small(tab),
                    "back" => browser.bring_back(tab, true),
                    _ => {
                        if let Some(small) = browser.features.popout.small.iter_mut().find(|small| small.tab == tab) {
                            small.sliding = !small.sliding;
                            small.window.request_redraw();
                        }
                    }
                })));
            }
            spots.push((name, response));
            right -= 30.0;
        }
        let title = self.tabs[index].name();
        self.fonts.for_text(ui.ctx(), &title);
        let words = line(ui, &title, 12.5, look.quiet, (right - left - 12.0).max(0.0));
        let corner = pos2(left + 6.0, bar.center().y - words.size().y / 2.0);
        if right - left > 40.0 {
            ui.painter().galley(corner, words, look.quiet);
        }
        let small = &mut self.features.popout.small[at];
        small.spots.extend(spots.iter().map(|(name, response)| (*name, response.rect.center().into())));
    }

    fn draw_opacity(&mut self, ui: &mut Ui, at: usize) {
        let look = self.look;
        let mut opacity = self.settings.popout.opacity;
        let area = egui::Area::new(Id::new("opacity")).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(pos2(ui.max_rect().max.x - 8.0, BAR + 4.0));
        let slider = area
            .show(ui.ctx(), |ui| {
                Frame::menu(ui.style()).fill(look.raised).show(ui, |ui| {
                    ui.spacing_mut().slider_width = 110.0;
                    ui.spacing_mut().button_padding.y = 1.0;
                    ui.add(Slider::new(&mut opacity, 30..=100).suffix(" %"))
                })
            })
            .inner
            .inner;
        self.features.popout.small[at].spots.push(("slider", slider.rect.center().into()));
        if opacity != self.settings.popout.opacity {
            self.actions.push(Action::Do(Box::new(move |browser| {
                let mut settings = browser.settings.clone();
                settings.popout.opacity = opacity;
                browser.act(Action::Change(settings));
            })));
        }
    }

    pub fn draw_popped(&mut self, ui: &mut Ui, index: usize) {
        let look = self.look;
        let id = self.tabs[index].id;
        let area = self.main_area(index);
        ui.painter().rect_filled(area, look.corners(), look.page());
        let place = Rect::from_center_size(area.center(), vec2((area.width() - 40.0).clamp(1.0, 420.0), 150.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(place).id_salt(("popped", id)), |ui| {
            ui.vertical_centered(|ui| {
                let (sign, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                draw::icon(ui.painter(), "picture-in-picture-2", sign.center(), 34.0, look.quiet);
                ui.add_space(8.0);
                ui.add(Label::new(RichText::new(t("This page is open in a small window.")).font(FontId::proportional(15.0))).wrap());
                ui.add_space(8.0);
                let back = ui.button(t("Bring it back"));
                self.popout_spot("bring back", &back);
                if back.clicked() {
                    self.actions.push(Action::Do(Box::new(move |browser| browser.bring_back(id, true))));
                }
            });
        });
    }

    fn popout_spot(&mut self, name: &str, response: &Response) {
        if self.test {
            let spots = &mut self.features.popout.spots;
            spots.retain(|(other, _)| other != name);
            spots.push((name.to_owned(), response.rect.center().into()));
        }
    }

    fn read_programs(&mut self) {
        self.features.popout.asked = true;
        if self.test {
            self.features.popout.programs = Some(Vec::new());
            return;
        }
        let later = self.later();
        std::thread::spawn(move || {
            let programs = over::programs();
            later(Box::new(move |browser| browser.features.popout.programs = Some(programs)));
        });
    }

    pub fn draw_popout_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        if !self.features.popout.asked {
            self.read_programs();
        }
        let quiet = |text: &str| Label::new(RichText::new(text).color(look.quiet)).wrap();
        ui.add(quiet(t("A video, a piece of a page or a whole tab can stay on the screen in a small window while you work in other programs. Right-click a page or a tab to pop it out.")));
        if let Some(key) = self.settings.shortcuts.label(Command::PopVideo) {
            ui.add(quiet(&tf("{key} pops out the video of the page and brings it back.", &[("key", &key)])));
        }
        ui.add_space(6.0);
        let opacity = ui.scope(|ui| {
            ui.spacing_mut().button_padding.y = 1.0;
            ui.add(Slider::new(&mut settings.popout.opacity, 30..=100).suffix(" %").text(t("Opacity")))
        });
        let opacity = opacity.inner;
        self.popout_spot("opacity", &opacity);
        ui.add(quiet(t("Lets you see what is behind a small window.")));
        let corner = switch(ui, &mut settings.popout.corner, t("Snap to the edges of the screen"));
        self.popout_spot("corner", &corner);
        ui.add(quiet(t("A small window that is dropped near an edge or a corner sticks to it.")));

        section(ui, t("Over which programs"));
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = ROW;
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Stay on top of"));
                for (mode, name, text) in [(PopoutMode::Except, "except", t("Everything except")), (PopoutMode::Only, "only", t("Only"))] {
                    let choice = ui.add(Button::new(text).selected(settings.popout.mode == mode));
                    self.popout_spot(name, &choice);
                    if choice.clicked() {
                        settings.popout.mode = mode;
                    }
                }
            });
        });
        ui.add(quiet(t("When a program they should not cover comes to the front, small windows go behind it and stay in front of the rest.")));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(t("Refresh")).clicked() {
                    self.features.popout.asked = false;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(t("Programs that are open now and those you have chosen")).color(look.quiet).size(12.5)).truncate());
                });
            });
        });
        self.draw_programs(ui, settings);

        ui.add_space(8.0);
        ui.label(t("Another program"));
        ui.add(quiet(t("Name of its file, for example game.exe.")));
        let mut add = false;
        ui.horizontal(|ui| {
            field(&look).show(ui, |ui| {
                let edit = ui.add(TextEdit::singleline(&mut self.features.popout.typed).frame(Frame::NONE).desired_width(220.0).hint_text("game.exe"));
                self.popout_spot("file", &edit);
                add |= edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
            let button = ui.button(t("Add"));
            self.popout_spot("add", &button);
            add |= button.clicked();
        });
        if add {
            let file = program_file(&self.features.popout.typed);
            self.features.popout.wrong = file.is_none();
            if let Some(file) = file {
                self.features.popout.typed.clear();
                if !settings.popout.apps.contains(&file) {
                    settings.popout.apps.push(file);
                }
            }
        }
        if self.features.popout.wrong {
            ui.label(RichText::new(t("Write the name of the file, for example game.exe.")).color(look.danger));
        }
    }

    fn draw_programs(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        let Some(mut programs) = self.features.popout.programs.clone() else {
            return;
        };
        for file in &settings.popout.apps {
            if !programs.iter().any(|program| program.file == *file) {
                programs.push(Program { file: file.clone(), title: String::new() });
            }
        }
        if programs.is_empty() {
            ui.label(RichText::new(t("No other program is open.")).color(look.quiet));
        }
        for program in &programs {
            self.fonts.for_text(ui.ctx(), &program.title);
            let mut chosen = settings.popout.apps.contains(&program.file);
            ui.horizontal(|ui| {
                let row = switch(ui, &mut chosen, &program.file);
                self.popout_spot(&format!("program {}", program.file), &row);
                let note = if program.title.is_empty() { t("not open") } else { &program.title };
                ui.add(Label::new(RichText::new(note).color(look.quiet).size(12.5)).truncate());
                if row.changed() {
                    settings.popout.apps.retain(|file| *file != program.file);
                    if chosen {
                        settings.popout.apps.push(program.file.clone());
                    }
                }
            });
        }
    }

    pub fn obey_small(&mut self, number: usize, click: Option<[f32; 2]>, key: Option<String>, shot: Option<PathBuf>) {
        let Some((tab, index)) = self.features.popout.small.get(number).and_then(|small| Some((small.tab, self.place(small.tab)?))) else {
            remote::answer(&json!({ "error": "no small window" }));
            return;
        };
        if let Some(place) = click {
            let pointer = Pos2::from(place);
            self.small_input(number, egui::Event::PointerMoved(pointer));
            self.small_moved(number, index, pointer);
            self.redraw_small(number);
            for pressed in [true, false] {
                if self.features.popout.small.get(number).is_none_or(|small| small.tab != tab) {
                    break;
                }
                self.small_input(number, egui::Event::PointerButton { pos: pointer, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
                self.small_button(number, index, MouseButton::Primary, pressed);
                self.redraw_small(number);
            }
        }
        if let Some((code, held)) = key.as_deref().and_then(keys::parse) {
            let name = format!("{code:?}");
            let sign = name.parse().map(Key::Named).unwrap_or_else(|_| Key::Character(name.trim_start_matches("Key").to_lowercase()));
            self.held = held;
            for state in [KeyState::Down, KeyState::Up] {
                if self.features.popout.small.get(number).is_some_and(|small| small.tab == tab) {
                    let event = KeyboardEvent::new_without_event(state, sign.clone(), code, Location::Standard, held, false, false);
                    self.small_key(number, index, code, event, state == KeyState::Down);
                }
            }
            self.held = Modifiers::empty();
        }
        match shot {
            Some(_) if self.features.popout.small.get(number).is_none_or(|small| small.tab != tab) => remote::answer(&json!({ "error": "the small window is closed" })),
            Some(path) => {
                self.features.popout.small[number].shot = Some(path);
                self.redraw_small(number);
            }
            None => remote::answer(&json!({ "done": true })),
        }
    }

    fn small_input(&mut self, at: usize, event: egui::Event) {
        if let Some(egui) = &mut self.features.popout.small[at].egui {
            egui.egui_winit.egui_input_mut().events.push(event);
        }
    }

    pub fn popout_facts(&self) -> Value {
        let state = &self.features.popout;
        let small: Vec<Value> = state
            .small
            .iter()
            .map(|small| {
                let spots: serde_json::Map<String, Value> = small.spots.iter().map(|(name, place)| ((*name).to_owned(), json!(place))).collect();
                json!({
                    "tab": small.tab, "kind": format!("{:?}", small.kind).to_lowercase(), "place": small.place(), "size": [small.size().x, small.size().y], "lost": small.lost,
                    "paused": small.paused, "ratio": small.ratio, "bar": small.shows_bar(), "frames": small.frames, "full": small.full, "picture": small.picture.is_some(), "spots": spots,
                })
            })
            .collect();
        let spots: serde_json::Map<String, Value> = state.spots.iter().map(|(name, place)| (name.clone(), json!(place))).collect();
        let popout = &self.settings.popout;
        json!({ "corner": popout.corner, "opacity": popout.opacity, "mode": popout.mode, "apps": popout.apps, "small": small, "picking": state.picking.is_some(), "last": state.last, "wrong": state.wrong, "spots": spots })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: [i32; 4] = [0, 0, 1920, 1040];

    #[test]
    fn small_windows_stick_to_near_edges() {
        assert_eq!(snapped([20, 500, 440, 248], WORK, 12, 40), [12, 500]);
        assert_eq!(snapped([1470, 770, 440, 248], WORK, 12, 40), [1468, 780]);
        assert_eq!(snapped([600, 400, 440, 248], WORK, 12, 40), [600, 400]);
        assert_eq!(snapped([-300, 1200, 440, 248], WORK, 12, 40), [12, 780]);
    }

    #[test]
    fn a_new_small_window_finds_a_free_place() {
        assert_eq!(place_for([440, 248], WORK, None, &[], 12), [1468, 780]);
        assert_eq!(place_for([440, 248], WORK, Some([12, 12, 300, 200]), &[], 12), [12, 12]);
        assert_eq!(place_for([440, 248], WORK, None, &[[1468, 780, 440, 248]], 12), [1468, 520]);
        assert_eq!(place_for([440, 248], WORK, Some([5000, 5000, 440, 248]), &[], 12), [1468, 780]);
    }

    #[test]
    fn the_list_says_what_is_covered() {
        let files = ["game.exe".to_owned()];
        assert!(!covers(PopoutMode::Except, &files, "game.exe") && covers(PopoutMode::Except, &files, "code.exe"));
        assert!(covers(PopoutMode::Only, &files, "game.exe") && !covers(PopoutMode::Only, &files, "code.exe"));
        assert!(!covers(PopoutMode::Never, &files, "game.exe"));
    }

    #[test]
    fn only_program_files_are_taken() {
        assert_eq!(program_file(" \"C:\\Games\\Game.EXE\" ").as_deref(), Some("game.exe"));
        assert_eq!(program_file("game").as_deref(), Some("game.exe"));
        assert_eq!(program_file("game.txt"), None);
        assert_eq!(program_file("  "), None);
        assert_eq!(program_file("a*b.exe"), None);
    }

    #[test]
    fn edges_are_found() {
        let size = vec2(400.0, 300.0);
        assert_eq!(edge_at(pos2(1.0, 1.0), size), Some(ResizeDirection::NorthWest));
        assert_eq!(edge_at(pos2(399.0, 150.0), size), Some(ResizeDirection::East));
        assert_eq!(edge_at(pos2(200.0, 150.0), size), None);
    }
}
