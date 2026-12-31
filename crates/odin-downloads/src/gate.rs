use std::collections::HashMap;
use std::time::{Duration, Instant};

const MOST_WAITING: usize = 20;
const PRESS_LASTS: Duration = Duration::from_secs(1);

#[derive(Debug, Eq, PartialEq)]
pub enum Admission<T> {
    Go(T),
    Ask,
    Waiting,
    Refused,
}

struct Page<T> {
    free: bool,
    last: Option<Instant>,
    waiting: Vec<T>,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self { free: true, last: None, waiting: Vec::new() }
    }
}

pub struct Gate<T> {
    pages: HashMap<u64, Page<T>>,
}

impl<T> Default for Gate<T> {
    fn default() -> Self {
        Self { pages: HashMap::new() }
    }
}

impl<T> Gate<T> {
    pub fn touched(&mut self, page: u64) {
        if let Some(page) = self.pages.get_mut(&page) {
            page.free = true;
        }
    }

    pub fn admit(&mut self, page: u64, pressed: bool, wanted: T) -> Admission<T> {
        self.admit_at(page, pressed, wanted, Instant::now())
    }

    fn admit_at(&mut self, page: u64, pressed: bool, wanted: T, now: Instant) -> Admission<T> {
        let page = self.pages.entry(page).or_default();
        let rested = page.last.is_none_or(|last| now.saturating_duration_since(last) > PRESS_LASTS);
        let go = page.free || (pressed && rested);
        page.free = false;
        page.last = Some(now);
        if go {
            return Admission::Go(wanted);
        }
        if page.waiting.len() >= MOST_WAITING {
            return Admission::Refused;
        }
        page.waiting.push(wanted);
        if page.waiting.len() == 1 { Admission::Ask } else { Admission::Waiting }
    }

    pub fn answer(&mut self, page: u64) -> Vec<T> {
        self.pages.get_mut(&page).map(|page| std::mem::take(&mut page.waiting)).unwrap_or_default()
    }

    pub fn closed(&mut self, page: u64) -> Vec<T> {
        self.pages.remove(&page).map(|page| page.waiting).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gets_one_download_for_each_press() {
        let (mut gate, start) = (Gate::default(), Instant::now());
        assert_eq!(gate.admit_at(1, false, "a", start), Admission::Go("a"));
        assert_eq!(gate.admit_at(1, false, "b", start), Admission::Ask);
        assert_eq!(gate.admit_at(1, true, "c", start), Admission::Waiting);
        assert_eq!(gate.admit_at(2, false, "x", start), Admission::Go("x"));
        gate.touched(1);
        assert_eq!(gate.admit_at(1, false, "d", start), Admission::Go("d"));
        assert_eq!(gate.answer(1), ["b", "c"]);
        assert!(gate.answer(1).is_empty());
        assert_eq!(gate.admit_at(1, true, "e", start + Duration::from_millis(1_500)), Admission::Go("e"));
        assert_eq!(gate.admit_at(1, false, "f", start + Duration::from_secs(9)), Admission::Ask);
        assert_eq!(gate.closed(1), ["f"]);
    }

    #[test]
    fn a_page_cannot_pile_up_questions() {
        let mut gate = Gate::default();
        gate.admit(1, false, 0);
        for number in 0..MOST_WAITING {
            assert_ne!(gate.admit(1, false, number), Admission::Refused);
        }
        assert_eq!(gate.admit(1, false, 99), Admission::Refused);
        assert_eq!(gate.answer(1).len(), MOST_WAITING);
        assert!(gate.answer(7).is_empty());
    }
}
