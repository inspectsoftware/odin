//! Channels to processes that run in an app container.
//!
//! Such a process may not open the process that started it, so it can neither put handles there nor
//! fetch them. Both is done by the other side, which registers every process it starts with [`add`].

use std::{
    collections::HashMap,
    io, mem,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

use uuid::Uuid;
use windows::{
    core::Error as WinError,
    Win32::{
        Foundation::{
            SetHandleInformation, ERROR_ACCESS_DENIED, HANDLE, HANDLE_FLAG_INHERIT,
        },
        Security::{GetTokenInformation, TokenIsAppContainer, TOKEN_QUERY},
        Storage::FileSystem::{FileNameInfo, GetFileInformationByHandleEx},
        System::Threading::{
            GetCurrentProcess, GetProcessId, OpenProcess, OpenProcessToken, PROCESS_DUP_HANDLE,
        },
    },
};

use super::{create_duplex, dup_handle, make_pipe_name, WinHandle, CURRENT_PROCESS_ID};

const INHERITED: &str = "handle:";
const LONGEST_NAME: usize = 512;

static SEAL: LazyLock<u64> = LazyLock::new(|| Uuid::new_v4().as_u64_pair().1);
static PEERS: LazyLock<Mutex<Peers>> = LazyLock::new(Mutex::default);
static CONTAINED: LazyLock<bool> = LazyLock::new(|| {
    let mut token = HANDLE::default();
    let mut contained = 0_u32;
    let mut size = 0;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let _token = WinHandle::new(token);
        GetTokenInformation(
            token,
            TokenIsAppContainer,
            Some((&raw mut contained).cast()),
            mem::size_of::<u32>() as u32,
            &mut size,
        )
        .is_ok()
            && contained != 0
    }
});

#[derive(Default)]
struct Peers {
    processes: HashMap<u32, WinHandle>,
    moved: HashMap<Vec<u16>, u32>,
    any: bool,
}

fn peers() -> MutexGuard<'static, Peers> {
    PEERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Exchange handles with this process from now on, and with no other process that is not registered.
/// The handle needs the right `PROCESS_DUP_HANDLE`.
pub fn add(process: OwnedHandle) {
    let pid = unsafe { GetProcessId(HANDLE(process.as_raw_handle())) };
    let mut peers = peers();
    peers.any = true;
    peers.processes.insert(pid, process.into());
}

/// Forget a process that has ended.
pub fn remove(pid: u32) {
    let mut peers = peers();
    peers.processes.remove(&pid);
    peers.moved.retain(|_, place| *place != pid);
}

/// Open the channel with this name for a process that will inherit it. That process passes the
/// returned name to `IpcSender::connect`. The handle can be closed once the process has started.
pub fn open_to_inherit(name: &str) -> io::Result<(OwnedHandle, String)> {
    let pipe_name = make_pipe_name(&Uuid::parse_str(name).map_err(io::Error::other)?);
    let handle = unsafe {
        let handle = WinHandle::new(create_duplex(&pipe_name)?);
        SetHandleInformation(handle.as_raw(), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        OwnedHandle::from_raw_handle({ handle }.take_raw().0)
    };
    let name = format!("{INHERITED}{}", handle.as_raw_handle() as usize);
    Ok((handle, name))
}

pub(super) fn inherited_handle(name: &str) -> Option<WinHandle> {
    let handle: usize = name.strip_prefix(INHERITED)?.parse().ok()?;
    Some(WinHandle::new(HANDLE(handle as _)))
}

pub(super) fn is_contained() -> bool {
    *CONTAINED
}

pub(super) fn process(pid: u32) -> Result<Option<WinHandle>, WinError> {
    peers().processes.get(&pid).map(dup_handle).transpose()
}

pub(super) fn source_of_handles(pid: u32) -> Result<WinHandle, WinError> {
    if let Some(process) = process(pid)? {
        return Ok(process);
    }
    if peers().any {
        return Err(ERROR_ACCESS_DENIED.into());
    }
    unsafe { OpenProcess(PROCESS_DUP_HANDLE, false, pid) }.map(WinHandle::new)
}

pub(super) fn seal_for(target: u32) -> u64 {
    if target == *CURRENT_PROCESS_ID {
        *SEAL
    } else {
        0
    }
}

pub(super) fn check_seal(seal: u64) -> Result<(), WinError> {
    if seal == *SEAL || !peers().any {
        Ok(())
    } else {
        Err(ERROR_ACCESS_DENIED.into())
    }
}

fn pipe_name(pipe: &WinHandle) -> Option<Vec<u16>> {
    let mut info = [0_u32; 1 + LONGEST_NAME / 2];
    let size = mem::size_of_val(&info) as u32;
    unsafe {
        GetFileInformationByHandleEx(pipe.as_raw(), FileNameInfo, info.as_mut_ptr().cast(), size)
            .ok()?;
    }
    let units = info[1..]
        .iter()
        .flat_map(|pair| [*pair as u16, (*pair >> 16) as u16]);
    Some(units.take(info[0] as usize / 2).collect())
}

pub(super) fn note_move(receiver: &WinHandle, pid: u32) {
    if pid != *CURRENT_PROCESS_ID && peers().processes.contains_key(&pid) {
        if let Some(name) = pipe_name(receiver) {
            peers().moved.insert(name, pid);
        }
    }
}

pub(super) fn moved_to(sender: &WinHandle) -> Option<u32> {
    if peers().moved.is_empty() {
        return None;
    }
    let name = pipe_name(sender)?;
    peers().moved.get(&name).copied()
}
