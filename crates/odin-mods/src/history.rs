use std::collections::VecDeque;
use std::time::{Duration, Instant};

const STEPS: usize = 100;
const PAUSE: Duration = Duration::from_millis(700);
const SLIDING: [&str; 15] = [
    "corners",
    "gap",
    "font_size",
    "tab_width",
    "tab_gap",
    "tab_corners",
    "tab_spacing",
    "tab_opacity",
    "backdrop_dim",
    "wallpaper_dim",
    "custom_base",
    "custom_accent",
    "custom_ink",
    "custom_deep",
    "sounds",
];

#[derive(Debug)]
pub struct History<T> {
    past: VecDeque<T>,
    future: Vec<T>,
    last: Option<(&'static str, Instant)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self { past: VecDeque::new(), future: Vec::new(), last: None }
    }
}

impl<T> History<T> {
    pub fn record(&mut self, before: T, changed: &[&'static str], now: Instant) {
        if changed.is_empty() {
            return;
        }
        let sliding = match changed {
            [one] if SLIDING.contains(one) => Some(*one),
            _ => None,
        };
        let goes_on = self.last.is_some_and(|(name, time)| Some(name) == sliding && now.saturating_duration_since(time) <= PAUSE);
        if !goes_on {
            self.past.push_back(before);
            if self.past.len() > STEPS {
                self.past.pop_front();
            }
        }
        self.future.clear();
        self.last = sliding.map(|name| (name, now));
    }

    pub fn undo(&mut self, now: T) -> Result<T, T> {
        self.last = None;
        match self.past.pop_back() {
            Some(before) => {
                self.future.push(now);
                Ok(before)
            }
            None => Err(now),
        }
    }

    pub fn redo(&mut self, now: T) -> Result<T, T> {
        self.last = None;
        match self.future.pop() {
            Some(after) => {
                self.past.push_back(now);
                Ok(after)
            }
            None => Err(now),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_back_and_forth() {
        let mut history = History::default();
        let start = Instant::now();
        history.record(0, &["theme"], start);
        history.record(1, &["theme"], start);
        history.record(2, &[], start);
        assert_eq!(history.undo(2), Ok(1));
        assert_eq!(history.undo(1), Ok(0));
        assert_eq!(history.undo(0), Err(0));
        assert_eq!(history.redo(0), Ok(1));
        history.record(1, &["font"], start);
        assert!(!history.can_redo());
        assert_eq!(history.redo(9), Err(9));
        assert_eq!(history.undo(9), Ok(1));
    }

    #[test]
    fn a_run_of_a_slider_is_one_step() {
        let mut history = History::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for ms in 0..20 {
            history.record(ms, &["gap"], at(ms * 500));
        }
        assert_eq!(history.past, [0]);
        history.record(20, &["corners"], at(9600));
        history.record(21, &["corners"], at(11_000));
        history.record(22, &["corners", "gap"], at(11_001));
        history.record(23, &["corners"], at(11_002));
        assert_eq!(history.past, [0, 20, 21, 22, 23]);
        assert_eq!(history.undo(24), Ok(23));
        history.record(23, &["corners"], at(11_003));
        assert_eq!(history.past, [0, 20, 21, 22, 23]);
    }

    #[test]
    fn only_the_last_hundred_steps_are_kept() {
        let mut history = History::default();
        for n in 0..250 {
            history.record(n, &["theme"], Instant::now());
        }
        assert_eq!((history.past.len(), history.past[0]), (STEPS, 150));
    }
}
