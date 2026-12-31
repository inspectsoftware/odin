use std::collections::HashSet;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::ProcessStatus::{K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass, GetProcessInformation, GetProcessTimes, IDLE_PRIORITY_CLASS, OpenProcess,
    PROCESS_ACCESS_RIGHTS, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE, ProcessPowerThrottling,
    QueryFullProcessImageNameW, SetPriorityClass, SetProcessInformation, TerminateProcess,
};

const COMMAND_LINE: i32 = 60;
const ENERGY: i32 = 76;
const ENERGY_NUMBERS: usize = 34;
const ENERGY_NETWORK: usize = 11;
const LONGEST_PATH: usize = 32_768;
const MOST_CONFIRMED: usize = 4096;
const MANAGED_BY_WINDOWS: PROCESS_POWER_THROTTLING_STATE =
    PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: 0, StateMask: 0 };

pub(crate) fn number(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

pub(crate) struct Process(OwnedHandle);

pub(crate) struct Times {
    pub born: u64,
    pub used: u64,
}

impl Process {
    pub fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        let handle = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!handle.is_null()).then(|| Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub fn handle(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    pub fn times(&self) -> Option<Times> {
        let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        let known = unsafe { GetProcessTimes(self.handle(), &mut born, &mut ended, &mut kernel, &mut user) } != 0;
        known.then(|| Times { born: number(born), used: number(kernel).saturating_add(number(user)) })
    }

    pub fn private_memory(&self) -> Option<u64> {
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size, ..Default::default() };
        let known = unsafe { K32GetProcessMemoryInfo(self.handle(), (&raw mut counters).cast(), size) } != 0;
        known.then_some(counters.PrivateUsage as u64)
    }

    pub fn network_bytes(&self) -> Option<u64> {
        let mut data = [0_u64; ENERGY_NUMBERS];
        let status = unsafe { NtQueryInformationProcess(self.handle(), ENERGY, data.as_mut_ptr().cast(), size_of_val(&data) as u32, std::ptr::null_mut()) };
        (status == 0).then_some(data[ENERGY_NETWORK])
    }

    fn power(&self) -> Option<PROCESS_POWER_THROTTLING_STATE> {
        let mut state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
        let size = size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;
        let known = unsafe { GetProcessInformation(self.handle(), ProcessPowerThrottling, (&raw mut state).cast(), size) } != 0;
        known.then_some(state)
    }

    fn set_power(&self, state: &PROCESS_POWER_THROTTLING_STATE) {
        let size = size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;
        unsafe { SetProcessInformation(self.handle(), ProcessPowerThrottling, std::ptr::from_ref(state).cast(), size) };
    }

    fn priority(&self) -> Option<u32> {
        let priority = unsafe { GetPriorityClass(self.handle()) };
        (priority != 0).then_some(priority)
    }

    fn set_priority(&self, priority: u32) {
        unsafe { SetPriorityClass(self.handle(), priority) };
    }
}

pub(crate) fn born(pid: u32) -> Option<u64> {
    Some(Process::open(pid, 0)?.times()?.born)
}

pub fn file_of(pid: u32) -> Option<PathBuf> {
    let process = Process::open(pid, 0)?;
    let mut text = vec![0_u16; LONGEST_PATH];
    let mut length = text.len() as u32;
    let found = unsafe { QueryFullProcessImageNameW(process.handle(), 0, text.as_mut_ptr(), &mut length) } != 0;
    found.then(|| String::from_utf16_lossy(text.get(..length as usize).unwrap_or_default()).into())
}

fn command_line(pid: u32) -> Option<String> {
    let process = Process::open(pid, 0)?;
    let mut data = vec![0_u64; LONGEST_PATH / 2];
    let size = size_of_val(data.as_slice()) as u32;
    let status = unsafe { NtQueryInformationProcess(process.handle(), COMMAND_LINE, data.as_mut_ptr().cast(), size, std::ptr::null_mut()) };
    if status != 0 {
        return None;
    }
    let units: Vec<u16> = data.iter().flat_map(|number| [0, 16, 32, 48].map(|shift| (number >> shift) as u16)).collect();
    let length = usize::from(units[0]) / 2;
    units.get(8..8 + length).map(String::from_utf16_lossy)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Odin,
    Page,
    Graphics,
    Network,
    Sound,
    Helper,
}

impl Part {
    pub fn of(pid: u32) -> Self {
        command_line(pid).map_or(Self::Helper, |line| Self::from_command_line(&line))
    }

    fn from_command_line(line: &str) -> Self {
        let value = |name: &str| line.split_whitespace().find_map(|word| word.trim_matches('"').strip_prefix(name));
        match value("--type=") {
            None if value("--content-process").is_some() => Self::Page,
            None => Self::Odin,
            Some("renderer") => Self::Page,
            Some("gpu-process") => Self::Graphics,
            Some(_) => match value("--utility-sub-type=") {
                Some("network.mojom.NetworkService") => Self::Network,
                Some("audio.mojom.AudioService") => Self::Sound,
                _ => Self::Helper,
            },
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Odin => "Odin itself",
            Self::Graphics => "Graphics",
            Self::Network => "Network",
            Self::Sound => "Sound",
            Self::Page | Self::Helper => "Helper process",
        }
    }
}

fn all() -> Vec<(u32, u32)> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        found.push((entry.th32ProcessID, entry.th32ParentProcessID));
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    found
}

fn descend(root: u32, all: &[(u32, u32)], is_child: impl Fn(u32, u32) -> bool) -> Vec<u32> {
    let mut found = vec![root];
    let mut seen = HashSet::from([root]);
    let mut at = 0;
    while let Some(&parent) = found.get(at) {
        for &(pid, its_parent) in all {
            if its_parent == parent && !seen.contains(&pid) && is_child(parent, pid) {
                seen.insert(pid);
                found.push(pid);
            }
        }
        at += 1;
    }
    found
}

pub fn family(root: u32, ours: impl Fn(&Path) -> bool) -> Vec<u32> {
    descend(root, &all(), |parent, child| {
        born(parent).zip(born(child)).is_some_and(|(parent, child)| parent <= child) && file_of(child).is_some_and(|file| ours(&file))
    })
}

pub fn only_family(root: u32, ours: impl Fn(&Path) -> bool) -> impl Fn(u32) -> bool {
    let confirmed = Mutex::new(HashSet::new());
    move |pid| {
        let Some(born) = born(pid) else { return false };
        let mut confirmed = confirmed.lock().unwrap_or_else(|broken| broken.into_inner());
        if confirmed.contains(&(pid, born)) {
            return true;
        }
        let known = family(root, &ours).contains(&pid);
        if known {
            if confirmed.len() >= MOST_CONFIRMED {
                confirmed.clear();
            }
            confirmed.insert((pid, born));
        }
        known
    }
}

pub fn trim(pids: &[u32]) {
    for process in pids.iter().filter_map(|&pid| Process::open(pid, PROCESS_SET_QUOTA)) {
        unsafe { K32EmptyWorkingSet(process.handle()) };
    }
}

pub fn end_descendant(root: u32, pid: u32, ours: impl Fn(&Path) -> bool) -> bool {
    let Some(process) = Process::open(pid, PROCESS_TERMINATE) else { return false };
    pid != root && family(root, ours).contains(&pid) && unsafe { TerminateProcess(process.handle(), 1) } != 0
}

struct Before {
    process: Process,
    priority: u32,
    power: PROCESS_POWER_THROTTLING_STATE,
}

#[must_use = "dropping it puts the priorities back"]
pub struct Eased(Vec<Before>);

impl Eased {
    pub fn new(pids: &[u32]) -> Self {
        Self(pids.iter().filter_map(|&pid| ease(pid)).collect())
    }
}

fn ease(pid: u32) -> Option<Before> {
    let process = Process::open(pid, PROCESS_SET_INFORMATION)?;
    let before = Before { priority: process.priority()?, power: process.power().unwrap_or(MANAGED_BY_WINDOWS), process };
    before.process.set_power(&PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    });
    if before.priority != IDLE_PRIORITY_CLASS {
        before.process.set_priority(BELOW_NORMAL_PRIORITY_CLASS);
    }
    Some(before)
}

impl Drop for Eased {
    fn drop(&mut self) {
        for Before { process, priority, power } in &self.0 {
            process.set_priority(*priority);
            process.set_power(power);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    pub struct Helper(pub Child);

    impl Helper {
        pub fn start(job: &str) -> Self {
            use std::os::windows::process::CommandExt;
            const NO_WINDOW: u32 = 0x0800_0000;
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", "process::tests::helper", "--nocapture"]).env("ODIN_HELPER", job).creation_flags(NO_WINDOW);
            Self(command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
        }

        pub fn pid(&self) -> u32 {
            self.0.id()
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn helper() {
        let job = std::env::var("ODIN_HELPER").unwrap_or_default();
        let end = Instant::now() + Duration::from_secs(20);
        let _child = match job.as_str() {
            "" => return,
            "parent" => Some(Helper::start("sleep")),
            "launcher" => {
                std::thread::sleep(Duration::from_millis(700));
                Some(Helper::start("sleep"))
            }
            _ => None,
        };
        let mut memory = Vec::new();
        if let Some((wait, size)) = job.split_once("hold ") {
            std::thread::sleep(Duration::from_millis(if wait.is_empty() { 0 } else { 700 }));
            memory.resize(size.parse().unwrap(), 1_u8);
        }
        while Instant::now() < end {
            if job != "burn" {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        drop(memory);
    }

    pub fn eventually(mut check: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if check() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn parts_are_told_apart_by_their_command_line() {
        for (line, part) in [
            (r#""C:\Odin\odin.exe" https://a.example/?--type=renderer"#, Part::Odin),
            (r#""C:\Odin\odin.exe" --content-process token"#, Part::Page),
            ("cef.exe --type=renderer --lang=en", Part::Page),
            ("cef.exe --type=gpu-process", Part::Graphics),
            ("cef.exe --type=utility --utility-sub-type=network.mojom.NetworkService", Part::Network),
            ("cef.exe --type=utility --utility-sub-type=audio.mojom.AudioService", Part::Sound),
            ("cef.exe --type=utility", Part::Helper),
        ] {
            assert_eq!(Part::from_command_line(line), part, "{line}");
            assert!(crate::TEXTS.contains(&part.key()));
        }
        assert_eq!(Part::of(std::process::id()), Part::Odin);
        assert_eq!(Part::of(u32::MAX), Part::Helper);
    }

    #[test]
    fn a_circle_of_reused_numbers_ends() {
        let all = [(1, 3), (2, 1), (3, 2), (4, 3), (5, 9), (0, 0)];
        assert_eq!(descend(1, &all, |_, _| true), [1, 2, 3, 4]);
        assert_eq!(descend(1, &all, |_, pid| pid != 3), [1, 2]);
        assert_eq!(descend(0, &all, |_, _| true), [0]);
    }

    #[test]
    fn the_family_holds_children_of_children_and_no_strangers() {
        let own = std::env::current_exe().unwrap();
        let ours = |file: &Path| file.file_name() == own.file_name();
        let parent = Helper::start("parent");
        assert!(eventually(|| family(parent.pid(), ours).len() == 2));
        let members = family(parent.pid(), ours);
        assert!(family(std::process::id(), ours).contains(&members[1]));
        assert_eq!(family(parent.pid(), |_| false), [parent.pid()]);
        let admit = only_family(parent.pid(), ours);
        assert!(admit(members[1]) && admit(members[1]));
        assert!(!admit(std::process::id()));
        assert!(!end_descendant(parent.pid(), parent.pid(), ours));
        assert!(!end_descendant(parent.pid(), std::process::id(), ours));
        assert!(end_descendant(parent.pid(), members[1], ours));
        assert!(eventually(|| family(parent.pid(), ours).len() == 1));
    }

    #[test]
    fn a_process_steps_back_and_returns() {
        let child = Helper::start("sleep");
        let look = || {
            let process = Process::open(child.pid(), 0).unwrap();
            (process.priority().unwrap(), process.power().map(|power| power.StateMask))
        };
        let before = look();
        let eased = Eased::new(&[child.pid(), u32::MAX]);
        assert_eq!(look().1, before.1.map(|_| PROCESS_POWER_THROTTLING_EXECUTION_SPEED));
        assert_ne!(look().0, windows_sys::Win32::System::Threading::NORMAL_PRIORITY_CLASS);
        drop(eased);
        assert_eq!(look(), before);
        trim(&[child.pid(), u32::MAX]);
    }
}
