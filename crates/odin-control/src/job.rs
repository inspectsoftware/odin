use std::collections::{HashMap, HashSet};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_CPU_RATE_CONTROL_ENABLE, JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
    JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION,
    JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS, JobObjectCpuRateControlInformation,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{PROCESS_SET_QUOTA, PROCESS_TERMINATE};

use crate::process::Process;
use crate::usage::Load;

const LEAST_SHARE: f64 = 0.02;
const HELD_BACK: f64 = 0.85;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

impl Refused {
    pub fn key(self) -> &'static str {
        crate::REFUSED
    }
}

pub struct Job {
    handle: OwnedHandle,
    memory: Option<u64>,
}

impl Job {
    pub fn new() -> Result<Self, Refused> {
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(Refused);
        }
        let job = Self { handle: unsafe { OwnedHandle::from_raw_handle(handle) }, memory: None };
        job.write_limits(false)?;
        Ok(job)
    }

    fn handle(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    fn write<T>(&self, kind: JOBOBJECTINFOCLASS, value: &T) -> Result<(), Refused> {
        let done = unsafe { SetInformationJobObject(self.handle(), kind, std::ptr::from_ref(value).cast(), size_of::<T>() as u32) } != 0;
        done.then_some(()).ok_or(Refused)
    }

    fn write_limits(&self, children_leave: bool) -> Result<(), Refused> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        if children_leave {
            limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        }
        if let Some(bytes) = self.memory {
            limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
            limits.JobMemoryLimit = usize::try_from(bytes).unwrap_or(usize::MAX);
        }
        self.write(JobObjectExtendedLimitInformation, &limits)
    }

    pub fn add(&self, pid: u32) -> Result<(), Refused> {
        let process = Process::open(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE).ok_or(Refused)?;
        let done = unsafe { AssignProcessToJobObject(self.handle(), process.handle()) } != 0;
        done.then_some(()).ok_or(Refused)
    }

    pub fn holds(&self, pid: u32) -> bool {
        let mut inside = 0;
        Process::open(pid, 0).is_some_and(|process| unsafe { IsProcessInJob(process.handle(), self.handle(), &mut inside) } != 0) && inside != 0
    }

    pub fn limit_processor(&self, percent: Option<f64>) -> Result<(), Refused> {
        let (flags, rate) = match percent {
            Some(percent) => (JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP, (percent * 100.0).round().clamp(1.0, 10_000.0) as u32),
            None => (0, 0),
        };
        self.write(
            JobObjectCpuRateControlInformation,
            &JOBOBJECT_CPU_RATE_CONTROL_INFORMATION { ControlFlags: flags, Anonymous: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0 { CpuRate: rate } },
        )
    }

    pub fn limit_memory(&mut self, bytes: Option<u64>) -> Result<(), Refused> {
        let before = std::mem::replace(&mut self.memory, bytes);
        self.write_limits(false).inspect_err(|_| self.memory = before)
    }

    pub fn launch_outside<R>(&self, launch: impl FnOnce() -> R) -> R {
        let _ = self.write_limits(true);
        let result = launch();
        let _ = self.write_limits(false);
        result
    }
}

struct Share {
    job: Job,
    percent: Option<f64>,
}

impl Share {
    fn of(pid: u32) -> Result<Self, Refused> {
        let job = Job::new()?;
        job.add(pid)?;
        Ok(Self { job, percent: None })
    }

    fn set(&mut self, percent: Option<f64>) -> Result<(), Refused> {
        if self.percent != percent {
            self.job.limit_processor(percent)?;
            self.percent = percent;
        }
        Ok(())
    }
}

type Identity = (u32, u64);

pub struct ProcessorLimit {
    root: u32,
    main: Option<Share>,
    apart: HashMap<Identity, Share>,
    inside: HashSet<Identity>,
    budget: Option<f64>,
}

fn divide(total: f64, parts: &[(f64, f64)]) -> Vec<f64> {
    let wishes: Vec<f64> = parts
        .iter()
        .map(|&(used, share)| (used * if share > 0.0 && used > share * HELD_BACK { 2.0 } else { 1.25 }).max(total * LEAST_SHARE))
        .collect();
    let sum: f64 = wishes.iter().sum();
    if sum >= total {
        wishes.iter().map(|wish| wish * total / sum).collect()
    } else {
        wishes.iter().map(|wish| wish + (total - sum) / parts.len() as f64).collect()
    }
}

impl ProcessorLimit {
    pub fn new(root: u32) -> Self {
        Self { root, main: None, apart: HashMap::new(), inside: HashSet::new(), budget: None }
    }

    pub fn set(&mut self, percent: Option<f64>) -> Result<(), Refused> {
        self.budget = None;
        if self.main.is_none() && percent.is_some() {
            self.main = Some(Share::of(self.root)?);
        }
        if let Some(main) = &mut self.main {
            main.set(percent)?;
        }
        if percent.is_none() {
            for share in self.apart.values_mut() {
                share.set(None)?;
            }
        }
        self.budget = percent;
        Ok(())
    }

    pub fn share(&mut self, loads: &[Load]) -> bool {
        let (Some(budget), Some(main)) = (self.budget, &mut self.main) else { return false };
        let alive: HashSet<Identity> = loads.iter().map(|load| (load.pid, load.born)).collect();
        self.inside.retain(|process| alive.contains(process));
        self.apart.retain(|process, _| alive.contains(process));
        for &process in &alive {
            if self.inside.contains(&process) || self.apart.contains_key(&process) {
                continue;
            }
            if main.job.holds(process.0) || main.job.add(process.0).is_ok() {
                self.inside.insert(process);
            } else if let Ok(share) = Share::of(process.0) {
                self.apart.insert(process, share);
            }
        }
        let used: f64 = loads.iter().filter(|load| !self.apart.contains_key(&(load.pid, load.born))).map(|load| load.processor).sum();
        let mut boxes = vec![(used, main)];
        for (process, share) in &mut self.apart {
            let used = loads.iter().find(|load| (load.pid, load.born) == *process).map_or(0.0, |load| load.processor);
            boxes.push((used, share));
        }
        let parts: Vec<(f64, f64)> = boxes.iter().map(|(used, share)| (*used, share.percent.unwrap_or(0.0))).collect();
        let mut plan: Vec<(f64, &mut Share)> = divide(budget, &parts).into_iter().zip(boxes.into_iter().map(|(_, share)| share)).collect();
        plan.sort_by(|(a, x), (b, y)| (a - x.percent.unwrap_or(100.0)).total_cmp(&(b - y.percent.unwrap_or(100.0))));
        for (percent, share) in plan {
            let _ = share.set(Some(percent));
        }
        !self.apart.is_empty()
    }

    pub fn launch_outside<R>(&self, launch: impl FnOnce() -> R) -> R {
        match &self.main {
            Some(main) => main.job.launch_outside(launch),
            None => launch(),
        }
    }
}

impl Drop for ProcessorLimit {
    fn drop(&mut self) {
        let _ = self.set(None);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::process::tests::{Helper, eventually};
    use crate::usage::Meter;

    fn cores() -> f64 {
        std::thread::available_parallelism().map_or(1.0, |count| count.get() as f64)
    }

    fn measure(pids: &[u32], time: Duration) -> Vec<Load> {
        let mut meter = Meter::default();
        meter.read(pids);
        std::thread::sleep(time);
        meter.read(pids).processes
    }

    #[test]
    fn the_cap_holds_can_be_changed_and_goes_away() {
        let child = Helper::start("burn");
        let pids = [child.pid()];
        let core = 100.0 / cores();
        let load = || {
            std::thread::sleep(Duration::from_millis(500));
            measure(&pids, Duration::from_millis(1500))[0].processor / core
        };
        let mut limit = ProcessorLimit::new(child.pid());
        assert!(!limit.share(&[]));
        limit.set(Some(core * 0.2)).unwrap();
        let held = load();
        limit.set(Some(core * 0.7)).unwrap();
        let wider = load();
        limit.set(None).unwrap();
        let after = load();
        println!("two tenths: {held:.3}, seven tenths: {wider:.3}, off: {after:.3} of a core");
        assert!(held > 0.08 && held < 0.32, "{held}");
        assert!(wider > held * 1.4 && wider < 0.95, "{wider}");
        assert!(after > wider * 1.1, "{after}");
    }

    #[test]
    fn processes_older_than_the_limit_share_it() {
        let children = [Helper::start("burn"), Helper::start("burn"), Helper::start("burn")];
        let pids = children.each_ref().map(Helper::pid);
        let sandbox = Job::new().unwrap();
        sandbox.add(pids[2]).unwrap();
        let total = 1.5 * 100.0 / cores();
        let mut limit = ProcessorLimit::new(pids[0]);
        limit.set(Some(total)).unwrap();
        for _ in 0..4 {
            assert!(limit.share(&measure(&pids, Duration::from_millis(500))));
        }
        let used: f64 = measure(&pids, Duration::from_millis(1500)).iter().map(|load| load.processor).sum();
        println!("three processes used {used:.2} of {total:.2} per cent of the machine");
        assert!(used > total * 0.4 && used < total * 1.5, "{used} of {total}");
        assert!(limit.inside.len() == 2 && limit.apart.len() == 1);
        limit.set(None).unwrap();
        assert!(!limit.share(&measure(&pids, Duration::from_millis(100))));
    }

    #[test]
    fn a_box_inside_the_box_of_the_browser_takes_more_processes() {
        let children = [Helper::start("sleep"), Helper::start("sleep")];
        let (outer, inner) = (Job::new().unwrap(), Job::new().unwrap());
        for child in &children {
            outer.add(child.pid()).unwrap();
        }
        for child in &children {
            inner.add(child.pid()).unwrap();
            assert!(inner.holds(child.pid()) && outer.holds(child.pid()));
        }
        assert!(!inner.holds(std::process::id()));
        assert_eq!(inner.add(u32::MAX), Err(Refused));
        assert_eq!(Refused.key(), crate::REFUSED);
    }

    #[test]
    fn memory_over_the_cap_is_not_given() {
        let mut job = Job::new().unwrap();
        job.limit_memory(Some(200 << 20)).unwrap();
        let mut big = Helper::start("wait and hold 400000000");
        job.add(big.pid()).unwrap();
        assert!(eventually(|| big.0.try_wait().unwrap().is_some_and(|status| !status.success())));
        job.limit_memory(None).unwrap();
        let mut free = Helper::start("wait and hold 400000000");
        job.add(free.pid()).unwrap();
        assert!(eventually(|| measure(&[free.pid()], Duration::ZERO)[0].memory > 400_000_000));
        assert!(free.0.try_wait().unwrap().is_none());
    }

    #[test]
    fn a_budget_is_divided_by_need() {
        let shares = divide(40.0, &[(30.0, 20.0), (1.0, 20.0)]);
        assert!(shares[0] > shares[1] && (shares.iter().sum::<f64>() - 40.0).abs() < 1e-9);
        let quiet = divide(40.0, &[(0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(quiet, [20.0, 20.0]);
        assert!(divide(10.0, &[(500.0, 1.0); 100]).iter().all(|share| *share > 0.0));
    }

    #[test]
    fn programs_launched_outside_do_not_inherit_the_limit() {
        let parent = Helper::start("launcher");
        let job = Job::new().unwrap();
        job.add(parent.pid()).unwrap();
        let own = std::env::current_exe().unwrap();
        let child = || crate::process::family(parent.pid(), |file| file.file_name() == own.file_name()).get(1).copied();
        job.launch_outside(|| assert!(eventually(|| child().is_some())));
        assert!(job.holds(parent.pid()) && !job.holds(child().unwrap()));
    }
}
