use std::collections::HashSet;
use std::time::Duration;

use crate::pages::Page;
use crate::usage::Load;

pub const COLLECT_ORDER: &str = "HeapProfiler.collectGarbage";
pub const PRESSURE_ORDER: &str = "Memory.simulatePressureNotification";
pub const PRESSURE_LEVELS: [&str; 2] = ["critical", "moderate"];
pub const CARD_AFTER_CLOSING: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(15)];

const SETTLE: Duration = Duration::from_secs(10);
const HEAVY: u64 = 200 << 20;
const HEAVY_CARD: u64 = 300 << 20;

pub fn card_is_full(graphics: &Load) -> bool {
    graphics.memory > HEAVY_CARD
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidying {
    pub collect: Vec<u64>,
    pub again: Option<Duration>,
}

#[derive(Default)]
pub struct Tidy {
    done: HashSet<u64>,
}

impl Tidy {
    pub fn look(&mut self, pages: &[Page], loads: &[Load], settled: bool) -> Tidying {
        let in_sight: HashSet<u32> = pages.iter().filter(|page| page.has_place()).map(|page| page.process).collect();
        let mut heavy: HashSet<u32> = loads.iter().filter(|load| load.memory > HEAVY && !in_sight.contains(&load.pid)).map(|load| load.pid).collect();
        self.done.retain(|id| pages.iter().any(|page| page.id == *id && !page.has_place()));
        let mut tidying = Tidying::default();
        for page in pages.iter().filter(|page| !page.has_place()) {
            if self.done.contains(&page.id) {
                continue;
            }
            if page.idle < SETTLE || page.loading {
                let wait = SETTLE.checked_sub(page.idle).filter(|wait| !wait.is_zero()).unwrap_or(SETTLE);
                tidying.again = Some(tidying.again.map_or(wait, |again| again.max(wait)));
                continue;
            }
            self.done.insert(page.id);
            if heavy.remove(&page.process) && !page.inspected && !page.capturing && !settled {
                tidying.collect.push(page.id);
            }
        }
        tidying
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(id: u64, seconds: u64) -> Page {
        Page { id, process: id as u32, idle: Duration::from_secs(seconds), ..Page::default() }
    }

    fn heavy(pids: &[u32]) -> Vec<Load> {
        pids.iter().map(|&pid| Load { pid, memory: HEAVY + 1, ..Load::default() }).collect()
    }

    #[test]
    fn a_heavy_tab_is_tidied_once_after_each_visit() {
        let mut tidy = Tidy::default();
        let loads = heavy(&[1]);
        assert_eq!(tidy.look(&[left(1, 4), left(2, 99)], &loads, false), Tidying { collect: vec![], again: Some(Duration::from_secs(6)) });
        assert_eq!(tidy.look(&[left(1, 11)], &loads, false).collect, [1]);
        assert_eq!(tidy.look(&[left(1, 21)], &loads, false), Tidying::default());
        tidy.look(&[Page { selected: true, ..left(1, 0) }], &loads, false);
        assert_eq!(tidy.look(&[left(1, 11)], &loads, false).collect, [1]);
    }

    #[test]
    fn nothing_in_sight_loses_a_moment() {
        let shared = [left(1, 60), Page { process: 1, selected: true, ..left(2, 0) }];
        assert!(Tidy::default().look(&shared, &heavy(&[1]), false).collect.is_empty());
        let both = [left(1, 60), Page { process: 1, ..left(2, 60) }, Page { capturing: true, ..left(3, 60) }];
        assert_eq!(Tidy::default().look(&both, &heavy(&[1, 3]), false).collect, [1]);
        assert!(Tidy::default().look(&both, &heavy(&[1, 3]), true).collect.is_empty());
        assert!(card_is_full(&Load { memory: 400 << 20, ..Load::default() }) && !card_is_full(&Load::default()));
    }
}
