use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::downloads::{DownloadedFile, Removal};
use crate::overview::Visit;
use crate::text::{Question, Text, Value};
use crate::total;

const MB: u64 = 1024 * 1024;
const ENGINE_MOST: u32 = 2047;
const SHOWN_NAMES: usize = 5;

const AFTER_START: Duration = Duration::from_secs(60);
const AFTER_DOWNLOAD: Duration = Duration::from_secs(3);
const AFTER_CHANGE: Duration = Duration::from_secs(1);
const PAUSE: Duration = Duration::from_secs(10 * 60);
const RARELY: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Cache,
    Downloads,
    History,
}

impl Limit {
    pub const ALL: [Self; 3] = [Self::Cache, Self::Downloads, Self::History];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cache => "Cached files",
            Self::Downloads => "Downloaded files",
            Self::History => "History",
        }
    }

    pub fn range(self) -> RangeInclusive<u32> {
        match self {
            Self::Cache => 50..=ENGINE_MOST,
            Self::Downloads => 1..=100 * 1024 * 1024,
            Self::History => 1..=1024,
        }
    }

    pub fn clamp(self, mb: f64) -> u32 {
        (mb.round() as u32).clamp(*self.range().start(), *self.range().end())
    }

    pub fn range_text(self) -> Text {
        let bytes = |mb: u32| Value::Bytes(u64::from(mb) * MB);
        let most = *self.range().end();
        let shown = if most == ENGINE_MOST { most + 1 } else { most };
        Text::Filled("From {min} to {max}", vec![("min", bytes(*self.range().start())), ("max", bytes(shown))])
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(from = "Json")]
pub struct Storage {
    pub cache: bool,
    pub cache_mb: u32,
    pub downloads: bool,
    pub downloads_mb: u32,
    pub history: bool,
    pub history_mb: u32,
    pub downloads_forever: bool,
}

impl Default for Storage {
    fn default() -> Self {
        Self { cache: false, cache_mb: 1024, downloads: false, downloads_mb: 2048, history: false, history_mb: 20, downloads_forever: false }
    }
}

impl From<Json> for Storage {
    fn from(saved: Json) -> Self {
        let usual = Self::default();
        let on = |key: &str| saved.get(key) == Some(&Json::Bool(true));
        let mb = |key: &str| saved.get(key).and_then(Json::as_f64).filter(|mb| *mb >= 0.0).map(|mb| mb.round() as u32);
        Self {
            cache: on("cache"),
            cache_mb: mb("cache_mb").unwrap_or(usual.cache_mb),
            downloads: on("downloads"),
            downloads_mb: mb("downloads_mb").unwrap_or(usual.downloads_mb),
            history: on("history"),
            history_mb: mb("history_mb").unwrap_or(usual.history_mb),
            downloads_forever: on("downloads_forever"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LimitOrder {
    EmptyCache,
    RemoveDownloads(Vec<DownloadedFile>, Removal),
    ForgetPages(Vec<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub n: u64,
    pub bytes: u64,
    pub names: Vec<String>,
}

fn surplus<T: Clone>(items: &[T], mb: u32, time: impl Fn(&T) -> i64, bytes: impl Fn(&T) -> u64) -> Vec<T> {
    let limit = u64::from(mb) * MB;
    let mut left = total(items.iter().map(&bytes));
    let mut out = Vec::new();
    if left <= limit {
        return out;
    }
    let mut oldest_first: Vec<_> = items.iter().collect();
    oldest_first.sort_by_key(|item| time(item));
    oldest_first.pop();
    for item in oldest_first {
        if left <= limit / 10 * 9 {
            break;
        }
        left = left.saturating_sub(bytes(item));
        out.push(item.clone());
    }
    out
}

fn surplus_files(files: &[DownloadedFile], mb: u32) -> Vec<DownloadedFile> {
    surplus(files, mb, |file| file.time, |file| file.bytes)
}

fn surplus_pages(visits: &[Visit], mb: u32) -> Vec<Visit> {
    surplus(visits, mb, |visit| visit.time, |visit| visit.bytes)
}

fn is_overfull(cache: u64, mb: u32) -> bool {
    cache > u64::from(mb) * MB / 5 * 6
}

impl Storage {
    fn stored(&self, limit: Limit) -> (bool, u32) {
        match limit {
            Limit::Cache => (self.cache, self.cache_mb),
            Limit::Downloads => (self.downloads, self.downloads_mb),
            Limit::History => (self.history, self.history_mb),
        }
    }

    pub fn limit(&self, limit: Limit) -> Option<u32> {
        let (on, mb) = self.stored(limit);
        on.then(|| mb.max(*limit.range().start()))
    }

    pub fn set(&mut self, limit: Limit, on: bool, mb: f64) {
        let mb = limit.clamp(mb);
        match limit {
            Limit::Cache => (self.cache, self.cache_mb) = (on, mb),
            Limit::Downloads => (self.downloads, self.downloads_mb) = (on, mb),
            Limit::History => (self.history, self.history_mb) = (on, mb),
        }
    }

    pub fn is_limited(&self) -> bool {
        Limit::ALL.iter().any(|limit| self.limit(*limit).is_some())
    }

    pub fn engine_cache_bytes(&self) -> Option<u64> {
        self.limit(Limit::Cache).map(|mb| u64::from(mb.min(ENGINE_MOST)) * MB)
    }

    pub fn removal(&self) -> Removal {
        if self.downloads_forever { Removal::Forever } else { Removal::RecycleBin }
    }

    pub fn note(&self, limit: Limit, bytes: u64) -> Vec<Text> {
        match limit {
            Limit::Cache => vec![Text::sized("Now {size}. Applies fully after a restart of Odin; until then an overfull cache is emptied.", bytes)],
            Limit::Downloads => vec![
                Text::sized("Now {size}.", bytes),
                Text::Plain(match self.removal() {
                    Removal::Forever => "The oldest files from the list of downloads are deleted for good. The newest one always stays.",
                    Removal::RecycleBin => "The oldest files from the list of downloads go to the Recycle Bin. The newest one always stays.",
                }),
            ],
            Limit::History => vec![Text::sized("Now {size}. The oldest pages are forgotten first.", bytes)],
        }
    }

    pub fn orders(&self, cache: u64, files: &[DownloadedFile], visits: &[Visit]) -> Vec<LimitOrder> {
        let mut orders = Vec::new();
        if self.limit(Limit::Cache).is_some_and(|mb| is_overfull(cache, mb)) {
            orders.push(LimitOrder::EmptyCache);
        }
        let old_files = self.limit(Limit::Downloads).map(|mb| surplus_files(files, mb)).unwrap_or_default();
        if !old_files.is_empty() {
            orders.push(LimitOrder::RemoveDownloads(old_files, self.removal()));
        }
        let old_pages = self.limit(Limit::History).map(|mb| surplus_pages(visits, mb)).unwrap_or_default();
        if !old_pages.is_empty() {
            orders.push(LimitOrder::ForgetPages(old_pages.into_iter().map(|visit| visit.url).collect()));
        }
        orders
    }

    pub fn question(&self, limit: Limit, mb: f64, now: &Preview) -> Option<Question> {
        let most = ("limit", Value::Bytes(u64::from(limit.clamp(mb)) * MB));
        let size = ("size", Value::Bytes(now.bytes));
        let (title, text) = match limit {
            Limit::Cache if now.bytes > 0 => (
                Text::Plain("Empty the cache now?"),
                Text::Filled("It takes {size}, more than {limit}. Sites you visit often will load a little slower the first time.", vec![size, most]),
            ),
            Limit::Downloads if now.n > 0 => (
                match self.removal() {
                    Removal::Forever => Text::Count(now.n, "Delete {n} file for good now?", "Delete {n} files for good now?"),
                    Removal::RecycleBin => Text::Count(now.n, "Move {n} file to the Recycle Bin now?", "Move {n} files to the Recycle Bin now?"),
                },
                Text::Filled("Your downloads take more than {limit}. The oldest go first, {size} in total.", vec![most, size]),
            ),
            Limit::History if now.n > 0 => (
                Text::Count(now.n, "Forget the {n} oldest page now?", "Forget the {n} oldest pages now?"),
                Text::Filled("Your history takes more than {limit}. This cannot be undone.", vec![most]),
            ),
            _ => return None,
        };
        let question = Question { title, text, names: Vec::new(), more: None, yes: "Set the limit" };
        Some(if limit == Limit::Downloads { question.listing(now.names.clone(), now.n) } else { question })
    }
}

impl Preview {
    pub fn new(limit: Limit, mb: f64, cache: u64, files: &[DownloadedFile], visits: &[Visit]) -> Self {
        let mb = limit.clamp(mb);
        match limit {
            Limit::Cache => Self { bytes: if is_overfull(cache, mb) { cache } else { 0 }, ..Self::default() },
            Limit::Downloads => {
                let old = surplus_files(files, mb);
                Self {
                    n: old.len() as u64,
                    bytes: total(old.iter().map(|file| file.bytes)),
                    names: old.iter().take(SHOWN_NAMES).map(DownloadedFile::name).collect(),
                }
            }
            Limit::History => {
                let old = surplus_pages(visits, mb);
                Self { n: old.len() as u64, bytes: total(old.iter().map(|visit| visit.bytes)), names: Vec::new() }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Schedule {
    due: Option<Instant>,
    checked: Option<Instant>,
}

impl Schedule {
    fn plan(&mut self, storage: &Storage, due: Instant) {
        self.due = storage.is_limited().then(|| self.due.map_or(due, |planned| planned.min(due)));
    }

    fn plan_with_pause(&mut self, storage: &Storage, due: Instant) {
        self.plan(storage, self.checked.map_or(due, |checked| due.max(checked + PAUSE)));
    }

    pub fn started(&mut self, storage: &Storage, now: Instant) {
        self.plan_with_pause(storage, now + AFTER_START);
    }

    pub fn downloaded(&mut self, storage: &Storage, now: Instant) {
        self.plan_with_pause(storage, now + AFTER_DOWNLOAD);
    }

    pub fn changed(&mut self, storage: &Storage, now: Instant) {
        self.plan(storage, now + AFTER_CHANGE);
    }

    pub fn finished(&mut self, storage: &Storage, now: Instant) {
        self.plan_with_pause(storage, now + RARELY);
    }

    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    pub fn is_time(&mut self, now: Instant) -> bool {
        let is_time = self.due.is_some_and(|due| due <= now);
        if is_time {
            self.due = None;
            self.checked = Some(now);
        }
        is_time
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{file, visit};

    #[test]
    fn a_damaged_setting_deletes_nothing() {
        for saved in ["null", "[]", "7", r#"{"downloads":1,"history":"yes","cache":null}"#] {
            assert_eq!(serde_json::from_str::<Storage>(saved).unwrap(), Storage::default(), "{saved}");
        }
        let odd: Storage = serde_json::from_str(r#"{"downloads":true,"downloads_mb":"1","history":true,"history_mb":-5,"cache":true,"cache_mb":0}"#).unwrap();
        assert_eq!((odd.limit(Limit::Downloads), odd.limit(Limit::History), odd.limit(Limit::Cache)), (Some(2048), Some(20), Some(50)));
        let whole = Storage { cache: true, cache_mb: 300, downloads_forever: true, ..Storage::default() };
        assert_eq!(serde_json::from_str::<Storage>(&serde_json::to_string(&whole).unwrap()).unwrap(), whole);
        assert_eq!(serde_json::from_str::<Storage>(r#"{"cache_mb":1e300}"#).unwrap().cache_mb, u32::MAX);
        for limit in Limit::ALL {
            assert_eq!(limit.clamp(f64::NAN), *limit.range().start());
            assert_eq!(limit.clamp(f64::INFINITY), *limit.range().end());
        }
    }

    #[test]
    fn the_oldest_files_go_until_a_tenth_is_free() {
        let files: Vec<_> = [(1, 400), (2, 300), (3, 200), (4, 100)].map(|(n, time)| file(n, time, MB)).to_vec();
        let ids = |files: &[DownloadedFile]| files.iter().map(|file| file.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&surplus_files(&files, 3)), ["4", "3"]);
        assert!(surplus_files(&files, 4).is_empty());
        let mut mixed = files.clone();
        mixed.rotate_left(2);
        assert_eq!(ids(&surplus_files(&mixed, 1)), ["4", "3", "2"]);
        assert!(surplus_files(&[file(1, 1, u64::MAX)], 1).is_empty());
        assert!(surplus_files(&[], 1).is_empty());
        assert_eq!(surplus_files(&[file(1, 1, u64::MAX), file(2, 2, u64::MAX)], 1).len(), 1);
    }

    #[test]
    fn nothing_is_ordered_without_a_limit() {
        let files = [file(1, 2, 5 * MB), file(2, 1, 5 * MB)];
        let visits = [visit("https://a.com/", 2, 5 * MB), visit("https://b.com/", 1, 5 * MB)];
        assert!(Storage::default().orders(u64::MAX, &files, &visits).is_empty());
        let mut storage = Storage { downloads_forever: true, ..Storage::default() };
        for limit in Limit::ALL {
            storage.set(limit, true, 1.0);
        }
        assert_eq!(
            storage.orders(61 * MB, &files, &visits),
            [
                LimitOrder::EmptyCache,
                LimitOrder::RemoveDownloads(vec![files[1].clone()], Removal::Forever),
                LimitOrder::ForgetPages(vec!["https://b.com/".into()]),
            ]
        );
        assert!(storage.orders(60 * MB, &files[..1], &visits[..1]).is_empty());
        assert_eq!(storage.engine_cache_bytes(), Some(50 * MB));
        storage.cache_mb = u32::MAX;
        assert_eq!(storage.engine_cache_bytes(), Some(2047 * MB));
    }

    #[test]
    fn a_new_limit_asks_only_when_something_goes() {
        let storage = Storage::default();
        let files: Vec<_> = (1..=9).map(|n| file(n, 10 - i64::from(n), MB)).collect();
        let now = Preview::new(Limit::Downloads, 1.0, 0, &files, &[]);
        assert_eq!((now.n, now.bytes, now.names.len()), (8, 8 * MB, 5));
        let question = storage.question(Limit::Downloads, 1.0, &now).unwrap();
        assert_eq!(question.title, Text::Count(8, "Move {n} file to the Recycle Bin now?", "Move {n} files to the Recycle Bin now?"));
        assert_eq!(question.more, Some(Text::Count(3, "and {n} more", "and {n} more")));
        let empty = Preview::new(Limit::Downloads, 100.0, 0, &files, &[]);
        assert_eq!((empty.clone(), storage.question(Limit::Downloads, 100.0, &empty)), (Preview::default(), None));
        let cache = Preview::new(Limit::Cache, 50.0, 70 * MB, &[], &[]);
        assert!(storage.question(Limit::Cache, 50.0, &cache).is_some());
        assert_eq!(Preview::new(Limit::Cache, 50.0, 60 * MB, &[], &[]).bytes, 0);
    }

    #[test]
    fn checks_are_planned_only_with_a_limit_and_ten_minutes_apart() {
        let (off, on) = (Storage::default(), Storage { downloads: true, ..Storage::default() });
        let start = Instant::now();
        let after = |seconds: u64| Some(start + Duration::from_secs(seconds));
        let mut schedule = Schedule::default();
        schedule.started(&off, start);
        assert!(schedule.due().is_none() && !schedule.is_time(start + RARELY));
        schedule.changed(&on, start);
        assert_eq!(schedule.due(), after(1));
        schedule.downloaded(&on, start);
        assert_eq!(schedule.due(), after(1));
        assert!(!schedule.is_time(start) && schedule.is_time(start + AFTER_CHANGE));
        assert_eq!(schedule.due(), None);
        schedule.finished(&on, start + Duration::from_secs(2));
        assert_eq!(schedule.due(), after(1802));
        schedule.downloaded(&on, start + Duration::from_secs(5));
        assert_eq!(schedule.due(), after(601));
        schedule.changed(&off, start);
        assert_eq!(schedule.due(), None);
    }
}
