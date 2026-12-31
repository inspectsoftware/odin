use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetWindowRgnBox, HDC, HMONITOR};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetLayeredWindowAttributes, GetTopWindow, GetWindow,
    GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST, IsIconic, IsWindowVisible, LWA_ALPHA,
    LWA_COLORKEY, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

use crate::process::file_of;
use crate::wide;

pub type Window = isize;

const MOST_WINDOWS: usize = 5000;
const LONGEST_NAME: usize = 256;
const BIGGEST_DESCRIPTION: u32 = 1 << 20;
const SHELL: [&str; 8] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
    "TaskListThumbnailWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl From<RECT> for Area {
    fn from(RECT { left, top, right, bottom }: RECT) -> Self {
        Self { left, top, right, bottom }
    }
}

impl Area {
    fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    fn common(&self, other: &Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    fn without(self, cover: &Self) -> impl Iterator<Item = Self> {
        let hidden = self.common(cover);
        let parts = if hidden.is_empty() {
            [Some(self), None, None, None]
        } else {
            [
                Some(Self { bottom: hidden.top, ..self }),
                Some(Self { top: hidden.bottom, ..self }),
                Some(Self { right: hidden.left, top: hidden.top, bottom: hidden.bottom, ..self }),
                Some(Self { left: hidden.right, top: hidden.top, bottom: hidden.bottom, ..self }),
            ]
        };
        parts.into_iter().flatten().filter(|part| !part.is_empty())
    }
}

fn something_shows(target: &Area, screens: &[Area], covers: &[Area]) -> bool {
    let start: Vec<Area> = screens.iter().map(|screen| target.common(screen)).filter(|part| !part.is_empty()).collect();
    let left = covers.iter().fold(start, |left, cover| left.into_iter().flat_map(|part| part.without(cover)).collect());
    !left.is_empty()
}

unsafe extern "system" fn add_screen(_: HMONITOR, _: HDC, area: *mut RECT, found: LPARAM) -> i32 {
    unsafe { (*(found as *mut Vec<Area>)).push((*area).into()) };
    1
}

fn screens() -> Vec<Area> {
    let mut found = Vec::<Area>::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add_screen), &raw mut found as LPARAM) };
    found
}

fn handle(window: Window) -> HWND {
    window as HWND
}

fn order(from: Option<Window>) -> impl Iterator<Item = Window> {
    let next = |window: Window| unsafe { GetWindow(handle(window), GW_HWNDNEXT) } as Window;
    let first = from.map_or_else(|| unsafe { GetTopWindow(std::ptr::null_mut()) } as Window, next);
    std::iter::successors(Some(first), move |window| Some(next(*window))).take_while(|window| *window != 0).take(MOST_WINDOWS)
}

fn attribute<T: Copy>(window: Window, kind: i32, mut value: T) -> Option<T> {
    let result = unsafe { DwmGetWindowAttribute(handle(window), kind as u32, (&raw mut value).cast(), size_of::<T>() as u32) };
    (result >= 0).then_some(value)
}

fn style(window: Window) -> u32 {
    (unsafe { GetWindowLongW(handle(window), GWL_EXSTYLE) }) as u32
}

pub fn is_shown(window: Window) -> bool {
    let open = unsafe { IsWindowVisible(handle(window)) != 0 && IsIconic(handle(window)) == 0 };
    open && attribute(window, DWMWA_CLOAKED, 0_u32).unwrap_or(0) == 0
}

fn is_solid(window: Window) -> bool {
    let style = style(window);
    if style & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW) != 0 {
        return false;
    }
    if unsafe { GetWindowRgnBox(handle(window), &mut RECT::default()) } != 0 {
        return false;
    }
    if style & WS_EX_LAYERED == 0 {
        return true;
    }
    let (mut key, mut alpha, mut flags) = (0, 0, 0);
    let known = unsafe { GetLayeredWindowAttributes(handle(window), &mut key, &mut alpha, &mut flags) } != 0;
    known && flags & LWA_COLORKEY == 0 && (flags & LWA_ALPHA == 0 || alpha == u8::MAX)
}

fn area(window: Window) -> Option<Area> {
    attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, RECT::default()).map(Area::from)
}

pub fn is_in_sight(window: Window) -> bool {
    if !is_shown(window) {
        return false;
    }
    let Some(target) = area(window) else { return true };
    let mut covers = Vec::new();
    for above in order(None) {
        if above == window {
            return something_shows(&target, &screens(), &covers);
        }
        if is_shown(above) && is_solid(above) {
            covers.extend(area(above).filter(|cover| !cover.common(&target).is_empty()));
        }
    }
    true
}

pub fn foreground() -> Window {
    (unsafe { GetForegroundWindow() }) as Window
}

pub fn is_topmost(window: Window) -> bool {
    style(window) & WS_EX_TOPMOST != 0
}

fn text(read: impl FnOnce(*mut u16, i32) -> i32) -> String {
    let mut text = [0_u16; LONGEST_NAME];
    let length = read(text.as_mut_ptr(), LONGEST_NAME as i32);
    String::from_utf16_lossy(&text[..usize::try_from(length).unwrap_or(0).min(LONGEST_NAME)])
}

fn class_of(window: Window) -> String {
    text(|to, size| unsafe { GetClassNameW(handle(window), to, size) })
}

pub fn title_of(window: Window) -> String {
    text(|to, size| unsafe { GetWindowTextW(handle(window), to, size) })
}

pub fn process_of(window: Window) -> u32 {
    let inner = if class_of(window) == "ApplicationFrameWindow" {
        unsafe { FindWindowExW(handle(window), std::ptr::null_mut(), wide("Windows.UI.Core.CoreWindow").as_ptr(), std::ptr::null()) }
    } else {
        std::ptr::null_mut()
    };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(if inner.is_null() { handle(window) } else { inner }, &mut pid) };
    pid
}

pub fn is_shell(window: Window) -> bool {
    SHELL.contains(&class_of(window).as_str())
}

fn is_program(window: Window) -> bool {
    let plain = unsafe {
        IsWindowVisible(handle(window)) != 0 && GetWindowTextLengthW(handle(window)) > 0 && GetWindow(handle(window), GW_OWNER).is_null()
    };
    plain && style(window) & WS_EX_TOOLWINDOW == 0 && !is_shell(window)
}

fn resource<T>(data: &[u8], name: &str, read: impl FnOnce(&[u16]) -> Option<T>) -> Option<T> {
    let (mut at, mut length) = (std::ptr::null_mut(), 0);
    let found = unsafe { VerQueryValueW(data.as_ptr().cast(), wide(name).as_ptr(), &mut at, &mut length) } != 0;
    let start = (at as usize).checked_sub(data.as_ptr() as usize).filter(|_| found && !at.is_null())?;
    let (pairs, _) = data.get(start..)?.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().take(length as usize).map(|pair| u16::from_le_bytes(*pair)).collect();
    read(&units)
}

fn description(file: &Path) -> Option<String> {
    let name = wide(&file.to_string_lossy());
    let size = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut()) };
    if size == 0 || size > BIGGEST_DESCRIPTION {
        return None;
    }
    let mut data = vec![0_u8; size as usize];
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let language = resource(&data, r"\VarFileInfo\Translation", |units| Some(format!("{:04x}{:04x}", units.first()?, units.get(1)?)))?;
    let text = resource(&data, &format!(r"\StringFileInfo\{language}\FileDescription"), |units| {
        Some(String::from_utf16_lossy(units.split(|unit| *unit == 0).next()?).trim().to_owned())
    })?;
    (!text.is_empty()).then_some(text)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub exe: String,
    pub file: PathBuf,
    pub name: String,
}

impl Program {
    fn of(file: PathBuf) -> Option<Self> {
        let exe = exe_of(&file)?;
        let name = description(&file).or_else(|| Some(file.file_stem()?.to_string_lossy().into_owned()))?;
        Some(Self { exe, file, name })
    }
}

pub fn exe_of(file: &Path) -> Option<String> {
    Some(file.file_name()?.to_string_lossy().to_lowercase())
}

pub fn programs(without: u32) -> Vec<Program> {
    let mut found = Vec::<Program>::new();
    for window in order(None).filter(|window| is_program(*window)) {
        if unsafe { IsIconic(handle(window)) } == 0 && !is_shown(window) {
            continue;
        }
        let pid = process_of(window);
        if pid != without
            && let Some(file) = file_of(pid)
            && !exe_of(&file).is_some_and(|exe| found.iter().any(|program| program.exe == exe))
        {
            found.extend(Program::of(file));
        }
    }
    found
}

const IN_PLACE: u32 = SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE;

pub fn raise(window: Window) -> bool {
    (unsafe { SetWindowPos(handle(window), HWND_TOPMOST, 0, 0, 0, 0, IN_PLACE) }) != 0
}

pub fn tuck_behind(window: Window, front: Window) -> bool {
    let pid = process_of(front);
    let last = order(Some(front)).filter(|next| *next != window && is_shown(*next)).take_while(|next| process_of(*next) == pid).last();
    (unsafe { SetWindowPos(handle(window), handle(last.unwrap_or(front)), 0, 0, 0, 0, IN_PLACE) }) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area { left, top, right, bottom }
    }

    const SCREENS: [Area; 2] = [area(0, 0, 100, 100), area(100, 0, 200, 100)];

    #[test]
    fn a_window_is_hidden_when_others_cover_all_of_it() {
        let target = area(10, 10, 90, 90);
        assert!(something_shows(&target, &SCREENS, &[]));
        assert!(!something_shows(&target, &SCREENS, &[area(0, 0, 100, 100)]));
        assert!(!something_shows(&target, &SCREENS, &[area(0, 0, 50, 100), area(50, 0, 100, 100)]));
        assert!(something_shows(&target, &SCREENS, &[area(0, 0, 50, 100), area(51, 0, 100, 100)]));
        assert!(something_shows(&target, &SCREENS, &[area(20, 20, 80, 80)]));
        assert!(!something_shows(&target, &SCREENS, &[area(20, 20, 80, 80), area(0, 0, 100, 20), area(0, 80, 100, 100), area(0, 0, 20, 100), area(80, 0, 100, 100)]));
    }

    #[test]
    fn what_lies_outside_of_every_screen_is_not_seen() {
        assert!(!something_shows(&area(-32000, -32000, -31000, -31000), &SCREENS, &[]));
        assert!(!something_shows(&area(-50, 0, 40, 40), &SCREENS, &[area(0, 0, 40, 40)]));
        assert!(something_shows(&area(90, 0, 110, 40), &SCREENS, &[area(0, 0, 100, 100)]));
        assert!(!something_shows(&area(40, 40, 40, 90), &SCREENS, &[]));
    }

    #[test]
    fn a_window_that_does_not_exist_is_harmless() {
        assert!(!is_in_sight(0) && !is_in_sight(-7) && !is_topmost(-7) && !is_shell(-7));
        assert_eq!((title_of(-7), process_of(-7)), (String::new(), 0));
        assert!(!raise(-7) && !tuck_behind(-7, -8));
    }

    #[test]
    fn programs_have_names_of_their_own() {
        let system = std::env::var("SystemRoot").unwrap();
        let shell = Program::of(PathBuf::from(system).join("explorer.exe")).unwrap();
        assert_eq!(shell.exe, "explorer.exe");
        assert!(!shell.name.is_empty() && !shell.name.eq_ignore_ascii_case("explorer"));
        assert_eq!(description(Path::new("Cargo.toml")), None);
        let all = programs(std::process::id());
        for (at, program) in all.iter().enumerate() {
            assert!(program.exe.ends_with(".exe") && !program.name.is_empty());
            assert!(!all[..at].iter().any(|other| other.exe == program.exe));
        }
    }
}
