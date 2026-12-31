use std::fs::{self, File};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf, absolute};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value;
use ureq::Proxy;
use ureq::http::header::REFERER;
use url::Url;

use crate::disk::{self, Claim};
use crate::http::{self, Halt};
use crate::job::Job;
use crate::kept::Kept;
use crate::name::{is_dangerous, name_for};
use crate::record::{Failure, Id, Part, Record, State, is_web};
use crate::transfer;

const FILE: &str = "downloads.json";
const KEEP: usize = 200;
const LONGEST_URL: usize = 32 * 1024;
const LONGEST_STRANGE_URL: usize = 100;
const MB: u64 = 1024 * 1024;
const PACE: Duration = Duration::from_millis(200);

pub type Headers = Vec<(String, String)>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    Folder(PathBuf),
    Ask(PathBuf),
    File(PathBuf),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Only {
    #[default]
    Any,
    NotPage,
    Attachment,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub url: Url,
    pub headers: Headers,
    pub name: Option<String>,
    pub mime: Option<String>,
    pub place: Place,
    pub private: bool,
    pub only: Only,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Order {
    Pause,
    Resume,
    Cancel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForeignState {
    Running,
    Paused,
    Completed,
    Cancelled,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Report {
    pub received: u64,
    pub total: u64,
    pub speed: u64,
    pub state: ForeignState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Changed,
    Progress,
    Started { id: Id },
    NotFile { id: Id },
    Choose { id: Id, folder: PathBuf, name: String },
    Ended { id: Id, state: State },
    Foreign { key: u64, order: Order },
    CannotSave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub active: usize,
    pub progress: f32,
}

pub(crate) struct Item {
    pub record: Record,
    pub request: Request,
    confirmed: bool,
    replace: bool,
    unmarked: bool,
    pub undecided: bool,
    job: Option<Arc<Job>>,
    foreign: Option<u64>,
}

struct Table {
    items: Vec<Item>,
    proxy: Option<Proxy>,
    told: Option<Instant>,
    count: u64,
}

pub(crate) struct Shared {
    file: Option<Kept>,
    notify: Box<dyn Fn(Event) + Send + Sync>,
    table: Mutex<Table>,
    saving: Mutex<()>,
    warned: AtomicBool,
}

#[derive(Clone)]
pub struct Downloads(Arc<Shared>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn milliseconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64)
}

fn listed(url: &Url) -> String {
    let mut url = url.clone();
    if is_web(&url) {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        return url.into();
    }
    url.as_str().split(',').next().unwrap_or_default().chars().take(LONGEST_STRANGE_URL).collect()
}

fn referrer(headers: &Headers) -> Option<Url> {
    Url::parse(&http::text(&http::headers_of(headers), REFERER)?).ok()
}

fn discard(part: Option<Part>) {
    if let Some(part) = part
        && part.identity.is_none_or(|known| disk::identity_of(&part.path).is_some_and(|found| found == known))
    {
        let _ = fs::remove_file(part.path);
    }
}

fn sane(found: Vec<Value>) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for value in found {
        let Ok(mut record) = Record::deserialize(value) else {
            continue;
        };
        let Ok(url) = Url::parse(&record.url) else {
            continue;
        };
        if items.len() == KEEP || !record.is_sane() || items.iter().any(|item| item.record.id == record.id) {
            continue;
        }
        if record.state.is_live() {
            record.state = State::Interrupted;
        }
        record.dangerous |= is_dangerous(&record.name);
        record.part = record.part.filter(|part| part.identity.is_some());
        let place = Place::Folder(record.file.parent().unwrap_or(Path::new("")).to_path_buf());
        items.push(Item::new(record, Request { url, headers: Vec::new(), name: None, mime: None, place, private: false, only: Only::Any }));
    }
    items
}

impl Item {
    fn new(record: Record, request: Request) -> Self {
        let undecided = request.only != Only::Any;
        Self { record, request, confirmed: false, replace: false, unmarked: false, undecided, job: None, foreign: None }
    }

    fn is_live(&self) -> bool {
        self.record.state.is_live()
    }

    fn halt(&mut self) {
        if let Some(job) = self.job.take() {
            job.stop();
        }
        self.record.speed = 0;
    }

    fn part_to_discard(&mut self) -> Option<Part> {
        if self.foreign.is_some() { None } else { self.record.part.take() }
    }

    fn hold(&mut self, claim: Claim, identity: Option<String>, replace: bool) {
        let Claim { target, part } = claim;
        self.record.name = target.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        self.record.dangerous = is_dangerous(&self.record.name);
        self.record.file = target;
        self.record.part = Some(Part { path: part, identity });
        self.replace = replace;
    }

    fn take_in(&mut self, news: Report) -> (Option<Arc<Job>>, Option<Part>) {
        let live = self.is_live();
        self.record.received = news.received;
        self.record.total = news.total;
        match news.state {
            ForeignState::Running | ForeignState::Paused => {
                if live {
                    let paused = news.state == ForeignState::Paused;
                    self.record.state = if paused { State::Paused } else { State::Progressing };
                    self.record.speed = if paused { 0 } else { news.speed };
                }
                (self.job.clone(), None)
            }
            ForeignState::Completed if live => {
                self.foreign = None;
                self.unmarked = true;
                (self.job.clone(), None)
            }
            ForeignState::Completed | ForeignState::Cancelled | ForeignState::Interrupted => {
                self.foreign = None;
                (self.job.clone(), self.record.part.take())
            }
        }
    }

    fn snapshot(&self) -> Record {
        let mut record = self.record.clone();
        if record.state.is_live() {
            record.state = State::Interrupted;
        }
        if self.foreign.is_some() {
            record.part = None;
        }
        record
    }
}

impl Table {
    fn find(&mut self, id: &Id) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.record.id == *id)
    }

    fn add(&mut self, mut request: Request, job: &Arc<Job>) -> Id {
        self.count += 1;
        let id = Id(format!("{:x}-{:x}", milliseconds(), self.count));
        let name = request.provisional_name();
        let url = listed(&request.url);
        if !is_web(&request.url)
            && let Ok(short) = Url::parse(&url)
        {
            request.url = short;
        }
        let file = match &request.place {
            Place::Folder(folder) | Place::Ask(folder) => folder.join(&name),
            Place::File(file) => file.clone(),
        };
        let record = Record {
            id: id.clone(),
            dangerous: is_dangerous(&name),
            name,
            file,
            url,
            state: State::Progressing,
            received: 0,
            total: 0,
            time: milliseconds(),
            speed: 0,
            failure: None,
            stamp: None,
            part: None,
            etag: None,
            modified: None,
        };
        let mut item = Item::new(record, request);
        item.job = Some(Arc::clone(job));
        self.items.insert(0, item);
        id
    }

    fn bring_to_front(&mut self, id: &Id) {
        if let Some(at) = self.items.iter().position(|item| item.record.id == *id) {
            self.items[..=at].rotate_right(1);
        }
    }

    fn trim(&mut self) -> Vec<Part> {
        let mut room = [KEEP; 2];
        let mut dropped = Vec::new();
        self.items.retain_mut(|item| {
            let room = &mut room[usize::from(item.request.private)];
            if item.is_live() {
                return true;
            }
            if *room == 0 {
                dropped.extend(item.part_to_discard());
                return false;
            }
            *room -= 1;
            true
        });
        dropped
    }

    fn remove(&mut self, goes: impl Fn(&Item) -> bool) -> (Vec<Part>, Vec<u64>) {
        let (mut parts, mut orders) = (Vec::new(), Vec::new());
        self.items.retain_mut(|item| {
            let stays = !goes(item);
            if !stays {
                if item.is_live() {
                    orders.extend(item.foreign);
                }
                item.halt();
                parts.extend(item.part_to_discard());
            }
            stays
        });
        (parts, orders)
    }
}

impl Shared {
    fn tell(&self, event: Event) {
        (self.notify)(event);
    }

    pub fn mine<R>(&self, job: &Arc<Job>, use_it: impl FnOnce(&mut Item) -> R) -> Option<R> {
        let mut table = lock(&self.table);
        let item = table.items.iter_mut().find(|item| item.job.as_ref().is_some_and(|known| Arc::ptr_eq(known, job)))?;
        Some(use_it(item))
    }

    pub fn proxy(&self) -> Option<Proxy> {
        lock(&self.table).proxy.clone()
    }

    pub fn progress(&self, job: &Arc<Job>, received: u64, total: u64, speed: Option<u64>) {
        self.mine(job, |item| {
            item.record.received = received;
            item.record.total = total;
            if item.record.state == State::Progressing {
                item.record.speed = speed.unwrap_or(item.record.speed);
            }
        });
        self.tell_progress();
    }

    fn tell_progress(&self) {
        let now = Instant::now();
        let due = {
            let mut table = lock(&self.table);
            let due = table.told.is_none_or(|told| now.duration_since(told) >= PACE);
            if due {
                table.told = Some(now);
            }
            due
        };
        if due {
            self.tell(Event::Progress);
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let saved = {
            let _turn = lock(&self.saving);
            let records: Vec<Record> = lock(&self.table).items.iter().filter(|item| !item.request.private && !item.undecided).map(Item::snapshot).collect();
            file.save(&records)
        };
        if saved.is_err() && !self.warned.swap(true, Ordering::Relaxed) {
            self.tell(Event::CannotSave);
        }
    }

    fn changed(&self, save: bool) {
        if save {
            self.save();
        }
        self.tell(Event::Changed);
    }

    fn is_taken(&self, target: &Path) -> bool {
        let wanted = target.to_string_lossy().to_lowercase();
        lock(&self.table).items.iter().any(|item| {
            item.is_live() && item.record.part.is_some() && item.record.file.to_string_lossy().to_lowercase() == wanted
        })
    }

    pub fn claim(&self, job: &Arc<Job>, name: &str, source: Option<&Url>) -> Result<File, Halt> {
        let (id, Request { headers, place, private, .. }) =
            self.mine(job, |item| (item.record.id.clone(), item.request.clone())).ok_or(Halt::Stopped)?;
        let place = match place {
            Place::Ask(folder) => {
                self.tell(Event::Choose { id: id.clone(), folder, name: name.to_owned() });
                Place::File(job.choice().ok_or(Halt::Stopped)?)
            }
            place => place,
        };
        let claimed = disk::claim(|| match &place {
            Place::Folder(folder) | Place::Ask(folder) => disk::plan(folder, name, |target| self.is_taken(target)),
            Place::File(target) => disk::plan_exactly(target),
        });
        let (claim, file) = claimed.map_err(|_| Halt::Failed(Failure::Disk))?;
        disk::mark(&claim.part, source, referrer(&headers).as_ref(), private);
        let identity = disk::identity(&file);
        let part = claim.part.clone();
        if self.mine(job, |item| item.hold(claim, identity, matches!(place, Place::File(_)))).is_none() {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(Halt::Stopped);
        }
        self.changed(!private);
        self.tell(Event::Started { id });
        Ok(file)
    }

    pub fn drop_undecided(&self, job: &Arc<Job>) {
        let id = self.mine(job, |item| item.record.id.clone());
        if let Some(id) = id {
            lock(&self.table).items.retain(|item| item.record.id != id);
            self.tell(Event::NotFile { id });
        }
    }

    pub fn settle(&self, job: &Arc<Job>) {
        let found = self.mine(job, |item| {
            let unmarked = std::mem::take(&mut item.unmarked).then(|| item.request.clone());
            (item.record.clone(), item.replace, item.confirmed, unmarked)
        });
        let Some((record, replace, confirmed, unmarked)) = found else {
            return;
        };
        let Some(part) = record.part else {
            return self.fail(job, Failure::Disk);
        };
        let identity = disk::identity_of(&part.path);
        if identity.is_none() || (part.identity.is_some() && part.identity != identity) {
            return self.fail(job, Failure::Disk);
        }
        if let Some(request) = unmarked {
            disk::mark(&part.path, Some(&request.url), referrer(&request.headers).as_ref(), request.private);
        }
        if record.dangerous && !confirmed {
            self.finish(job, State::Unconfirmed, |record| record.part = Some(Part { path: part.path, identity }));
            return;
        }
        let Ok(file) = disk::settle(&part.path, &record.file, replace) else {
            return self.fail(job, Failure::Disk);
        };
        let stamp = disk::stamp(&file);
        let kept = self.finish(job, State::Completed, |record| {
            record.name = file.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            record.file.clone_from(&file);
            record.stamp = stamp;
            record.part = None;
        });
        if !kept {
            let _ = fs::remove_file(file);
        }
    }

    pub fn fail(&self, job: &Arc<Job>, failure: Failure) {
        self.finish(job, State::Interrupted, |record| record.failure = Some(failure));
    }

    fn finish(&self, job: &Arc<Job>, state: State, change: impl FnOnce(&mut Record)) -> bool {
        let ended = self.mine(job, |item| {
            change(&mut item.record);
            item.record.state = state;
            item.record.speed = 0;
            item.job = None;
            (item.record.id.clone(), item.request.private)
        });
        if let Some((id, private)) = &ended {
            self.ended(id, state, !private, None);
        }
        ended.is_some()
    }

    fn ended(&self, id: &Id, state: State, save: bool, part: Option<Part>) {
        let dropped = {
            let mut table = lock(&self.table);
            table.bring_to_front(id);
            table.trim()
        };
        part.into_iter().chain(dropped).for_each(|part| discard(Some(part)));
        self.changed(save);
        self.tell(Event::Ended { id: id.clone(), state });
    }

    fn work(self: &Arc<Self>, job: Arc<Job>, work: impl FnOnce(&Shared, &Arc<Job>) + Send + 'static) {
        let (shared, mine) = (Arc::clone(self), Arc::clone(&job));
        let started = thread::Builder::new().name("download".into()).spawn(move || {
            if catch_unwind(AssertUnwindSafe(|| work(&shared, &mine))).is_err() {
                shared.fail(&mine, Failure::Server);
            }
        });
        if started.is_err() {
            self.fail(&job, Failure::Server);
        }
    }
}

impl Request {
    fn provisional_name(&self) -> String {
        name_for(&self.url, None, self.name.as_deref(), self.mime.as_deref())
    }
}

impl Downloads {
    pub fn open(folder: Option<&Path>, notify: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let (file, found) = folder.map(|folder| Kept::open(folder.join(FILE))).unzip();
        let items = found.flatten().map(sane).unwrap_or_default();
        Self(Arc::new(Shared {
            file,
            notify: Box::new(notify),
            table: Mutex::new(Table { items, proxy: None, told: None, count: 0 }),
            saving: Mutex::new(()),
            warned: AtomicBool::new(false),
        }))
    }

    pub fn set_proxy(&self, address: Option<&str>) -> bool {
        let proxy = address.map(http::proxy_of);
        let understood = proxy.as_ref().is_none_or(Option::is_some);
        if understood {
            lock(&self.0.table).proxy = proxy.flatten();
        }
        understood
    }

    pub fn start(&self, request: Request) -> Option<Id> {
        if !is_web(&request.url) || request.url.as_str().len() > LONGEST_URL {
            return None;
        }
        Some(self.begin(request, transfer::download))
    }

    pub fn save(&self, request: Request, bytes: Vec<u8>) -> Id {
        self.begin(request, move |shared, job, url| transfer::write(shared, job, url, &bytes))
    }

    fn begin(&self, request: Request, work: impl FnOnce(&Shared, &Arc<Job>, &Url) + Send + 'static) -> Id {
        let job = Arc::new(Job::default());
        let url = request.url.clone();
        let id = lock(&self.0.table).add(request, &job);
        self.0.tell(Event::Changed);
        self.0.work(job, move |shared, job| work(shared, job, &url));
        id
    }

    pub fn choose(&self, id: &Id, file: Option<PathBuf>) {
        let file = file.and_then(|file| absolute(file).ok()).filter(|file| file.file_name().is_some());
        match file {
            Some(file) => {
                if let Some(job) = lock(&self.0.table).find(id).and_then(|item| item.job.clone()) {
                    job.choose(file);
                }
            }
            None => self.drop_items(|item| item.record.id == *id && item.is_live() && item.record.part.is_none()),
        }
    }

    pub fn accept(&self, key: u64, request: Request) -> Option<PathBuf> {
        let job = Arc::new(Job::default());
        let claim = match &request.place {
            Place::Folder(folder) | Place::Ask(folder) => disk::plan(folder, &request.provisional_name(), |target| self.0.is_taken(target)),
            Place::File(file) => disk::plan_exactly(file),
        };
        let claim = claim.ok()?;
        let part = claim.part.clone();
        let (private, replace) = (request.private, matches!(request.place, Place::File(_)));
        let id = {
            let mut table = lock(&self.0.table);
            let id = table.add(request, &job);
            let item = table.items.first_mut()?;
            item.foreign = Some(key);
            item.undecided = false;
            item.hold(claim, None, replace);
            id
        };
        self.0.changed(!private);
        self.0.tell(Event::Started { id });
        Some(part)
    }

    pub fn report(&self, key: u64, news: Report) {
        let (job, leftover, turned) = {
            let mut table = lock(&self.0.table);
            let Some(item) = table.items.iter_mut().find(|item| item.foreign == Some(key)) else {
                return;
            };
            let before = item.record.state;
            let (job, leftover) = item.take_in(news);
            (job, leftover, item.record.state != before)
        };
        discard(leftover);
        let Some(job) = job else {
            return;
        };
        match news.state {
            ForeignState::Running | ForeignState::Paused if turned => self.0.tell(Event::Changed),
            ForeignState::Running | ForeignState::Paused => self.0.tell_progress(),
            ForeignState::Completed => self.0.work(job, Shared::settle),
            ForeignState::Interrupted => self.0.fail(&job, Failure::Network),
            ForeignState::Cancelled => {
                self.0.finish(&job, State::Cancelled, |_| {});
            }
        }
    }

    pub fn pause(&self, id: &Id) {
        self.turn(id, State::Progressing, State::Paused, Order::Pause);
    }

    pub fn resume(&self, id: &Id) {
        self.turn(id, State::Paused, State::Progressing, Order::Resume);
    }

    fn turn(&self, id: &Id, from: State, to: State, order: Order) {
        let foreign = {
            let mut table = lock(&self.0.table);
            let Some(item) = table.find(id).filter(|item| item.record.state == from) else {
                return;
            };
            item.record.state = to;
            item.record.speed = 0;
            if let Some(job) = &item.job {
                job.hold(to == State::Paused);
            }
            item.foreign
        };
        if let Some(key) = foreign {
            self.0.tell(Event::Foreign { key, order });
        }
        self.0.tell(Event::Changed);
    }

    pub fn cancel(&self, id: &Id) {
        let (foreign, part, private) = {
            let mut table = lock(&self.0.table);
            let Some(item) = table.find(id).filter(|item| item.is_live() || item.record.state == State::Unconfirmed) else {
                return;
            };
            item.halt();
            item.record.state = State::Cancelled;
            let part = item.part_to_discard();
            (item.foreign, part, item.request.private)
        };
        if let Some(key) = foreign {
            self.0.tell(Event::Foreign { key, order: Order::Cancel });
        }
        self.0.ended(id, State::Cancelled, !private, part);
    }

    pub fn confirm(&self, id: &Id) {
        self.go_on(id, &[State::Unconfirmed], |item| item.confirmed = true, |shared, job, _| shared.settle(job));
    }

    pub fn retry(&self, id: &Id, headers: Option<Headers>) {
        let renew = |item: &mut Item| {
            item.confirmed = false;
            if let Some(headers) = headers {
                item.request.headers = headers;
            }
        };
        self.go_on(id, &[State::Cancelled, State::Interrupted], renew, transfer::download);
    }

    fn go_on(&self, id: &Id, from: &[State], prepare: impl FnOnce(&mut Item), work: impl FnOnce(&Shared, &Arc<Job>, &Url) + Send + 'static) {
        let job = Arc::new(Job::default());
        let url = {
            let mut table = lock(&self.0.table);
            let can_go_on = |item: &&mut Item| from.contains(&item.record.state) && (is_web(&item.request.url) || item.record.state == State::Unconfirmed);
            let Some(item) = table.find(id).filter(can_go_on) else {
                return;
            };
            prepare(item);
            item.record.state = State::Progressing;
            item.record.failure = None;
            if item.foreign.take().is_some() {
                item.record.part = None;
            }
            item.job = Some(Arc::clone(&job));
            item.request.url.clone()
        };
        self.0.tell(Event::Changed);
        self.0.work(job, move |shared, job| work(shared, job, &url));
    }

    pub fn list(&self, private: bool) -> Vec<Record> {
        let table = lock(&self.0.table);
        let shown = table.items.iter().filter(|item| item.request.private == private && !item.undecided);
        let mut records: Vec<Record> = shown.map(|item| item.record.clone()).collect();
        records.sort_by_key(|record| !record.state.is_live());
        records
    }

    pub fn get(&self, id: &Id) -> Option<Record> {
        lock(&self.0.table).find(id).map(|item| item.record.clone())
    }

    pub fn summary(&self) -> Summary {
        let table = lock(&self.0.table);
        let live = || table.items.iter().filter(|item| !item.undecided).map(|item| &item.record).filter(|record| record.state.is_live());
        let (received, total) = live()
            .filter(|record| record.total > 0)
            .fold((0.0, 0.0), |(received, total), record| (received + record.received.min(record.total) as f64, total + record.total as f64));
        Summary { active: live().count(), progress: if total > 0.0 { (received / total) as f32 } else { 0.0 } }
    }

    fn drop_items(&self, goes: impl Fn(&Item) -> bool) {
        let (parts, orders) = lock(&self.0.table).remove(goes);
        for key in orders {
            self.0.tell(Event::Foreign { key, order: Order::Cancel });
        }
        parts.into_iter().for_each(|part| discard(Some(part)));
        self.0.changed(true);
    }

    pub fn forget(&self, ids: &[Id]) {
        self.drop_items(|item| !item.is_live() && ids.contains(&item.record.id));
    }

    pub fn clear(&self) {
        self.drop_items(|item| !item.is_live());
    }

    pub fn end_private(&self) {
        self.drop_items(|item| item.request.private);
    }

    pub fn close(&self) {
        {
            let mut table = lock(&self.0.table);
            for item in table.items.iter_mut().filter(|item| !item.request.private && item.is_live()) {
                item.halt();
                item.record.state = State::Interrupted;
            }
        }
        self.end_private();
    }

    pub fn untouched(&self) -> Vec<Record> {
        let mut found: Vec<Record> = Vec::new();
        for record in self.list(false) {
            let finished = record.state == State::Completed && record.stamp.is_some();
            if finished && found.iter().all(|other| other.file != record.file) && disk::stamp(&record.file) == record.stamp {
                found.push(record);
            }
        }
        found
    }

    pub fn over_limit(&self, limit_mb: u64) -> Vec<Record> {
        surplus(self.untouched(), limit_mb.max(1).saturating_mul(MB))
    }
}

fn surplus(newest_first: Vec<Record>, limit: u64) -> Vec<Record> {
    let mut total: u64 = newest_first.iter().map(|record| record.received).fold(0, u64::saturating_add);
    if total <= limit {
        return Vec::new();
    }
    let enough = limit / 10 * 9;
    let mut out = Vec::new();
    for record in newest_first.into_iter().skip(1).rev() {
        if total <= enough {
            break;
        }
        total = total.saturating_sub(record.received);
        out.push(record);
    }
    out
}

#[cfg(test)]
mod tests;
