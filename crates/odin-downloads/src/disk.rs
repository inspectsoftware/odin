use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::mem::zeroed;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf, absolute};
use std::ptr::null;
use std::thread;
use std::time::Duration;

use url::Url;
use windows_sys::Win32::Foundation::{ERROR_SHARING_VIOLATION, S_OK};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MoveFileExW,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::name::{fitted, numbered, units};
use crate::record::is_web;

const LONGEST_PATH: usize = 259;
const ROOM_FOR_ENDINGS: usize = 13;
const SHORTEST_NAME: usize = 32;
const MOST_COPIES: usize = 9_999;
const MOST_TRIES: u32 = 20;
const BUSY: Duration = Duration::from_millis(100);
const LONGEST_MARK: usize = 2_048;
const UNIX_EPOCH: i128 = 116_444_736_000_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trouble {
    Missing,
    CannotOpen,
}

impl Trouble {
    pub fn text(self) -> &'static str {
        match self {
            Self::Missing => "File not found",
            Self::CannotOpen => "Cannot open the file",
        }
    }
}

pub(crate) struct Claim {
    pub target: PathBuf,
    pub part: PathBuf,
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

fn candidates(folder: &Path, name: &str) -> impl Iterator<Item = PathBuf> {
    let folder = folder.to_path_buf();
    let taken = units(&folder.to_string_lossy()) + ROOM_FOR_ENDINGS;
    let name = fitted(name, LONGEST_PATH.saturating_sub(taken).max(SHORTEST_NAME));
    (0..=MOST_COPIES).map(move |number| folder.join(numbered(&name, number)))
}

fn full() -> io::Error {
    io::ErrorKind::AlreadyExists.into()
}

pub(crate) fn plan(folder: &Path, name: &str, is_taken: impl Fn(&Path) -> bool) -> io::Result<Claim> {
    let folder = absolute(folder)?;
    fs::create_dir_all(&folder)?;
    candidates(&folder, name)
        .map(|target| Claim { part: with_ending(&target, ".part"), target })
        .find(|claim| !is_taken(&claim.target) && !claim.target.exists() && !claim.part.exists())
        .ok_or_else(full)
}

pub(crate) fn plan_exactly(target: &Path) -> io::Result<Claim> {
    let target = absolute(target)?;
    let part = (0..=MOST_COPIES)
        .map(|number| with_ending(&target, &if number == 0 { ".part".into() } else { format!(".{number}.part") }))
        .find(|part| !part.exists())
        .ok_or_else(full)?;
    Ok(Claim { target, part })
}

pub(crate) fn claim(plan: impl Fn() -> io::Result<Claim>) -> io::Result<(Claim, File)> {
    loop {
        let claim = plan()?;
        match OpenOptions::new().write(true).create_new(true).open(&claim.part) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            opened => return opened.map(|file| (claim, file)),
        }
    }
}

pub(crate) fn settle(part: &Path, target: &Path, replace: bool) -> io::Result<PathBuf> {
    if replace {
        return move_file(part, target, true).map(|()| target.to_path_buf());
    }
    let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    for target in candidates(folder, &name.to_string_lossy()) {
        match move_file(part, &target, false) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) if target.exists() => {}
            moved => return moved.map(|()| target),
        }
    }
    Err(full())
}

fn move_file(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let flags = MOVEFILE_COPY_ALLOWED | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    let (from, to) = (wide(from.as_os_str()), wide(to.as_os_str()));
    let mut tries = 0;
    loop {
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        tries += 1;
        if tries == MOST_TRIES || error.raw_os_error() != Some(ERROR_SHARING_VIOLATION as i32) {
            return Err(error);
        }
        thread::sleep(BUSY);
    }
}

fn information(file: &File) -> Option<BY_HANDLE_FILE_INFORMATION> {
    let mut found: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    (unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut found) } != 0).then_some(found)
}

fn joined(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

pub(crate) fn identity(file: &File) -> Option<String> {
    let found = information(file)?;
    Some(format!("{}:{}", found.dwVolumeSerialNumber, joined(found.nFileIndexHigh, found.nFileIndexLow)))
}

pub(crate) fn identity_of(path: &Path) -> Option<String> {
    identity(&File::open(path).ok()?)
}

pub(crate) fn stamp(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let written = information(&file)?.ftLastWriteTime;
    let nanoseconds = (i128::from(joined(written.dwHighDateTime, written.dwLowDateTime)) - UNIX_EPOCH) * 100;
    Some(format!("{nanoseconds}:{}", identity(&file)?))
}

pub(crate) fn mark(path: &Path, source: Option<&Url>, referrer: Option<&Url>, private: bool) {
    let mut text = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if !private {
        if let Some(referrer) = referrer.and_then(shown) {
            text.push_str(&format!("ReferrerUrl={referrer}\r\n"));
        }
        text.push_str(&format!("HostUrl={}\r\n", source.and_then(shown).as_deref().unwrap_or("about:internet")));
    }
    let _ = fs::write(with_ending(path, ":Zone.Identifier"), text);
}

fn shown(url: &Url) -> Option<String> {
    let mut url = Some(url).filter(|url| is_web(url))?.clone();
    url.set_fragment(None);
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Some(String::from(url)).filter(|text| text.len() <= LONGEST_MARK)
}

struct Apartment(bool);

impl Apartment {
    fn enter() -> Self {
        Self(unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) } >= S_OK)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn existing(path: &Path) -> Result<Vec<u16>, Trouble> {
    match path.is_absolute() && path.exists() {
        true => Ok(wide(path.as_os_str())),
        false => Err(Trouble::Missing),
    }
}

fn launch(target: &[u16], folder: Option<&[u16]>, quietly: u32) -> Result<(), Trouble> {
    let _apartment = Apartment::enter();
    let mut call: SHELLEXECUTEINFOW = unsafe { zeroed() };
    call.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    call.fMask = SEE_MASK_NOASYNC | quietly;
    call.lpFile = target.as_ptr();
    call.lpDirectory = folder.map_or(null(), <[u16]>::as_ptr);
    call.nShow = SW_SHOWNORMAL;
    match unsafe { ShellExecuteExW(&raw mut call) } {
        0 => Err(Trouble::CannotOpen),
        _ => Ok(()),
    }
}

pub fn open_file(path: &Path) -> Result<(), Trouble> {
    let file = existing(path)?;
    let folder = path.parent().map(|folder| wide(folder.as_os_str()));
    launch(&file, folder.as_deref(), SEE_MASK_FLAG_NO_UI)
}

pub fn open_link(url: &str) -> Result<(), Trouble> {
    let link = wide(url.replace('"', "%22").replace(' ', "%20").as_ref());
    launch(&link, None, 0)
}

pub fn show_in_folder(path: &Path) -> Result<(), Trouble> {
    let file = existing(path)?;
    let _apartment = Apartment::enter();
    let item = unsafe { ILCreateFromPathW(file.as_ptr()) };
    if item.is_null() {
        return Err(Trouble::CannotOpen);
    }
    let shown = unsafe { SHOpenFolderAndSelectItems(item, 0, null(), 0) };
    unsafe { ILFree(item) };
    if shown >= S_OK { Ok(()) } else { Err(Trouble::CannotOpen) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_free_name_is_found_and_nothing_is_overwritten() {
        let folder = Folder::new("free");
        fs::write(folder.join("raven.txt"), "old").unwrap();
        let (first, _file) = claim(|| plan(&folder, "raven.txt", |_| false)).unwrap();
        assert_eq!(first.target, folder.join("raven (1).txt"));
        let (second, _other) = claim(|| plan(&folder, "raven.txt", |target| target.ends_with("raven (2).txt"))).unwrap();
        assert_eq!(second.target, folder.join("raven (3).txt"));
        fs::write(&first.part, "new").unwrap();
        fs::write(&first.target, "in the way").unwrap();
        let settled = settle(&first.part, &first.target, false).unwrap();
        assert_eq!(settled, folder.join("raven (1) (1).txt"));
        assert_eq!(fs::read_to_string(settled).unwrap(), "new");
        assert_eq!(fs::read_to_string(first.target).unwrap(), "in the way");
        fs::write(&second.part, "chosen").unwrap();
        settle(&second.part, &folder.join("raven.txt"), true).unwrap();
        assert_eq!(fs::read_to_string(folder.join("raven.txt")).unwrap(), "chosen");
    }

    #[test]
    fn a_long_folder_still_gives_a_path_windows_can_open() {
        let folder = Folder::new("long");
        let deep = folder.join("d".repeat(120));
        let claim = plan(&deep, &format!("{}.pdf", "a".repeat(230)), |_| false).unwrap();
        assert!(units(&claim.part.to_string_lossy()) <= LONGEST_PATH);
        assert!(claim.target.to_string_lossy().ends_with("a.pdf"));
    }

    #[test]
    fn the_mark_names_the_source_only_outside_private_windows() {
        let folder = Folder::new("mark");
        let file = folder.join("a.exe");
        fs::write(&file, "x").unwrap();
        let read = || fs::read_to_string(with_ending(&file, ":Zone.Identifier")).unwrap();
        let (source, referrer) = (Url::parse("https://me:secret@a.example/x#y").unwrap(), Url::parse("https://b.example/").unwrap());
        mark(&file, Some(&source), Some(&referrer), false);
        assert_eq!(read(), "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://b.example/\r\nHostUrl=https://a.example/x\r\n");
        mark(&file, Some(&source), Some(&referrer), true);
        assert_eq!(read(), "[ZoneTransfer]\r\nZoneId=3\r\n");
        mark(&file, Some(&Url::parse("data:,x").unwrap()), None, false);
        assert_eq!(read(), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=about:internet\r\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), "x");
    }

    #[test]
    fn a_stamp_changes_with_the_file() {
        let folder = Folder::new("stamp");
        let file = folder.join("a");
        fs::write(&file, "x").unwrap();
        let (before, identity) = (stamp(&file).unwrap(), identity_of(&file).unwrap());
        assert!(before.ends_with(&identity));
        let opened = OpenOptions::new().write(true).open(&file).unwrap();
        opened.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        drop(opened);
        assert_eq!(stamp(&file).unwrap(), format!("0:{identity}"));
        assert_eq!(stamp(&folder.join("missing")), None);
    }

    #[test]
    fn a_missing_file_opens_nothing() {
        let folder = Folder::new("missing");
        assert_eq!(open_file(&folder.join("no.txt")), Err(Trouble::Missing));
        assert_eq!(show_in_folder(&folder.join("no.txt")), Err(Trouble::Missing));
        assert_eq!(open_file(Path::new("notepad.exe")), Err(Trouble::Missing));
        assert_eq!(open_file(Path::new("https://a.example/")), Err(Trouble::Missing));
    }
}
