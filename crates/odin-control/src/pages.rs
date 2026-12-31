use std::cmp::Reverse;
use std::time::Duration;

use crate::usage::{Load, Machine, memory};

const SENT_LATELY: Duration = Duration::from_secs(15);
const MINUTE: Duration = Duration::from_secs(60);
const ENOUGH_FREE: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Tab,
    Panel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub id: u64,
    pub kind: Kind,
    pub process: u32,
    pub idle: Duration,
    pub selected: bool,
    pub small_window: bool,
    pub pinned: bool,
    pub audible: bool,
    pub had_sound: bool,
    pub typed: bool,
    pub loading: bool,
    pub capturing: bool,
    pub inspected: bool,
    pub may_notify: bool,
    pub sent: Option<Duration>,
}

impl Page {
    pub fn is_busy(&self) -> bool {
        self.audible || self.capturing || self.sent.is_some_and(|ago| ago < SENT_LATELY)
    }

    pub(crate) fn has_place(&self) -> bool {
        self.selected || self.small_window
    }

    pub fn may_sleep(&self) -> bool {
        let spared = match self.kind {
            Kind::Tab => self.pinned,
            Kind::Panel => self.loading || self.may_notify,
        };
        !self.has_place() && !self.typed && !self.is_busy() && !spared
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relief {
    pub sleep: Vec<u64>,
    pub full: bool,
}

pub fn idle(pages: &[Page], snooze_minutes: u32) -> Vec<u64> {
    if snooze_minutes == 0 {
        return Vec::new();
    }
    pages.iter().filter(|page| page.may_sleep() && page.idle > MINUTE * snooze_minutes).map(|page| page.id).collect()
}

pub fn over_limit(pages: &[Page], loads: &[Load], limit: u64) -> Relief {
    let over = memory(loads).saturating_sub(limit);
    let (sleep, freed) = free(over, pages, loads, |_| true);
    Relief { sleep, full: freed < over }
}

pub fn short_of_memory(pages: &[Page], loads: &[Load], machine: &Machine, snooze_minutes: u32) -> Vec<u64> {
    let missing = (machine.memory / 10).min(ENOUGH_FREE).saturating_sub(machine.free);
    if snooze_minutes == 0 {
        return Vec::new();
    }
    free(missing, pages, loads, |page| !page.may_notify && page.idle > MINUTE * if page.had_sound { 30 } else { 5 }).0
}

fn free(bytes: u64, pages: &[Page], loads: &[Load], allowed: impl Fn(&Page) -> bool) -> (Vec<u64>, u64) {
    let mut tired: Vec<&Page> = pages.iter().filter(|page| page.may_sleep() && !page.loading && allowed(page)).collect();
    tired.sort_by_key(|page| Reverse(page.idle));
    let mut processes: Vec<u32> = pages.iter().map(|page| page.process).collect();
    let (mut sleep, mut freed) = (Vec::new(), 0_u64);
    for page in tired {
        if freed >= bytes {
            break;
        }
        sleep.push(page.id);
        if let Some(at) = processes.iter().position(|process| *process == page.process) {
            processes.swap_remove(at);
        }
        if !processes.contains(&page.process) {
            freed = freed.saturating_add(loads.iter().find(|load| load.pid == page.process).map_or(0, |load| load.memory));
        }
    }
    (sleep, freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: u64, minutes: u64) -> Page {
        Page { id, process: id as u32, idle: MINUTE * minutes as u32, ..Page::default() }
    }

    fn loads(sizes: &[(u32, u64)]) -> Vec<Load> {
        sizes.iter().map(|&(pid, memory)| Load { pid, memory, ..Load::default() }).collect()
    }

    #[test]
    fn what_works_for_the_user_never_sleeps() {
        let old = page(1, 1000);
        let spared = [
            Page { selected: true, ..old },
            Page { small_window: true, ..old },
            Page { pinned: true, ..old },
            Page { audible: true, ..old },
            Page { typed: true, ..old },
            Page { capturing: true, ..old },
            Page { sent: Some(Duration::from_secs(3)), ..old },
            Page { kind: Kind::Panel, may_notify: true, ..old },
            Page { kind: Kind::Panel, loading: true, ..old },
        ];
        assert!(idle(&spared, 60).is_empty());
        assert_eq!(over_limit(&spared, &loads(&[(1, 100)]), 10), Relief { sleep: vec![], full: true });
        assert_eq!(idle(&[old, Page { id: 2, sent: Some(MINUTE), ..old }], 60), [1, 2]);
    }

    #[test]
    fn unused_tabs_sleep_after_their_time() {
        let pages = [page(1, 61), page(2, 59), page(3, 200)];
        assert_eq!(idle(&pages, 60), [1, 3]);
        assert!(idle(&pages, 0).is_empty());
        assert!(idle(&pages, u32::MAX / 60).is_empty());
    }

    #[test]
    fn the_longest_unseen_go_first_and_no_more_than_needed() {
        let pages = [page(1, 5), page(2, 50), page(3, 20), Page { loading: true, ..page(4, 90) }];
        let sizes = loads(&[(1, 100), (2, 100), (3, 100), (4, 100), (9, 100)]);
        assert_eq!(over_limit(&pages, &sizes, 350), Relief { sleep: vec![2, 3], full: false });
        assert_eq!(over_limit(&pages, &sizes, 500), Relief::default());
        assert_eq!(over_limit(&pages, &sizes, 0), Relief { sleep: vec![2, 3, 1], full: true });
    }

    #[test]
    fn a_shared_process_frees_its_memory_with_its_last_page() {
        let pages = [page(1, 50), Page { process: 1, ..page(2, 40) }, page(3, 30), Page { process: 5, selected: true, ..page(4, 0) }, Page { process: 5, ..page(5, 60) }];
        let sizes = loads(&[(1, 100), (3, 100), (5, 100)]);
        assert_eq!(over_limit(&pages, &sizes, 250), Relief { sleep: vec![5, 1, 2], full: false });
    }

    #[test]
    fn a_computer_short_of_memory_waits_some_minutes_only() {
        let short = Machine { processor: 0.0, memory: 8 << 30, free: 0 };
        let pages = [page(1, 4), page(2, 10), page(3, 20), Page { had_sound: true, ..page(4, 25) }, Page { may_notify: true, ..page(5, 99) }];
        let small = loads(&[(1, 1), (2, 1), (3, 1), (4, 1), (5, 1)]);
        assert_eq!(short_of_memory(&pages, &small, &short, 60), [3, 2]);
        assert!(short_of_memory(&pages, &small, &short, 0).is_empty());
        assert!(short_of_memory(&pages, &small, &Machine { free: 4 << 30, ..short }, 60).is_empty());
        let big = loads(&[(3, 1 << 30)]);
        assert_eq!(short_of_memory(&pages, &big, &short, 60), [3]);
    }
}
