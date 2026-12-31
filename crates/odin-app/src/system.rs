use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::process::{Child, Command};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, ERROR_SHARING_VIOLATION, HWND, INVALID_HANDLE_VALUE, RECT, SYSTEMTIME};
use windows_sys::Win32::Globalization::GetDateFormatEx;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, GetCurrentProcess, OpenProcess, PROCESS_SYNCHRONIZE, TerminateProcess, WaitForSingleObject};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, LWA_ALPHA, SPI_GETCLIENTAREAANIMATION, SetLayeredWindowAttributes, SystemParametersInfoW};
use winit::platform::windows::MonitorHandleExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

const PATIENCE: Duration = Duration::from_secs(15);
const LONGEST_MESSAGE: u32 = 1 << 20;
const TAKEN: u8 = 1;
const PRIVATE: &str = "odin-private-";
const SURELY_ABANDONED: Duration = Duration::from_secs(60);

static TEMP: OnceLock<PathBuf> = OnceLock::new();

fn temp() -> &'static Path {
    TEMP.get_or_init(std::env::temp_dir)
}

pub enum Turn {
    Ours(File),
    HandedOver,
}

fn lock(folder: &Path) -> Result<Option<File>> {
    let opened = OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(folder.join("lock"));
    match opened {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => Ok(None),
        Err(error) => Err(error),
    }
}

fn pipe_name(folder: &Path) -> String {
    let mut hash = DefaultHasher::new();
    std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned()).hash(&mut hash);
    format!(r"\\.\pipe\odin-browser-{:016x}", hash.finish())
}

fn hand_over(folder: &Path, urls: &[String]) -> Result<()> {
    let mut pipe = OpenOptions::new().read(true).write(true).open(pipe_name(folder))?;
    let message = serde_json::to_vec(urls)?;
    pipe.write_all(&(message.len() as u32).to_le_bytes())?;
    pipe.write_all(&message)?;
    let mut answer = [0];
    pipe.read_exact(&mut answer)
}

fn receive(pipe: &mut File) -> Result<Vec<String>> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length).min(LONGEST_MESSAGE);
    let mut message = vec![0; length as usize];
    pipe.read_exact(&mut message)?;
    Ok(serde_json::from_slice(&message)?)
}

pub fn beside(name: &str) -> Option<String> {
    let file = std::env::current_exe().ok()?.with_file_name(name);
    file.is_file().then(|| url::Url::from_file_path(file).ok().map(String::from)).flatten()
}

pub fn take_turn(folder: &Path, urls: &[String]) -> Result<Turn> {
    let start = Instant::now();
    loop {
        if let Some(file) = lock(folder)? {
            return Ok(Turn::Ours(file));
        }
        let_others_come_forward();
        match hand_over(folder, urls) {
            Ok(()) => return Ok(Turn::HandedOver),
            Err(error) if start.elapsed() > PATIENCE => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

pub fn listen(folder: &Path, mut open: impl FnMut(Vec<String>) -> bool + Send + 'static) {
    let name: Vec<u16> = OsStr::new(&pipe_name(folder)).encode_wide().chain([0]).collect();
    std::thread::spawn(move || {
        let mut first = FILE_FLAG_FIRST_PIPE_INSTANCE;
        loop {
            let kind = PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            let pipe = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | first, kind, 16, 64, 65536, 0, std::ptr::null()) };
            if pipe == INVALID_HANDLE_VALUE {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            first = 0;
            let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) } != 0
                || Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32);
            let mut pipe = unsafe { File::from_raw_handle(pipe) };
            if connected
                && let Ok(urls) = receive(&mut pipe)
                && open(urls)
            {
                let _ = pipe.write_all(&[TAKEN]).and_then(|()| pipe.sync_all());
            }
        }
    });
}

pub fn tie_children() {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if !job.is_null() && SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) != 0 {
            AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}

pub fn start_apart(mut command: Command) -> Result<Child> {
    command.env("TMP", temp()).env("TEMP", temp());
    command.creation_flags(CREATE_BREAKAWAY_FROM_JOB).spawn().or_else(|_| command.creation_flags(0).spawn())
}

pub fn let_others_come_forward() {
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

pub fn wait_for(pid: u32) {
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, 30_000);
            CloseHandle(process);
        }
    }
}

pub fn end_within(limit: Duration, private: bool) {
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        if private && let Ok(program) = std::env::current_exe() {
            let mut sweeper = Command::new(program);
            sweeper.arg("--sweep");
            let _ = start_apart(sweeper);
        }
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    });
}

fn abandoned(folder: &Path) -> bool {
    if folder.join("lock").exists() {
        return matches!(lock(folder), Ok(Some(_)));
    }
    let changed = std::fs::metadata(folder).and_then(|data| data.modified());
    changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > SURELY_ABANDONED))
}

fn sweep_in(base: &Path) {
    for entry in std::fs::read_dir(base).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PRIVATE) && abandoned(&entry.path()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

pub fn sweep() {
    servo_constellation::forget_containers();
    sweep_in(temp());
}

pub fn sweep_patiently() {
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(500));
        sweep();
    }
}

pub fn private_folder() -> Result<(PathBuf, File)> {
    sweep();
    let folder = temp().join(format!("{PRIVATE}{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = lock(&folder)?.ok_or(ErrorKind::ResourceBusy)?;
    Ok((folder, file))
}

pub fn make_invisible(window: &Window) {
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        unsafe {
            SetLayeredWindowAttributes(handle.hwnd.get() as HWND, 0, 0, LWA_ALPHA);
        }
    }
}

pub fn clock() -> (u16, u16, u16) {
    let mut now = unsafe { std::mem::zeroed::<SYSTEMTIME>() };
    unsafe { GetLocalTime(&raw mut now) };
    (now.wHour, now.wMinute, now.wSecond)
}

pub fn day(language: &str) -> String {
    let (locale, order) = match language {
        "en" => ("en-GB", "dddd d MMMM"),
        "de" => ("de-DE", "dddd, d. MMMM"),
        "fr" => ("fr-FR", "dddd d MMMM"),
        "it" => ("it-IT", "dddd d MMMM"),
        "es" => ("es-ES", "dddd, d 'de' MMMM"),
        "pt" => ("pt-BR", "dddd, d 'de' MMMM"),
        "pl" => ("pl-PL", "dddd, d MMMM"),
        "ru" => ("ru-RU", "dddd, d MMMM"),
        "uk" => ("uk-UA", "dddd, d MMMM"),
        "tr" => ("tr-TR", "d MMMM dddd"),
        "ja" => ("ja-JP", "M月d日dddd"),
        "ko" => ("ko-KR", "M월 d일 dddd"),
        "zh" => ("zh-CN", "M月d日dddd"),
        _ => ("en-GB", "dddd d MMMM"),
    };
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mut text = [0_u16; 128];
    let length = unsafe {
        GetDateFormatEx(wide(locale).as_ptr(), 0, std::ptr::null(), wide(order).as_ptr(), text.as_mut_ptr(), text.len() as i32, std::ptr::null())
    };
    let text = String::from_utf16_lossy(&text[..(length.max(1) - 1) as usize]);
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

pub fn dark_apps() -> bool {
    let key: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize".encode_utf16().chain([0]).collect();
    let name: Vec<u16> = "AppsUseLightTheme".encode_utf16().chain([0]).collect();
    let (mut light, mut size) = (0_u32, 4_u32);
    let known = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut light).cast(), &raw mut size) };
    known != 0 || light == 0
}

pub fn animations() -> bool {
    let mut on = 1_i32;
    let known = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    known == 0 || on != 0
}

pub fn work_area(window: &Window) -> Option<[i32; 4]> {
    work_area_of(window.current_monitor()?.hmonitor() as HMONITOR)
}

pub fn work_area_near([x, y, width, height]: [i32; 4]) -> Option<[i32; 4]> {
    let place = RECT { left: x, top: y, right: x.saturating_add(width), bottom: y.saturating_add(height) };
    work_area_of(unsafe { MonitorFromRect(&place, MONITOR_DEFAULTTONEAREST) })
}

fn work_area_of(monitor: HMONITOR) -> Option<[i32; 4]> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let found = unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
    let area = info.rcWork;
    found.then_some([area.left, area.top, area.right, area.bottom])
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use windows_sys::Win32::System::JobObjects::{JobObjectBasicProcessIdList, QueryInformationJobObject};

    use super::*;

    fn shares_our_job(child: &Child) -> bool {
        let mut list = vec![0usize; 1024];
        let size = size_of_val(list.as_slice()) as u32;
        let asked = unsafe { QueryInformationJobObject(null_mut(), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(), size, null_mut()) };
        assert_ne!(asked, 0, "{}", Error::last_os_error());
        list[1..].contains(&(child.id() as usize))
    }

    #[test]
    fn programs_started_apart_outlive_odin() {
        tie_children();
        let sleeper = || {
            let mut command = Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null());
            command
        };
        let (mut tied, mut apart) = (sleeper().spawn().unwrap(), start_apart(sleeper()).unwrap());
        let shared = [&tied, &apart].map(shares_our_job);
        for child in [&mut tied, &mut apart] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert_eq!(shared, [true, false]);
    }

    #[test]
    fn only_abandoned_private_folders_are_swept() {
        let base = std::env::temp_dir().join(format!("odin-sweep-{}", std::process::id()));
        let folder = |name: &str| {
            let folder = base.join(name);
            std::fs::create_dir_all(folder.join("inside")).unwrap();
            folder
        };
        let (used, left, starting, other) = (folder("odin-private-1"), folder("odin-private-2"), folder("odin-private-3"), folder("other"));
        let kept = lock(&used).unwrap().unwrap();
        drop(lock(&left).unwrap().unwrap());
        drop(lock(&other).unwrap().unwrap());
        sweep_in(&base);
        assert!(used.join("inside").exists());
        assert!(!left.exists());
        assert!(starting.exists());
        assert!(other.exists());
        drop(kept);
        sweep_in(&base);
        assert!(!used.exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_second_start_hands_its_addresses_over() {
        let folder = std::env::temp_dir().join(format!("odin-turn-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let Turn::Ours(kept) = take_turn(&folder, &[]).unwrap() else {
            panic!("nobody else uses the folder");
        };
        let (sender, received) = std::sync::mpsc::channel();
        let mut refused = false;
        listen(&folder, move |urls| std::mem::replace(&mut refused, true) && sender.send(urls).is_ok());
        for address in ["https://a.example/", "пример.рф"] {
            assert!(matches!(take_turn(&folder, &[address.to_owned()]).unwrap(), Turn::HandedOver));
            assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), [address]);
        }
        drop(kept);
        assert!(matches!(take_turn(&folder, &[]).unwrap(), Turn::Ours(_)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
