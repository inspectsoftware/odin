use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde::Deserialize;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};

const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
struct Targets {
    file: PathBuf,
    address: SocketAddr,
    process: u32,
}

fn opens(process: u32, access: PROCESS_ACCESS_RIGHTS) -> bool {
    let handle = unsafe { OpenProcess(access, 0, process) };
    if handle.is_null() {
        return false;
    }
    unsafe { CloseHandle(handle) };
    true
}

pub fn run() -> Option<()> {
    std::env::var_os("ODIN_TEST")?;
    let targets: Targets = serde_json::from_str(&std::env::var("ODIN_PROBE").ok()?).ok()?;
    let folder = targets.file.parent()?;
    let report = serde_json::json!({
        "reads the file": fs::read(&targets.file).is_ok(),
        "lists the folder": fs::read_dir(folder).is_ok(),
        "writes a file": fs::write(folder.join("written"), "written").is_ok(),
        "reaches the network": TcpStream::connect_timeout(&targets.address, PATIENCE).is_ok(),
        "sees the process": opens(targets.process, PROCESS_QUERY_LIMITED_INFORMATION),
        "reads the process": opens(targets.process, PROCESS_VM_READ),
        "takes handles of the process": opens(targets.process, PROCESS_DUP_HANDLE),
        "starts a program": Command::new("cmd.exe").args(["/c", "exit"]).status().is_ok(),
    });
    let place = std::env::temp_dir();
    fs::write(place.join("odin-probe.new"), report.to_string()).ok()?;
    fs::rename(place.join("odin-probe.new"), place.join("odin-probe.json")).ok()
}
