use std::collections::HashMap;
use std::time::{Duration, Instant};

use url::Url;

pub const LOWER: &str = include_str!("quality.js");
pub const RAISE: &str = r#"window[Symbol.for("odin.quality")]?.undo()"#;

const DELAY: Duration = Duration::from_secs(60);
const HOSTS: [&str; 4] = ["www.youtube.com", "m.youtube.com", "music.youtube.com", "www.youtube-nocookie.com"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Low,
    Later,
    Nothing,
}

impl Answer {
    pub fn from_page(text: &str) -> Self {
        match text {
            "low" => Self::Low,
            "later" => Self::Later,
            _ => Self::Nothing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Lower(u64),
    Raise(u64),
}

#[derive(Default)]
struct Video {
    low: bool,
    due: Option<Instant>,
}

#[derive(Default)]
pub struct Quality {
    playing: HashMap<u64, Video>,
}

pub fn is_for(frame: &str) -> bool {
    Url::parse(frame).is_ok_and(|url| url.scheme() == "https" && url.port().is_none() && url.host_str().is_some_and(|host| HOSTS.contains(&host)))
}

impl Quality {
    pub fn started<'a>(&mut self, page: u64, frames: impl IntoIterator<Item = &'a str>) -> bool {
        if !self.playing.contains_key(&page) && frames.into_iter().any(is_for) {
            self.playing.insert(page, Video::default());
        }
        self.playing.get(&page).is_some_and(|video| video.low)
    }

    pub fn gone(&mut self, page: u64) {
        self.playing.remove(&page);
    }

    pub fn due(&self) -> Option<Instant> {
        self.playing.values().filter_map(|video| video.due).min()
    }

    pub fn look(&mut self, now: Instant, on: bool, in_sight: impl Fn(u64) -> bool) -> Vec<Order> {
        let mut orders = Vec::new();
        for (&page, video) in &mut self.playing {
            if !on || in_sight(page) {
                video.due = None;
                if std::mem::take(&mut video.low) {
                    orders.push(Order::Raise(page));
                }
            } else if !video.low && *video.due.get_or_insert(now + DELAY) <= now {
                *video = Video { low: true, due: None };
                orders.push(Order::Lower(page));
            }
        }
        orders
    }

    pub fn answered(&mut self, now: Instant, page: u64, answers: &[Answer]) {
        let Some(video) = self.playing.get_mut(&page).filter(|video| video.low) else { return };
        if !answers.contains(&Answer::Low) {
            let due = if answers.contains(&Answer::Later) { Some(now + DELAY) } else { None };
            *video = Video { low: false, due };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: &str = "https://www.youtube.com/watch?v=1";

    #[test]
    fn only_the_real_addresses_of_the_site_count() {
        assert!(is_for(FILM) && is_for("https://www.youtube-nocookie.com/embed/1"));
        for other in ["http://www.youtube.com/", "https://www.youtube.com.evil.example/", "https://www.youtube.com:8443/", "https://evil.example/www.youtube.com", "www.youtube.com", ""] {
            assert!(!is_for(other), "{other}");
        }
    }

    #[test]
    fn a_video_out_of_sight_is_lowered_after_a_minute_and_raised_at_once() {
        let (mut quality, start) = (Quality::default(), Instant::now());
        assert!(!quality.started(1, ["https://a.example/", FILM]));
        assert!(!quality.started(2, ["https://a.example/"]));
        assert!(quality.look(start, true, |_| true).is_empty() && quality.due().is_none());
        assert!(quality.look(start, true, |_| false).is_empty());
        assert_eq!(quality.due(), Some(start + DELAY));
        assert_eq!(quality.look(start + DELAY, true, |_| false), [Order::Lower(1)]);
        quality.answered(start + DELAY, 1, &[Answer::Nothing, Answer::from_page("low")]);
        assert!(quality.look(start + 3 * DELAY, true, |_| false).is_empty() && quality.due().is_none());
        assert!(quality.started(1, []));
        assert_eq!(quality.look(start + 3 * DELAY, true, |_| true), [Order::Raise(1)]);
        assert!(quality.look(start + 3 * DELAY, true, |_| true).is_empty());
    }

    #[test]
    fn a_video_in_a_small_picture_is_asked_again_and_a_paused_one_is_not() {
        let (mut quality, start) = (Quality::default(), Instant::now());
        quality.started(1, [FILM]);
        quality.look(start, true, |_| false);
        let later = start + DELAY;
        assert_eq!(quality.look(later, true, |_| false), [Order::Lower(1)]);
        quality.answered(later, 1, &[Answer::from_page("later")]);
        assert_eq!(quality.due(), Some(later + DELAY));
        assert_eq!(quality.look(later + DELAY, true, |_| false), [Order::Lower(1)]);
        quality.answered(later + DELAY, 1, &[Answer::from_page("nonsense")]);
        assert!(quality.due().is_none());
        assert!(quality.look(later + DELAY, false, |_| false).is_empty());
        quality.gone(1);
        quality.answered(later, 1, &[Answer::Later]);
        assert!(quality.due().is_none());
    }
}
