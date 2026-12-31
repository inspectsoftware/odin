use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{BufReader, ErrorKind, Result};
use std::os::windows::io::{AsHandle, AsRawHandle};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use egui::TextureId;
use egui_glow::Painter;
use egui_glow::glow::{self, HasContext};
use mozangle::egl::ffi as egl;
use odin_link::{Button, Edit, FOLDER, Held, Input, KeyStage, LINKED, News, Order, PROGRAM, PageId, Setup, Size};
use servo::{
    ClipboardAction, Code, CompositionState, ImeEvent, InputEvent, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton, MouseButtonAction, NamedKey,
    WebViewPoint,
};
use windows_sys::Win32::System::Threading::TerminateProcess;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW};
use winit::keyboard::PhysicalKey;
use winit::platform::scancode::PhysicalKeyExtScancode;

const D3D_TEXTURE_2D_SHARE_HANDLE_ANGLE: egl::types::EGLenum = 0x3200;
const SAME_PLACE: i32 = 4;
const LONGEST_END: Duration = Duration::from_secs(20);

pub enum Event {
    News(News),
    Gone,
}

impl std::fmt::Debug for Event {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to.write_str(if matches!(self, Self::Gone) { "Gone" } else { "News" })
    }
}

pub struct Link {
    pub run: u64,
    pub ready: Cell<bool>,
    orders: RefCell<Option<Sender<Order>>>,
    stays: Cell<Option<Sender<()>>>,
    pub over: Cell<Option<Receiver<()>>>,
}

pub fn program() -> PathBuf {
    std::env::var_os("ODIN_FALLBACK").filter(|_| std::env::var_os("ODIN_TEST").is_some()).map(PathBuf::from).unwrap_or_else(|| {
        let folder = std::env::current_exe().ok().and_then(|odin| odin.parent().map(Path::to_owned)).unwrap_or_default();
        folder.join(FOLDER).join(PROGRAM)
    })
}

impl Link {
    pub fn start(run: u64, before: Option<Receiver<()>>, setup: Setup, tell: impl Fn(Event) -> bool + Send + 'static) -> Result<Rc<Self>> {
        let program = program();
        std::fs::metadata(&program)?;
        let (orders, queue) = channel::<Order>();
        let (stays, leaves) = channel();
        let (ended, over) = channel();
        std::thread::spawn(move || {
            if let Some(before) = before {
                let _ = before.recv();
            }
            let _ = serve(&program, queue, leaves, &tell);
            drop(ended);
            tell(Event::Gone);
        });
        let link = Self { run, ready: Cell::new(false), orders: RefCell::new(Some(orders)), stays: Cell::new(Some(stays)), over: Cell::new(Some(over)) };
        link.tell(Order::Setup(setup));
        Ok(Rc::new(link))
    }

    pub fn tell(&self, order: Order) {
        if let Some(orders) = &*self.orders.borrow() {
            let _ = orders.send(order);
        }
    }

    pub fn end(&self) {
        self.tell(Order::Quit);
        self.orders.take();
        self.stays.take();
    }
}

fn serve(program: &Path, queue: Receiver<Order>, leaves: Receiver<()>, tell: &impl Fn(Event) -> bool) -> Result<()> {
    let mut child = Command::new(program)
        .arg(format!("--{LINKED}"))
        .current_dir(program.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let process = child.as_handle().try_clone_to_owned()?;
    let (mut mouth, ear) = child.stdin.take().zip(child.stdout.take()).ok_or(ErrorKind::BrokenPipe)?;
    let (_ended, end) = channel::<()>();
    std::thread::spawn(move || {
        for order in queue {
            if odin_link::write(&mut mouth, &order).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        let _ = leaves.recv();
        if end.recv_timeout(LONGEST_END) == Err(RecvTimeoutError::Timeout) {
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        }
    });
    let mut ear = BufReader::new(ear);
    loop {
        match odin_link::read::<News>(&mut ear) {
            Ok(Some(news)) => {
                if !tell(Event::News(news)) {
                    break;
                }
            }
            Err(error) if error.kind() == ErrorKind::InvalidData => {}
            _ => break,
        }
    }
    child.wait().map(drop)
}

pub struct Question {
    link: Rc<Link>,
    request: u64,
}

impl Question {
    pub fn new(link: &Rc<Link>, request: u64) -> Self {
        Self { link: link.clone(), request }
    }

    pub fn is(&self, request: u64) -> bool {
        self.request == request
    }

    pub fn answer(self, yes: bool, text: &str) {
        self.link.tell(Order::Answer { request: self.request, yes, text: text.to_owned() });
    }

    pub fn sign_in(self, name: String, password: String) {
        self.link.tell(Order::Login { request: self.request, name: Some(name), password });
    }

    pub fn files(self, paths: &[PathBuf]) {
        let paths = paths.iter().map(|path| path.to_string_lossy().into_owned()).collect();
        self.link.tell(Order::Files { request: self.request, paths });
    }

    pub fn save(self, path: &Path) {
        self.link.tell(Order::Save { request: self.request, path: Some(path.to_string_lossy().into_owned()) });
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        self.link.tell(Order::Refuse { request: self.request });
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub period: u32,
    pub slot: u32,
    pub stamp: u64,
    pub texture: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy)]
struct Press {
    button: Button,
    x: i32,
    y: i32,
    at: Instant,
    count: i32,
}

pub struct Page {
    pub id: PageId,
    link: Rc<Link>,
    size: Cell<Size>,
    shown: Cell<bool>,
    period: Cell<u32>,
    pub focused: Cell<bool>,
    pub back: Cell<bool>,
    pub forward: Cell<bool>,
    pub cursor: RefCell<String>,
    pub typing: Cell<bool>,
    pub caret: Cell<Option<[i32; 4]>>,
    pressed: Cell<[bool; 3]>,
    last: Cell<Option<Press>>,
    next: Cell<Option<Frame>>,
    seen: Cell<Option<Frame>>,
    over: Cell<Option<Frame>>,
}

impl Page {
    fn new(link: Rc<Link>, id: PageId, size: Size, shown: bool) -> Self {
        Self {
            id,
            link,
            size: Cell::new(size),
            shown: Cell::new(shown),
            period: Cell::default(),
            focused: Cell::default(),
            back: Cell::default(),
            forward: Cell::default(),
            cursor: RefCell::default(),
            typing: Cell::default(),
            caret: Cell::default(),
            pressed: Cell::default(),
            last: Cell::default(),
            next: Cell::default(),
            seen: Cell::default(),
            over: Cell::default(),
        }
    }

    pub fn open(link: Rc<Link>, id: PageId, url: &str, size: Size, shown: bool, muted: bool, zoom: f32, early: String) -> Self {
        link.tell(Order::Open { page: id, url: url.to_owned(), size, shown, muted, zoom: zoom.into(), early });
        Self::new(link, id, size, shown)
    }

    pub fn adopt(link: Rc<Link>, id: PageId, size: Size) -> Self {
        Self::new(link, id, size, true)
    }

    pub fn tell(&self, order: Order) {
        self.link.tell(order);
    }

    pub fn resize(&self, size: Size) {
        if self.size.replace(size) != size {
            self.tell(Order::Resize { page: self.id, size });
        }
    }

    pub fn size(&self) -> Size {
        self.size.get()
    }

    pub fn show(&self, shown: bool) {
        if self.shown.replace(shown) != shown {
            if !shown {
                self.next.take();
                self.seen.take();
                self.over.take();
            } else {
                self.period.set(self.period.get() + 1);
            }
            self.tell(Order::Show { page: self.id, shown, period: self.period.get() });
        }
    }

    pub fn focus(&self, focused: bool) {
        if self.focused.replace(focused) != focused {
            self.tell(Order::Focus { page: self.id, focused });
        }
    }

    pub fn typing_place(&self) -> Option<servo::DeviceIntRect> {
        let [x, y, width, height] = self.caret.get().unwrap_or([0, 0, 1, 20]);
        let corner = servo::DeviceIntPoint::new(x, y);
        self.typing.get().then(|| servo::DeviceIntRect::from_origin_and_size(corner, servo::DeviceIntSize::new(width, height)))
    }

    fn used(&self, frame: Frame) {
        self.tell(Order::Used { page: self.id, slot: frame.slot, stamp: frame.stamp });
    }

    pub fn painted(&self, frame: Frame) -> bool {
        if !self.shown.get() || frame.period != self.period.get() {
            self.used(frame);
            return false;
        }
        if let Some(old) = self.next.replace(Some(frame)) {
            self.used(old);
        }
        true
    }

    pub fn turn(&self) -> Option<Frame> {
        if let Some(old) = self.over.take() {
            self.used(old);
        }
        if let Some(next) = self.next.take() {
            self.over.set(self.seen.replace(Some(next)));
        }
        self.seen.get()
    }

    fn held(&self, keys: Modifiers) -> Held {
        let [left, middle, right] = self.pressed.get();
        Held {
            shift: keys.contains(Modifiers::SHIFT),
            control: keys.contains(Modifiers::CONTROL),
            alt: keys.contains(Modifiers::ALT),
            left,
            middle,
            right,
            ..Held::default()
        }
    }

    fn give(&self, input: Input) {
        self.tell(Order::Input { page: self.id, input });
    }

    pub fn input(&self, event: InputEvent, keys: Modifiers) {
        let place = |point: WebViewPoint| match point {
            WebViewPoint::Device(point) => (point.x.round() as i32, point.y.round() as i32),
            WebViewPoint::Page(point) => (point.x.round() as i32, point.y.round() as i32),
        };
        match event {
            InputEvent::MouseMove(event) => {
                let (x, y) = place(event.point);
                self.give(Input::Move { x, y, held: self.held(keys) });
            }
            InputEvent::MouseLeftViewport(_) => self.give(Input::Leave),
            InputEvent::MouseButton(event) => {
                let (x, y) = place(event.point);
                self.press(event.button, event.action == MouseButtonAction::Down, x, y, keys);
            }
            InputEvent::Wheel(event) => {
                let (x, y) = place(event.point);
                self.give(Input::Wheel { x, y, dx: event.delta.x.round() as i32, dy: event.delta.y.round() as i32, held: self.held(keys) });
            }
            InputEvent::Keyboard(event) => {
                for input in key_input(&event, self.held(event.event.modifiers)) {
                    self.give(input);
                }
            }
            InputEvent::Ime(ImeEvent::Composition(event)) => match event.state {
                CompositionState::Start => {}
                CompositionState::Update if event.data.is_empty() => self.give(Input::CancelCompose),
                CompositionState::Update => {
                    let end = event.data.encode_utf16().count() as u32;
                    self.give(Input::Compose { text: event.data, from: end, to: end });
                }
                CompositionState::End if event.data.is_empty() => self.give(Input::CancelCompose),
                CompositionState::End => self.give(Input::Commit { text: event.data }),
            },
            InputEvent::EditingAction(action) => self.edit(match action {
                ClipboardAction::Copy => Edit::Copy,
                ClipboardAction::Cut => Edit::Cut,
                ClipboardAction::Paste => Edit::Paste,
            }),
            _ => {}
        }
    }

    pub fn edit(&self, edit: Edit) {
        self.tell(Order::Edit { page: self.id, edit });
    }

    fn press(&self, button: MouseButton, down: bool, x: i32, y: i32, keys: Modifiers) {
        let (button, index) = match button {
            MouseButton::Primary => (Button::Left, 0),
            MouseButton::Auxiliary => (Button::Middle, 1),
            MouseButton::Secondary => (Button::Right, 2),
            _ => return,
        };
        let mut pressed = self.pressed.get();
        pressed[index] = down;
        self.pressed.set(pressed);
        if down {
            let quick = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
            let count = match self.last.get() {
                Some(last)
                    if last.button == button && last.at.elapsed() < quick && (last.x - x).abs() <= SAME_PLACE && (last.y - y).abs() <= SAME_PLACE =>
                {
                    last.count % 3 + 1
                }
                _ => 1,
            };
            self.last.set(Some(Press { button, x, y, at: Instant::now(), count }));
        }
        let count = self.last.get().map_or(1, |last| last.count);
        self.give(Input::Press { x, y, button, down, count, held: self.held(keys) });
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.tell(Order::Close { page: self.id });
    }
}

fn scan_codes() -> &'static HashMap<String, u32> {
    static CODES: OnceLock<HashMap<String, u32>> = OnceLock::new();
    CODES.get_or_init(|| {
        (0..0x80)
            .chain(0xE000..0xE080)
            .filter_map(|scan| match PhysicalKey::from_scancode(scan) {
                PhysicalKey::Code(code) => Some((format!("{code:?}").replace("Super", "Meta"), scan)),
                PhysicalKey::Unidentified(_) => None,
            })
            .collect()
    })
}

fn virtual_key(key: &Key, code: Code, location: Location, scan: u32) -> i32 {
    let digit = match key {
        Key::Character(text) if location == Location::Numpad => text.chars().next().and_then(|letter| letter.to_digit(10)),
        _ => None,
    };
    if let Some(digit) = digit {
        return 0x60 + digit as i32;
    }
    match unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX) } {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        0x2E if code == Code::NumpadDecimal && matches!(key, Key::Character(_)) => 0x6E,
        known => known as i32,
    }
}

fn key_input(event: &KeyboardEvent, held: Held) -> Vec<Input> {
    let event = &event.event;
    let scan = scan_codes().get(&format!("{:?}", event.code)).copied().unwrap_or(0);
    let held = Held { keypad: event.location == Location::Numpad, repeat: event.repeat, ..held };
    let up = event.state == KeyState::Up;
    let code = virtual_key(&event.key, event.code, event.location, scan);
    let mut native = 1 | (scan & 0xFF) << 16 | u32::from(scan > 0xFF) << 24 | u32::from(held.alt) << 29;
    if up {
        native |= 3 << 30;
    }
    let key = |stage, letter, held| Input::Key { stage, code, native: native as i32, letter, held };
    let mut inputs = vec![key(if up { KeyStage::Up } else { KeyStage::Down }, 0, held)];
    if !up {
        let letters: Vec<u16> = match &event.key {
            Key::Character(text) if held.control == held.alt => text.encode_utf16().collect(),
            Key::Named(NamedKey::Enter) => vec![13],
            Key::Named(NamedKey::Tab) => vec![9],
            Key::Named(NamedKey::Backspace) => vec![8],
            Key::Named(NamedKey::Escape) => vec![27],
            _ => Vec::new(),
        };
        let written = Held { control: held.control && !held.alt, alt: false, ..held };
        inputs.extend(letters.into_iter().map(|letter| key(KeyStage::Text, letter, written)));
    }
    inputs
}

struct Picture {
    frame: Frame,
    display: egl::types::EGLDisplay,
    surface: egl::types::EGLSurface,
    texture: TextureId,
}

#[derive(Default)]
pub struct Pictures {
    known: HashMap<(PageId, u32), Picture>,
}

impl Pictures {
    pub fn show(&mut self, painter: &mut Painter, page: PageId, frame: Frame) -> Option<TextureId> {
        let place = (page, frame.slot);
        if self.known.get(&place).is_some_and(|picture| picture.frame != frame)
            && let Some(old) = self.known.remove(&place)
        {
            old.close(painter);
        }
        if !self.known.contains_key(&place) {
            self.known.insert(place, Picture::open(painter, frame)?);
        }
        self.known.get(&place).map(|picture| picture.texture)
    }

    pub fn keep(&mut self, painter: &mut Painter, wanted: impl Fn(PageId) -> bool) {
        for (_, picture) in self.known.extract_if(|(page, _), _| !wanted(*page)) {
            picture.close(painter);
        }
    }
}

impl Picture {
    fn open(painter: &mut Painter, frame: Frame) -> Option<Self> {
        let wishes = [
            egl::BIND_TO_TEXTURE_RGBA,
            1,
            egl::SURFACE_TYPE,
            egl::PBUFFER_BIT,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES2_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::ALPHA_SIZE,
            8,
            egl::NONE,
        ]
        .map(|value| value as i32);
        let shape = [
            egl::WIDTH,
            frame.width,
            egl::HEIGHT,
            frame.height,
            egl::TEXTURE_FORMAT,
            egl::TEXTURE_RGBA,
            egl::TEXTURE_TARGET,
            egl::TEXTURE_2D,
            egl::NONE,
        ]
        .map(|value| value as i32);
        let gl = painter.gl().clone();
        unsafe {
            let display = egl::GetCurrentDisplay();
            let (mut config, mut found) = (std::ptr::null(), 0);
            if egl::ChooseConfig(display, wishes.as_ptr(), &mut config, 1, &mut found) == egl::FALSE || found == 0 {
                return None;
            }
            let handle = frame.texture as usize as *mut c_void;
            let surface = egl::CreatePbufferFromClientBuffer(display, D3D_TEXTURE_2D_SHARE_HANDLE_ANGLE, handle, config, shape.as_ptr());
            if surface == egl::NO_SURFACE {
                return None;
            }
            let texture = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            let bound = egl::BindTexImage(display, surface, egl::BACK_BUFFER as i32) != egl::FALSE;
            gl.bind_texture(glow::TEXTURE_2D, None);
            if !bound {
                gl.delete_texture(texture);
                egl::DestroySurface(display, surface);
                return None;
            }
            Some(Self { frame, display, surface, texture: painter.register_native_texture(texture) })
        }
    }

    fn close(self, painter: &mut Painter) {
        unsafe {
            egl::ReleaseTexImage(self.display, self.surface, egl::BACK_BUFFER as i32);
            painter.free_texture(self.texture);
            egl::DestroySurface(self.display, self.surface);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, code: Code, location: Location, keys: Modifiers) -> Vec<Input> {
        let event = KeyboardEvent::new_without_event(KeyState::Down, key, code, location, keys, false, false);
        key_input(&event, Held { control: keys.contains(Modifiers::CONTROL), alt: keys.contains(Modifiers::ALT), ..Held::default() })
    }

    fn facts(inputs: &[Input]) -> Vec<(KeyStage, i32, u16)> {
        inputs
            .iter()
            .map(|input| match input {
                Input::Key { stage, code, letter, .. } => (*stage, *code, *letter),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn keys_speak_the_language_of_windows() {
        let none = Modifiers::empty();
        let enter = press(Key::Named(NamedKey::Enter), Code::Enter, Location::Standard, none);
        assert_eq!(facts(&enter), [(KeyStage::Down, 0x0D, 0), (KeyStage::Text, 0x0D, 13)]);
        let left = press(Key::Named(NamedKey::ArrowLeft), Code::ArrowLeft, Location::Standard, none);
        assert_eq!(facts(&left), [(KeyStage::Down, 0x25, 0)]);
        assert!(matches!(left[0], Input::Key { native, .. } if native >> 24 & 1 == 1));
        let seven = press(Key::Character("7".into()), Code::Numpad7, Location::Numpad, none);
        assert_eq!(facts(&seven), [(KeyStage::Down, 0x67, 0), (KeyStage::Text, 0x67, 55)]);
        let shift = press(Key::Named(NamedKey::Shift), Code::ShiftLeft, Location::Left, none);
        assert_eq!(facts(&shift), [(KeyStage::Down, 0x10, 0)]);
    }

    #[test]
    fn shortcuts_write_nothing_and_alt_graph_does() {
        let (control, alt) = (Modifiers::CONTROL, Modifiers::ALT);
        assert_eq!(facts(&press(Key::Character("a".into()), Code::KeyA, Location::Standard, control)).len(), 1);
        assert_eq!(facts(&press(Key::Character("a".into()), Code::KeyA, Location::Standard, alt)).len(), 1);
        let at = press(Key::Character("@".into()), Code::KeyQ, Location::Standard, control | alt);
        assert_eq!(facts(&at)[1].2, 64);
        assert!(matches!(at[1], Input::Key { held: Held { control: false, alt: false, .. }, .. }));
        assert_eq!(press(Key::Character("😀".into()), Code::Unidentified, Location::Standard, Modifiers::empty()).len(), 3);
    }
}
