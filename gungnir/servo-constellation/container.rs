/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::BTreeSet;
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::{env, fs, io, mem};

use ipc_channel::peers;
use log::warn;
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, DeriveCapabilitySidsFromName,
    EqualSid, FreeSid, GetAce, NO_INHERITANCE, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

const PREFIX: &str = "Odin.Page.";
const MOST_CONTAINERS: u32 = 4096;
const CONTAINERS: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppContainer\\Mappings";
const LONGEST_KEY: usize = 256;
const PROGRAM_FILES: &str = "odinProgramFiles";
const NEEDED_BY_WINSOCK: &str = "registryRead";
const READ_AND_EXECUTE: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
const ENDS_WITHIN_MILLISECONDS: u32 = 10_000;
const ENABLED: u32 = 4;
const RESTRICTED: u32 = 1;
const OPT_OUT: u32 = 1;
const ATTRIBUTES: u32 = 5;

const NO_EXTENSION_POINTS: u64 = 1 << 32;
const NO_FONTS_FROM_MEMORY: u64 = 1 << 48;
const NO_REMOTE_IMAGES: u64 = 1 << 52;
const NO_LOW_LABEL_IMAGES: u64 = 1 << 56;
const MITIGATIONS: u64 =
    NO_EXTENSION_POINTS | NO_FONTS_FROM_MEMORY | NO_REMOTE_IMAGES | NO_LOW_LABEL_IMAGES;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn checked(done: i32) -> io::Result<()> {
    if done == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn succeeded(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

struct Capability(PSID);

unsafe impl Send for Capability {}
unsafe impl Sync for Capability {}

impl Capability {
    fn new(name: &str) -> io::Result<Self> {
        let [mut groups, mut capabilities] = [null_mut::<PSID>(); 2];
        let [mut group_count, mut capability_count] = [0; 2];
        checked(unsafe {
            DeriveCapabilitySidsFromName(
                wide(name).as_ptr(),
                &mut groups,
                &mut group_count,
                &mut capabilities,
                &mut capability_count,
            )
        })?;
        unsafe {
            for index in 0..group_count as usize {
                LocalFree(*groups.add(index));
            }
            LocalFree(groups.cast());
            let capability = *capabilities;
            LocalFree(capabilities.cast());
            Ok(Self(capability))
        }
    }

    fn enabled(&self) -> SID_AND_ATTRIBUTES {
        SID_AND_ATTRIBUTES {
            Sid: self.0,
            Attributes: ENABLED,
        }
    }
}

impl Drop for Capability {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

fn may_already_read(list: *const ACL, who: &Capability) -> bool {
    if list.is_null() {
        return true;
    }
    let count = u32::from(unsafe { (*list).AceCount });
    (0..count).any(|index| unsafe {
        let mut entry = null_mut::<c_void>();
        if GetAce(list, index, &mut entry) == 0 || (*entry.cast::<ACE_HEADER>()).AceType != 0 {
            return false;
        }
        let allowed = entry.cast::<ACCESS_ALLOWED_ACE>();
        (*allowed).Mask & READ_AND_EXECUTE == READ_AND_EXECUTE &&
            EqualSid((&raw mut (*allowed).SidStart).cast(), who.0) != 0
    })
}

fn let_read(path: &Path, who: &Capability) -> io::Result<()> {
    let name = wide(path);
    let mut list = null_mut();
    let mut descriptor = null_mut();
    unsafe {
        succeeded(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut list,
            null_mut(),
            &mut descriptor,
        ))?;
        let result = if may_already_read(list, who) {
            Ok(())
        } else {
            let entry = EXPLICIT_ACCESS_W {
                grfAccessPermissions: READ_AND_EXECUTE,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: NO_INHERITANCE,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: who.0.cast(),
                },
            };
            let mut longer = null_mut();
            succeeded(SetEntriesInAclW(1, &entry, list, &mut longer)).and_then(|()| {
                let result = succeeded(SetNamedSecurityInfoW(
                    name.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    longer,
                    null_mut(),
                ));
                LocalFree(longer.cast());
                result
            })
        };
        LocalFree(descriptor);
        result
    }
}

fn program_files(program: &Path) -> Vec<PathBuf> {
    let beside = program.parent().and_then(|folder| fs::read_dir(folder).ok());
    let libraries = beside
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("dll")));
    [program.to_owned()].into_iter().chain(libraries).collect()
}

struct Program {
    path: PathBuf,
    capabilities: [Capability; 2],
}

impl Program {
    fn ready() -> io::Result<&'static Self> {
        static PROGRAM: OnceLock<Program> = OnceLock::new();
        if let Some(program) = PROGRAM.get() {
            return Ok(program);
        }
        let path = env::current_exe()?;
        let capability = Capability::new(PROGRAM_FILES)?;
        for file in program_files(&path) {
            if let Err(error) = let_read(&file, &capability) {
                warn!("Pages may be unable to read {}: {error}", file.display());
            }
        }
        let capabilities = [capability, Capability::new(NEEDED_BY_WINSOCK)?];
        Ok(PROGRAM.get_or_init(|| Self { path, capabilities }))
    }
}

struct Slot {
    name: String,
    identity: PSID,
    _taken: OwnedHandle,
}

unsafe impl Send for Slot {}

impl Slot {
    fn claim() -> io::Result<Self> {
        for number in 1..=MOST_CONTAINERS {
            let name = format!("{PREFIX}{number}");
            if let Some(taken) = take(&name)? {
                return Self::fill(name, taken);
            }
        }
        Err(io::Error::other("all containers for pages are in use"))
    }

    fn fill(name: String, taken: OwnedHandle) -> io::Result<Self> {
        let text = wide(&name);
        let mut identity = null_mut();
        let result = unsafe {
            DeleteAppContainerProfile(text.as_ptr());
            CreateAppContainerProfile(
                text.as_ptr(),
                text.as_ptr(),
                text.as_ptr(),
                null(),
                0,
                &mut identity,
            )
        };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        Ok(Self {
            name,
            identity,
            _taken: taken,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        unsafe {
            DeleteAppContainerProfile(wide(&self.name).as_ptr());
            FreeSid(self.identity);
        }
    }
}

fn take(name: &str) -> io::Result<Option<OwnedHandle>> {
    let handle = unsafe { CreateMutexW(null(), 0, wide(format!("Local\\{name}")).as_ptr()) };
    let known = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok((!known).then_some(handle))
}

fn known_to_windows() -> Vec<String> {
    let mut key = null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(CONTAINERS).as_ptr(), 0, KEY_READ, &mut key) } != 0 {
        return Vec::new();
    }
    let names = (0..)
        .map_while(|index| {
            let mut identity = [0; LONGEST_KEY];
            let mut length = LONGEST_KEY as u32;
            let result = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    identity.as_mut_ptr(),
                    &mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            (result == 0).then_some(identity)
        })
        .filter_map(|identity| {
            let mut name = [0u16; LONGEST_KEY];
            let mut size = mem::size_of_val(&name) as u32;
            let result = unsafe {
                RegGetValueW(
                    key,
                    identity.as_ptr(),
                    wide("Moniker").as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    name.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            let name = name.split(|unit| *unit == 0).next()?;
            (result == 0).then(|| String::from_utf16_lossy(name))
        })
        .collect();
    unsafe { RegCloseKey(key) };
    names
}

fn with_a_folder() -> Vec<String> {
    let folder = env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Packages"));
    let entries = folder.and_then(|folder| fs::read_dir(folder).ok());
    let names = entries.into_iter().flatten().flatten().map(|entry| entry.file_name());
    names.map(|name| name.to_string_lossy().into_owned()).collect()
}

fn number_of(container: &str) -> Option<u32> {
    let start = container.get(..PREFIX.len())?;
    let number = container[PREFIX.len()..].parse().ok()?;
    start.eq_ignore_ascii_case(PREFIX).then_some(number)
}

/// Delete every container for pages that no running process uses.
/// Windows makes the registry entry and the folder one after the other, so a browser that was
/// killed in between leaves only one of them.
pub fn forget_all() {
    let found = known_to_windows().into_iter().chain(with_a_folder());
    let numbers: BTreeSet<u32> = found.filter_map(|name| number_of(&name)).collect();
    for number in numbers {
        let name = format!("{PREFIX}{number}");
        if let Ok(Some(_taken)) = take(&name) {
            unsafe { DeleteAppContainerProfile(wide(&name).as_ptr()) };
        }
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut size = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), ATTRIBUTES, 0, &mut size) };
        let mut list = Self(vec![0; size.div_ceil(mem::size_of::<usize>())]);
        checked(unsafe {
            InitializeProcThreadAttributeList(list.as_mut_ptr(), ATTRIBUTES, 0, &mut size)
        })?;
        Ok(list)
    }

    fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }

    unsafe fn set<T>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
        checked(unsafe {
            UpdateProcThreadAttribute(
                self.as_mut_ptr(),
                0,
                attribute as usize,
                (&raw const *value).cast(),
                mem::size_of::<T>(),
                null_mut(),
                null(),
            )
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.as_mut_ptr()) };
    }
}

/// A process for pages that can reach nothing but the channels it was given.
pub struct Contained {
    process: OwnedHandle,
    pid: u32,
    _slot: Slot,
}

impl Contained {
    /// Start the running program again in a container of its own, with one end of the named channel.
    pub fn start(channel: &str) -> io::Result<Self> {
        let program = Program::ready()?;
        let slot = Slot::claim()?;
        let (end, token) = peers::open_to_inherit(channel)?;

        let mut capabilities = program.capabilities.each_ref().map(Capability::enabled);
        let security = SECURITY_CAPABILITIES {
            AppContainerSid: slot.identity,
            Capabilities: capabilities.as_mut_ptr(),
            CapabilityCount: capabilities.len() as u32,
            Reserved: 0,
        };
        let inherited: [HANDLE; 1] = [end.as_raw_handle()];
        let mut attributes = Attributes::new()?;
        unsafe {
            attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &security)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &OPT_OUT)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &RESTRICTED)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &MITIGATIONS)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherited)?;
        }

        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = attributes.as_mut_ptr();

        let path = wide(&program.path);
        let mut command = wide(format!(
            "\"{}\" --content-process {token}",
            program.path.display()
        ));
        let mut started = PROCESS_INFORMATION::default();
        checked(unsafe {
            CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT,
                null(),
                null(),
                &startup.StartupInfo,
                &mut started,
            )
        })?;
        let process = unsafe {
            drop(OwnedHandle::from_raw_handle(started.hThread));
            OwnedHandle::from_raw_handle(started.hProcess)
        };
        let contained = Self {
            process,
            pid: started.dwProcessId,
            _slot: slot,
        };
        peers::add(contained.process.try_clone()?);
        Ok(contained)
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Wait for the process to end, and end it if it does not do so by itself.
    pub fn wait(&self) -> io::Result<ExitStatus> {
        let process = self.process.as_raw_handle();
        let mut code = 0;
        unsafe {
            if WaitForSingleObject(process, ENDS_WITHIN_MILLISECONDS) != WAIT_OBJECT_0 {
                TerminateProcess(process, 1);
                WaitForSingleObject(process, ENDS_WITHIN_MILLISECONDS);
            }
            checked(GetExitCodeProcess(process, &mut code))?;
        }
        Ok(ExitStatus::from_raw(code))
    }
}

impl Drop for Contained {
    fn drop(&mut self) {
        let process = self.process.as_raw_handle();
        unsafe {
            TerminateProcess(process, 1);
            WaitForSingleObject(process, ENDS_WITHIN_MILLISECONDS);
        }
        peers::remove(self.pid);
    }
}
