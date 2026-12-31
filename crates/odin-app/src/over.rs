use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
    HWND_TOPMOST, IsWindowVisible, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

const CLOAKED: u32 = 14;
const STORE_FRAME: &str = "ApplicationFrameWindow";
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

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub file: String,
    pub title: String,
}

pub enum Front {
    Own,
    Shell,
    Program(isize, String),
}

fn handle(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

fn text(read: impl Fn(*mut u16, i32) -> i32) -> String {
    let mut letters = [0u16; 512];
    let length = read(letters.as_mut_ptr(), letters.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&letters[..length])
}

fn class_of(window: HWND) -> String {
    text(|letters, most| unsafe { GetClassNameW(window, letters, most) })
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    process
}

fn file_of(window: HWND) -> Option<String> {
    let mut owner = window;
    if class_of(window) == STORE_FRAME {
        let class: Vec<u16> = "Windows.UI.Core.CoreWindow".encode_utf16().chain([0]).collect();
        let inner = unsafe { FindWindowExW(window, std::ptr::null_mut(), class.as_ptr(), std::ptr::null()) };
        if !inner.is_null() {
            owner = inner;
        }
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_of(owner)) };
    if process.is_null() {
        return None;
    }
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    let found = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) } != 0;
    unsafe { CloseHandle(process) };
    let path = String::from_utf16_lossy(&path[..length as usize]);
    found.then(|| path.rsplit('\\').next().unwrap_or(&path).to_lowercase())
}

fn is_program(window: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(window, CLOAKED, (&raw mut cloaked).cast(), 4);
        IsWindowVisible(window) != 0
            && cloaked == 0
            && GetWindow(window, GW_OWNER).is_null()
            && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
            && process_of(window) != std::process::id()
            && !SHELL.contains(&&*class_of(window))
    }
}

pub fn programs() -> Vec<Program> {
    unsafe extern "system" fn found(window: HWND, list: LPARAM) -> i32 {
        unsafe { (*(list as *mut Vec<HWND>)).push(window) };
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(found), &raw mut windows as LPARAM) };
    let mut programs: Vec<Program> = Vec::new();
    for window in windows.into_iter().filter(|window| is_program(*window)) {
        let title = text(|letters, most| unsafe { GetWindowTextW(window, letters, most) });
        if !title.is_empty()
            && let Some(file) = file_of(window)
            && !programs.iter().any(|program| program.file == file)
        {
            programs.push(Program { file, title });
        }
    }
    programs.sort_by(|a, b| a.file.cmp(&b.file));
    programs
}

pub fn front() -> Front {
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() || SHELL.contains(&&*class_of(window)) {
        return Front::Shell;
    }
    if process_of(window) == std::process::id() {
        return Front::Own;
    }
    file_of(window).map_or(Front::Shell, |file| Front::Program(window as isize, file))
}

pub fn put_behind(window: &Window, other: Option<isize>) {
    if let Some(window) = handle(window) {
        let after = other.map_or(HWND_TOPMOST, |other| other as HWND);
        unsafe { SetWindowPos(window, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

pub fn see_through(window: &Window, opacity: u8) {
    if let Some(window) = handle(window) {
        unsafe {
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            let layered = style as u32 & WS_EX_LAYERED != 0;
            if !layered && opacity < 100 {
                SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
            }
            if layered || opacity < 100 {
                SetLayeredWindowAttributes(window, 0, (u32::from(opacity.min(100)) * 255 / 100) as u8, LWA_ALPHA);
            }
        }
    }
}
