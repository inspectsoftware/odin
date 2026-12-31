use std::ffi::c_void;
use std::fmt::Write;

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const FRAMES: usize = 40;

pub fn windows() -> String {
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    unsafe { RtlGetVersion(&raw mut info) };
    format!("{}.{}.{} {}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber, std::env::consts::ARCH)
}

pub fn memory() -> String {
    let mut all = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let mut own = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        GlobalMemoryStatusEx(&raw mut all);
        K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut own, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
    }
    let gb = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    format!(
        "{:.1} GB in the computer, {:.1} GB free, {:.1} GB used by the main process",
        gb(all.ullTotalPhys),
        gb(all.ullAvailPhys),
        gb(own.WorkingSetSize as u64)
    )
}

pub fn frames() -> String {
    let mut addresses = [std::ptr::null_mut::<c_void>(); FRAMES];
    let count = unsafe { RtlCaptureStackBackTrace(1, FRAMES as u32, addresses.as_mut_ptr(), std::ptr::null_mut()) };
    addresses.iter().take(count.into()).fold(String::new(), |mut out, address| {
        let _ = writeln!(out, "    at {}", place(*address));
        out
    })
}

fn place(address: *mut c_void) -> String {
    let mut module = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let known = unsafe { GetModuleHandleExW(flags, address.cast(), &raw mut module) } != 0;
    if !known {
        return "generated code".into();
    }
    let mut path = [0_u16; 512];
    let length = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&path[..length.min(path.len())]);
    let name = path.rsplit('\\').next().unwrap_or_default();
    format!("{name}+0x{:x}", (address as usize).wrapping_sub(module as usize))
}

pub fn tail_of(source: &str) -> String {
    let parts: Vec<&str> = source.split(['\\', '/']).collect();
    parts[parts.len().saturating_sub(4)..].join("/")
}
