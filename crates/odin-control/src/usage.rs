use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes};

use crate::process::{Process, number};

const TOO_OLD: Duration = Duration::from_secs(10);
const FIRST_LOOK: Duration = Duration::from_millis(500);
const TICKS_PER_SECOND: f64 = 10_000_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub pid: u32,
    pub born: u64,
    pub processor: f64,
    pub memory: u64,
    pub network: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    pub processor: f64,
    pub memory: u64,
    pub free: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub machine: Machine,
    pub processes: Vec<Load>,
}

impl Sample {
    pub fn processor(&self) -> f64 {
        self.processes.iter().map(|load| load.processor).sum()
    }

    pub fn memory(&self) -> u64 {
        memory(&self.processes)
    }

    pub fn network(&self) -> Option<f64> {
        self.processes.iter().filter_map(|load| load.network).reduce(|sum, one| sum + one)
    }
}

pub(crate) fn memory(loads: &[Load]) -> u64 {
    loads.iter().map(|load| load.memory).sum()
}

#[derive(Clone, Copy)]
struct Counters {
    at: Instant,
    used: u64,
    network: Option<u64>,
}

struct Look {
    at: Instant,
    busy: u64,
    total: u64,
    processes: HashMap<(u32, u64), Counters>,
}

#[derive(Default)]
pub struct Meter {
    last: Option<Look>,
}

fn machine_times() -> (u64, u64) {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return (0, 0);
    }
    let total = number(kernel).saturating_add(number(user));
    (total.saturating_sub(number(idle)), total)
}

fn machine_memory() -> (u64, u64) {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let known = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    if known { (status.ullTotalPhys, status.ullAvailPhys) } else { (0, 0) }
}

impl Meter {
    pub fn read(&mut self, pids: &[u32]) -> Sample {
        let last = self.last.take();
        let cores = f64::from(unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1));
        let (busy, total) = machine_times();
        let mut seen = HashMap::new();
        let mut processes = Vec::new();
        for &pid in pids {
            let Some(process) = Process::open(pid, 0) else { continue };
            let Some(times) = process.times() else { continue };
            let now = Counters { at: Instant::now(), used: times.used, network: process.network_bytes() };
            let before = last.as_ref().and_then(|last| last.processes.get(&(pid, times.born))).filter(|before| before.at < now.at);
            if seen.insert((pid, times.born), now).is_some() {
                continue;
            }
            let seconds = before.map_or(1.0, |before| now.at.duration_since(before.at).as_secs_f64());
            processes.push(Load {
                pid,
                born: times.born,
                processor: before.map_or(0.0, |before| now.used.saturating_sub(before.used) as f64 / TICKS_PER_SECOND / seconds / cores * 100.0),
                memory: process.private_memory().unwrap_or(0),
                network: before.and_then(|before| Some(now.network?.checked_sub(before.network?)? as f64 / seconds)),
            });
        }
        let processor = last.as_ref().map_or(0.0, |last| {
            let passed = total.saturating_sub(last.total);
            if passed == 0 { 0.0 } else { (busy.saturating_sub(last.busy) as f64 / passed as f64 * 100.0).min(100.0) }
        });
        let (memory, free) = machine_memory();
        self.last = Some(Look { at: Instant::now(), busy, total, processes: seen });
        Sample { machine: Machine { processor, memory, free }, processes }
    }

    pub fn read_comparable(&mut self, pids: &[u32]) -> Sample {
        if self.last.as_ref().is_none_or(|last| last.at.elapsed() > TOO_OLD) {
            self.read(pids);
            std::thread::sleep(FIRST_LOOK);
        }
        self.read(pids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::tests::{Helper, eventually};

    #[test]
    fn a_busy_process_and_a_big_one_show_up() {
        const SIZE: u64 = 64 << 20;
        let (busy, big) = (Helper::start("burn"), Helper::start(&format!("hold {SIZE}")));
        let pids = [busy.pid(), big.pid(), big.pid(), u32::MAX];
        let mut meter = Meter::default();
        assert!(eventually(|| meter.read(&pids).processes.get(1).is_some_and(|load| load.memory > SIZE)));
        std::thread::sleep(Duration::from_millis(300));
        meter.read(&pids);
        std::thread::sleep(Duration::from_millis(700));
        let sample = meter.read_comparable(&pids);
        assert_eq!(sample.processes.len(), 2);
        let cores = f64::from(unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) });
        let share = sample.processes[0].processor * cores;
        assert!(share > 10.0 && share < 115.0, "{share}% of a core");
        assert!(sample.processes[1].processor * cores < 10.0);
        assert!(sample.memory() > SIZE);
        assert!(sample.machine.memory > sample.machine.free && sample.machine.free > 0);
        assert!(sample.machine.processor > 0.0 && sample.machine.processor <= 100.0);
    }

    #[test]
    fn the_first_look_compares_by_itself() {
        let child = Helper::start("burn");
        std::thread::sleep(Duration::from_millis(300));
        let sample = Meter::default().read_comparable(&[child.pid()]);
        assert!(sample.processor() > 0.0);
        assert!(Meter::default().read(&[]).processes.is_empty());
    }
}
