/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::fs::{self, File};
use std::io::{self, Write};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use log::warn;
use parking_lot::{Condvar, Mutex};

use crate::http_loader::HttpState;

const DELAY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
pub enum Part {
    Cookies,
    SignIns,
    Hsts,
}

const PARTS: [(Part, &str); 3] = [
    (Part::Cookies, "cookie_jar.json"),
    (Part::SignIns, "auth_cache.json"),
    (Part::Hsts, "hsts_list.json"),
];

#[derive(Debug, Default)]
struct Waiting {
    parts: [bool; 3],
    hurry: bool,
    end: bool,
}

#[derive(Debug, Default)]
pub struct Saver {
    waiting: Mutex<Waiting>,
    news: Condvar,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Saver {
    pub fn start(self: &Arc<Self>, state: Arc<HttpState>, folder: PathBuf) {
        let saver = self.clone();
        let thread = thread::Builder::new()
            .name("CookieSaver".to_owned())
            .spawn(move || saver.run(&state, &folder))
            .expect("Thread spawning failed");
        *self.thread.lock() = Some(thread);
    }

    pub fn save_soon(&self, part: Part) {
        let mut waiting = self.waiting.lock();
        if !mem::replace(&mut waiting.parts[part as usize], true) {
            self.news.notify_one();
        }
    }

    pub fn save_now(&self, part: Part) {
        let mut waiting = self.waiting.lock();
        waiting.parts[part as usize] = true;
        waiting.hurry = true;
        self.news.notify_one();
    }

    pub fn finish(&self) {
        *self.waiting.lock() = Waiting {
            parts: [true; 3],
            hurry: true,
            end: true,
        };
        self.news.notify_one();
        if let Some(thread) = self.thread.lock().take() {
            let _ = thread.join();
        }
    }

    fn run(&self, state: &HttpState, folder: &Path) {
        for (_, name) in PARTS {
            let _ = fs::remove_file(unfinished(folder, name));
        }
        let mut waiting = self.waiting.lock();
        loop {
            while !waiting.parts.contains(&true) {
                self.news.wait(&mut waiting);
            }
            let due = Instant::now() + DELAY;
            while !waiting.hurry && !self.news.wait_until(&mut waiting, due).timed_out() {}
            let parts = mem::take(&mut waiting.parts);
            waiting.hurry = false;
            let end = waiting.end;
            drop(waiting);
            let failed = PARTS.map(|(part, name)| {
                parts[part as usize] &&
                    save(part, state, folder, name)
                        .inspect_err(|error| warn!("Could not write {name}: {error}"))
                        .is_err()
            });
            if end {
                return;
            }
            waiting = self.waiting.lock();
            for (part, failed) in waiting.parts.iter_mut().zip(failed) {
                *part |= failed;
            }
        }
    }
}

fn unfinished(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.new"))
}

fn save(part: Part, state: &HttpState, folder: &Path, name: &str) -> io::Result<()> {
    let text = match part {
        Part::Cookies => {
            let mut jar = state.cookie_jar.write();
            jar.remove_all_expired_cookies();
            serde_json::to_vec(&*jar)
        },
        Part::SignIns => serde_json::to_vec(&*state.auth_cache.read()),
        Part::Hsts => serde_json::to_vec(&*state.hsts_list.read()),
    }?;
    let new = unfinished(folder, name);
    let written = File::create(&new)
        .and_then(|mut file| {
            file.write_all(&text)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&new, folder.join(name)));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}
