use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ureq::http::{Response, header};
use ureq::{Body, BodyReader};
use url::Url;

use crate::disk;
use crate::downloads::{Headers, Only, Shared};
use crate::http::{self, Halt, Rest};
use crate::job::{Job, Turn};
use crate::name::name_for;
use crate::record::{Failure, Record};

const CHUNK: usize = 64 * 1024;
const PACE: Duration = Duration::from_millis(200);
const FIRST_REST: Duration = Duration::from_millis(300);
const MOST_TRIES: u32 = 4;
const REAL_PROGRESS: u64 = 64 * 1024;

struct Held {
    file: File,
    length: u64,
}

struct Task {
    headers: Headers,
    suggested: Option<String>,
    record: Record,
}

enum Verdict {
    Go { from: u64 },
    Anew,
    Halt(Halt),
}

struct Meter {
    since: Instant,
    before: u64,
    speed: Option<u64>,
}

impl Meter {
    fn new(received: u64) -> Self {
        Self { since: Instant::now(), before: received, speed: None }
    }

    fn tick(&mut self, received: u64) -> Option<u64> {
        let time = self.since.elapsed();
        if time < PACE {
            return None;
        }
        let now = ((received - self.before) as f64 / time.as_secs_f64()) as u64;
        let speed = self.speed.map_or(now, |before| before / 4 * 3 + now / 4);
        *self = Self { since: Instant::now(), before: received, speed: Some(speed) };
        Some(speed)
    }
}

pub(crate) fn download(shared: &Shared, job: &Arc<Job>, url: &Url) {
    let received = || shared.mine(job, |item| item.record.received).unwrap_or(0);
    let mut tries = 0;
    loop {
        let before = received();
        let reason = match attempt(shared, job, url) {
            Ok(()) => return shared.settle(job),
            Err(Halt::Stopped) => return,
            Err(_) if shared.mine(job, |item| item.undecided) == Some(true) => return shared.drop_undecided(job),
            Err(Halt::Failed(failure)) => return shared.fail(job, failure),
            Err(Halt::Broken(reason)) => reason,
        };
        tries = if received().saturating_sub(before) >= REAL_PROGRESS { 1 } else { tries + 1 };
        let can_go_on = shared.mine(job, |item| item.record.part.is_some() && item.record.validator().is_some());
        if can_go_on != Some(true) || tries == MOST_TRIES {
            return shared.fail(job, reason);
        }
        if !job.rest(FIRST_REST * 3_u32.pow(tries - 1)) {
            return;
        }
    }
}

pub(crate) fn write(shared: &Shared, job: &Arc<Job>, url: &Url, bytes: &[u8]) {
    let name = shared.mine(job, |item| item.record.name.clone()).unwrap_or_default();
    let written = shared.claim(job, &name, Some(url)).and_then(|mut file| file.write_all(bytes).map_err(|_| Halt::Failed(Failure::Disk)));
    match written {
        Ok(()) => {
            shared.progress(job, bytes.len() as u64, bytes.len() as u64, None);
            shared.settle(job);
        }
        Err(Halt::Broken(failure) | Halt::Failed(failure)) => shared.fail(job, failure),
        Err(Halt::Stopped) => {}
    }
}

fn reopen(record: &Record) -> Option<Held> {
    let part = record.part.as_ref()?;
    let mut file = OpenOptions::new().write(true).open(&part.path).ok()?;
    if part.identity.is_none() || disk::identity(&file) != part.identity {
        return None;
    }
    let length = file.metadata().ok()?.len().min(record.received);
    file.set_len(length).ok()?;
    file.seek(SeekFrom::End(0)).ok()?;
    Some(Held { file, length })
}

fn rest_of(record: &Record, held: Option<&Held>) -> Option<Rest> {
    let from = held.map(|held| held.length).filter(|length| *length > 0)?;
    Some(Rest { from, validator: record.validator()?.to_owned() })
}

fn judge(response: &Response<Body>, rest: Option<&Rest>, record: &Record) -> Verdict {
    let status = response.status();
    match (status.as_u16(), rest) {
        (206, Some(rest)) if continues(response, rest, record) => Verdict::Go { from: rest.from },
        (206 | 412 | 416, Some(_)) => Verdict::Anew,
        (200 | 201 | 203, _) => Verdict::Go { from: 0 },
        (408 | 429 | 500..=599, Some(_)) => Verdict::Halt(Halt::Broken(Failure::Server)),
        _ => Verdict::Halt(Halt::Failed(http::refusal(status))),
    }
}

fn continues(response: &Response<Body>, rest: &Rest, record: &Record) -> bool {
    let same = |name, known: &Option<String>| match (http::text(response.headers(), name), known) {
        (Some(found), Some(known)) => found == *known,
        _ => true,
    };
    let fits = http::content_range(response.headers())
        .is_some_and(|(first, total)| first == rest.from && total.is_none_or(|total| record.total == 0 || total == record.total));
    fits && same(header::ETAG, &record.etag) && same(header::LAST_MODIFIED, &record.modified)
}

fn attempt(shared: &Shared, job: &Arc<Job>, url: &Url) -> Result<(), Halt> {
    if job.turn() == Turn::Stop {
        return Err(Halt::Stopped);
    }
    let task = shared.mine(job, |item| Task {
        headers: item.request.headers.clone(),
        suggested: item.request.name.clone(),
        record: item.record.clone(),
    });
    let Task { headers, suggested, record } = task.ok_or(Halt::Stopped)?;
    let held = reopen(&record);
    if held.as_ref().is_some_and(|held| record.total > 0 && held.length == record.total) {
        return Ok(());
    }
    let mut rest = rest_of(&record, held.as_ref());
    let (source, response, from) = loop {
        let (source, response) = http::fetch(job, shared.proxy().as_ref(), url, &headers, rest.as_ref())?;
        match judge(&response, rest.as_ref(), &record) {
            Verdict::Go { from } => break (source, response, from),
            Verdict::Anew => rest = None,
            Verdict::Halt(halt) => return Err(halt),
        }
    };
    if !shared.mine(job, |item| !item.undecided || fits(item.request.only, &response)).ok_or(Halt::Stopped)? {
        return Err(Halt::Failed(Failure::Server));
    }
    shared.mine(job, |item| item.undecided = false);
    let mut file = match held {
        Some(held) => held.file,
        None => shared.claim(job, &name_of(&source, &response, suggested.as_deref()), Some(&source))?,
    };
    if from == 0 {
        file.set_len(0).and_then(|()| file.rewind()).map_err(|_| Halt::Failed(Failure::Disk))?;
    }
    let total = total_of(&response, from);
    let (etag, modified) = (http::text(response.headers(), header::ETAG), http::text(response.headers(), header::LAST_MODIFIED));
    shared.mine(job, |item| {
        item.record.received = from;
        item.record.total = total;
        if from == 0 {
            item.record.etag = etag;
            item.record.modified = modified;
        }
    });
    copy(shared, job, response.into_body().into_reader(), file, from, total)
}

fn fits(only: Only, response: &Response<Body>) -> bool {
    let field = |name| http::text(response.headers(), name).unwrap_or_default().trim_start().to_ascii_lowercase();
    let attached = field(header::CONTENT_DISPOSITION).starts_with("attachment");
    let kind = field(header::CONTENT_TYPE);
    let page = kind.starts_with("text/html") || kind.starts_with("application/xhtml");
    match only {
        Only::Any => true,
        Only::NotPage => attached || !page,
        Only::Attachment => attached,
    }
}

fn name_of(source: &Url, response: &Response<Body>, suggested: Option<&str>) -> String {
    let field = |name| http::text(response.headers(), name);
    name_for(source, field(header::CONTENT_DISPOSITION).as_deref(), suggested, field(header::CONTENT_TYPE).as_deref())
}

fn total_of(response: &Response<Body>, from: u64) -> u64 {
    let whole = if from > 0 { http::content_range(response.headers()).and_then(|(_, total)| total) } else { None };
    whole.or_else(|| response.body().content_length()?.checked_add(from)).unwrap_or(0)
}

fn copy(shared: &Shared, job: &Arc<Job>, mut body: BodyReader, mut file: File, from: u64, total: u64) -> Result<(), Halt> {
    let mut chunk = vec![0; CHUNK];
    let mut received = from;
    let mut meter = Meter::new(from);
    let ended = loop {
        match job.turn() {
            Turn::Stop => return Err(Halt::Stopped),
            Turn::Waited => meter = Meter::new(received),
            Turn::Go => {}
        }
        let read = match body.read(&mut chunk) {
            Ok(0) if received < total => break Err(Halt::Broken(Failure::Network)),
            Ok(0) => break Ok(()),
            Ok(read) => read,
            Err(_) => break Err(Halt::Broken(Failure::Network)),
        };
        if file.write_all(&chunk[..read]).is_err() {
            break Err(Halt::Failed(Failure::Disk));
        }
        received += read as u64;
        if total > 0 && received > total {
            break Err(Halt::Failed(Failure::Server));
        }
        if let Some(speed) = meter.tick(received) {
            shared.progress(job, received, total, Some(speed));
        }
    };
    if job.is_stopped() {
        return Err(Halt::Stopped);
    }
    shared.progress(job, received, total, None);
    ended
}
