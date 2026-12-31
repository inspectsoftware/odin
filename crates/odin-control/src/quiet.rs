use std::collections::{BTreeSet, HashSet};
use std::time::{Duration, Instant};

use crate::pages::Page;

pub const LIFE_ORDER: &str = "Page.setWebLifecycleState";

const SETTLE: Duration = Duration::from_secs(10);
const AGAIN: Duration = Duration::from_secs(60);
const TRIM: Duration = Duration::from_secs(55);

#[derive(Clone, Copy, Debug)]
pub struct Scene<'a> {
    pub unseen: bool,
    pub downloading: bool,
    pub pages: &'a [Page],
    pub processes: &'a [u32],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Orders {
    pub freeze: Vec<u64>,
    pub thaw: Vec<u64>,
    pub step_back: bool,
    pub trim: Vec<u32>,
    pub again: Option<Instant>,
}

#[derive(Default)]
pub struct Quiet {
    since: Option<Instant>,
    frozen: BTreeSet<u64>,
    trimmed: bool,
    settled: bool,
}

fn may_rest(page: &Page) -> bool {
    !page.loading && !page.is_busy() && !page.had_sound && !page.may_notify
}

impl Quiet {
    pub fn is_settled(&self) -> bool {
        self.settled
    }

    pub fn look(&mut self, now: Instant, scene: &Scene) -> Orders {
        if !scene.unseen {
            let thaw = std::mem::take(self).frozen.into_iter().collect();
            return Orders { thaw, ..Orders::default() };
        }
        let since = *self.since.get_or_insert(now);
        if now < since + SETTLE {
            return Orders { again: Some(since + SETTLE), ..Orders::default() };
        }
        self.settled = true;
        let mut orders = Orders::default();
        let mut waiting = false;
        self.frozen.retain(|id| scene.pages.iter().any(|page| page.id == *id));
        for page in scene.pages {
            if page.small_window || page.inspected {
                if self.frozen.remove(&page.id) {
                    orders.thaw.push(page.id);
                }
            } else if !may_rest(page) {
                waiting |= !self.frozen.contains(&page.id);
            } else if self.frozen.insert(page.id) {
                orders.freeze.push(page.id);
            }
        }
        let loud = scene.downloading || scene.pages.iter().any(|page| page.audible || page.capturing || page.small_window);
        orders.step_back = !loud;
        if !self.trimmed && now >= since + TRIM {
            self.trimmed = true;
            orders.trim = if loud { self.resting(scene) } else { scene.processes.to_vec() };
        }
        let trim = (!self.trimmed).then_some(since + TRIM);
        orders.again = trim.into_iter().chain(waiting.then_some(now + AGAIN)).min();
        orders
    }

    fn resting(&self, scene: &Scene) -> Vec<u32> {
        let awake: HashSet<u32> = scene.pages.iter().filter(|page| !self.frozen.contains(&page.id)).map(|page| page.process).collect();
        let resting: BTreeSet<u32> = scene.pages.iter().map(|page| page.process).filter(|process| !awake.contains(process)).collect();
        resting.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn page(id: u64) -> Page {
        Page { id, process: id as u32, ..Page::default() }
    }

    fn scene<'a>(pages: &'a [Page]) -> Scene<'a> {
        Scene { unseen: true, downloading: false, pages, processes: &[1, 2, 3, 100] }
    }

    #[test]
    fn a_short_look_away_changes_nothing() {
        let (mut quiet, start, pages) = (Quiet::default(), Instant::now(), [page(1)]);
        assert_eq!(quiet.look(start, &scene(&pages)), Orders { again: Some(start + SETTLE), ..Orders::default() });
        assert_eq!(quiet.look(start + 9 * SECOND, &Scene { unseen: false, ..scene(&pages) }), Orders::default());
        assert_eq!(quiet.look(start + 11 * SECOND, &scene(&pages)).again, Some(start + 21 * SECOND));
        assert!(!quiet.is_settled());
    }

    #[test]
    fn silent_pages_rest_and_wake_at_once() {
        let (mut quiet, start) = (Quiet::default(), Instant::now());
        let pages = [page(1), Page { audible: true, ..page(2) }, Page { may_notify: true, ..page(3) }];
        quiet.look(start, &scene(&pages));
        let orders = quiet.look(start + SETTLE, &scene(&pages));
        assert_eq!((orders.freeze, orders.step_back, orders.again), (vec![1], false, Some(start + TRIM)));
        let calm = [page(1), page(2), Page { may_notify: true, ..page(3) }];
        let orders = quiet.look(start + 20 * SECOND, &scene(&calm));
        assert_eq!((orders.freeze, orders.step_back), (vec![2], true));
        let orders = quiet.look(start + TRIM, &scene(&calm));
        assert_eq!((orders.trim, orders.again), (vec![1, 2, 3, 100], Some(start + TRIM + AGAIN)));
        assert!(quiet.look(start + 60 * SECOND, &scene(&calm)).trim.is_empty());
        let back = quiet.look(start + 61 * SECOND, &Scene { unseen: false, ..scene(&calm) });
        assert_eq!(back, Orders { thaw: vec![1, 2], ..Orders::default() });
        assert!(!quiet.is_settled());
    }

    #[test]
    fn with_a_small_window_only_resting_processes_are_trimmed() {
        let (mut quiet, start) = (Quiet::default(), Instant::now());
        let pages = [page(1), Page { process: 1, ..page(2) }, page(3)];
        quiet.look(start, &scene(&pages));
        assert_eq!(quiet.look(start + SETTLE, &scene(&pages)).freeze, [1, 2, 3]);
        let popped = [page(1), Page { small_window: true, ..pages[1] }, page(3)];
        let orders = quiet.look(start + TRIM, &scene(&popped));
        assert_eq!((orders.thaw, orders.step_back, orders.trim, orders.again), (vec![2], false, vec![3], None));
        assert_eq!(quiet.look(start + 70 * SECOND, &scene(&pages)).freeze, [2]);
    }

    #[test]
    fn a_download_keeps_odin_at_its_speed() {
        let (mut quiet, start) = (Quiet::default(), Instant::now());
        quiet.look(start, &scene(&[]));
        assert!(!quiet.look(start + SETTLE, &Scene { downloading: true, ..scene(&[]) }).step_back);
        assert!(quiet.look(start + SETTLE, &scene(&[])).step_back);
    }
}
