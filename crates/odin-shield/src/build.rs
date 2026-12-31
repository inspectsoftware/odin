use std::cell::Cell;
use std::fmt;
use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::http::StatusCode;
use ureq::http::header::{ETAG, HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body, http::Response};

use crate::list_text::{assemble, looks_like_a_list, with_our_answers};
use crate::rules::{ListText, Lists, Stamp, now, read_limited, readable_resources, renew, write, write_atomically};

const LARGEST_DOWNLOAD: u64 = 32 << 20;
const LONGEST_TAG: usize = 1024;
const DEEPEST_PART: usize = 3;
const MOST_PARTS: usize = 40;
const RESOURCES: Source = Source { id: "resources", addresses: &["https://raw.githubusercontent.com/brave/adblock-resources/master/dist/resources.json"], trusted: false };

const ADS: [Source; 9] = [
    list("easylist", &["https://easylist.to/easylist/easylist.txt", "https://ublockorigin.github.io/uAssets/thirdparties/easylist.txt"]),
    list("easyprivacy", &["https://easylist.to/easylist/easyprivacy.txt", "https://ublockorigin.github.io/uAssets/thirdparties/easyprivacy.txt"]),
    list("peter-lowe", &["https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=1&mimetype=plaintext"]),
    ublock("filters", &["https://ublockorigin.github.io/uAssets/filters/filters.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt"]),
    ublock("badware", &["https://ublockorigin.github.io/uAssets/filters/badware.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt"]),
    ublock("privacy", &["https://ublockorigin.github.io/uAssets/filters/privacy.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/privacy.txt"]),
    ublock("quick-fixes", &["https://ublockorigin.github.io/uAssets/filters/quick-fixes.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt"]),
    ublock("unbreak", &["https://ublockorigin.github.io/uAssets/filters/unbreak.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/unbreak.txt"]),
    ublock("resource-abuse", &["https://ublockorigin.github.io/uAssets/filters/resource-abuse.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/resource-abuse.txt"]),
];

const COOKIE_BANNERS: [Source; 3] = [
    list("easylist-cookies", &["https://secure.fanboy.co.nz/fanboy-cookiemonster_ubo.txt", "https://ublockorigin.github.io/uAssets/thirdparties/easylist-cookies.txt"]),
    ublock("annoyances-cookies", &["https://ublockorigin.github.io/uAssets/filters/annoyances-cookies.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-cookies.txt"]),
    ublock("annoyances-others", &["https://ublockorigin.github.io/uAssets/filters/annoyances-others.txt", "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/annoyances-others.txt"]),
];

#[derive(Clone, Copy)]
struct Source {
    id: &'static str,
    addresses: &'static [&'static str],
    trusted: bool,
}

const fn list(id: &'static str, addresses: &'static [&'static str]) -> Source {
    Source { id, addresses, trusted: false }
}

const fn ublock(id: &'static str, addresses: &'static [&'static str]) -> Source {
    Source { id, addresses, trusted: true }
}

#[derive(Debug)]
pub enum BuildError {
    Busy,
    NoLists,
    Disk(io::Error),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("the lists are being built already"),
            Self::NoLists => f.write_str("no list could be downloaded"),
            Self::Disk(error) => write!(f, "the lists could not be written: {error}"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<io::Error> for BuildError {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Origin {
    address: String,
    etag: Option<String>,
    modified: Option<String>,
    hash: u64,
}

struct Saved {
    origin: Origin,
    body: Vec<u8>,
}

struct Obtained {
    copy: Option<Saved>,
    current: bool,
}

struct Download<'a> {
    agent: &'a Agent,
    folder: PathBuf,
}

fn agent(https_only: bool) -> Agent {
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    Agent::config_builder()
        .https_only(https_only)
        .http_status_as_error(false)
        .tls_config(tls)
        .user_agent("Odin")
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into()
}

fn header(response: &Response<Body>, name: HeaderName) -> Option<String> {
    let value = response.headers().get(name)?.to_str().ok()?;
    (value.len() <= LONGEST_TAG).then(|| value.to_owned())
}

fn is_part_name(name: &str) -> bool {
    name.len() <= 100 && !name.starts_with('.') && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

impl Download<'_> {
    fn saved(&self, id: &str) -> Option<Saved> {
        let mut bytes = read_limited(&self.folder.join(id), LARGEST_DOWNLOAD + (LONGEST_TAG as u64) * 8)?;
        let end = bytes.iter().position(|byte| *byte == b'\n')?;
        let origin: Origin = serde_json::from_slice(&bytes[..end]).ok()?;
        let body = bytes.split_off(end + 1);
        (seahash::hash(&body) == origin.hash).then_some(Saved { origin, body })
    }

    fn save(&self, id: &str, copy: &Saved) {
        if let Ok(origin) = serde_json::to_vec(&copy.origin) {
            let _ = write_atomically(&self.folder.join(id), &[&origin, b"\n", &copy.body]);
        }
    }

    fn ask(&self, address: &str, saved: Option<&Saved>) -> Option<Response<Body>> {
        let mut request = self.agent.get(address);
        if let Some(origin) = saved.map(|copy| &copy.origin).filter(|origin| origin.address == address) {
            for (name, value) in [(IF_NONE_MATCH, &origin.etag), (IF_MODIFIED_SINCE, &origin.modified)] {
                if let Some(value) = value {
                    request = request.header(name, value);
                }
            }
        }
        request.call().ok()
    }

    fn obtain(&self, id: &str, addresses: &[&str], fits: fn(&[u8]) -> bool) -> Obtained {
        let saved = self.saved(id).filter(|copy| fits(&copy.body));
        let mut answered = true;
        for &address in addresses {
            let Some(mut response) = self.ask(address, saved.as_ref()) else {
                answered = false;
                continue;
            };
            match response.status() {
                StatusCode::OK => {}
                StatusCode::NOT_MODIFIED if saved.is_some() => return Obtained { copy: saved, current: true },
                status => {
                    answered &= matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE);
                    continue;
                }
            }
            let (etag, modified) = (header(&response, ETAG), header(&response, LAST_MODIFIED));
            match response.body_mut().with_config().limit(LARGEST_DOWNLOAD).read_to_vec() {
                Ok(body) if fits(&body) => {
                    let origin = Origin { address: address.to_owned(), etag, modified, hash: seahash::hash(&body) };
                    let copy = Saved { origin, body };
                    self.save(id, &copy);
                    return Obtained { copy: Some(copy), current: true };
                }
                _ => answered = false,
            }
        }
        Obtained { copy: saved, current: answered }
    }

    fn list(&self, source: &Source) -> (Option<ListText>, bool) {
        let complete = Cell::new(true);
        let parts = Cell::new(0);
        let text = self.assembled(source.id, source.addresses, 0, &complete, &parts);
        let text = text.map(|text| ListText { text: with_our_answers(&text), trusted: source.trusted });
        (text, complete.get())
    }

    fn assembled(&self, id: &str, addresses: &[&str], depth: usize, complete: &Cell<bool>, parts: &Cell<usize>) -> Option<String> {
        let fits = |body: &[u8]| looks_like_a_list(&String::from_utf8_lossy(&body[..body.len().min(4096)]));
        let Obtained { copy, current } = self.obtain(id, addresses, fits);
        complete.set(complete.get() && current);
        let copy = copy?;
        let text = String::from_utf8_lossy(&copy.body);
        let base = copy.origin.address.rsplit_once('/').map(|(base, _)| base).unwrap_or_default();
        Some(assemble(&text, &mut |name| {
            if !is_part_name(name) || depth == DEEPEST_PART || parts.get() == MOST_PARTS {
                return None;
            }
            parts.set(parts.get() + 1);
            self.assembled(&format!("{id}+{name}"), &[&format!("{base}/{name}")], depth + 1, complete, parts)
        }))
    }
}

fn fingerprint(lists: &[ListText], resources: &[u8]) -> u64 {
    let hashes = lists.iter().map(|list| seahash::hash(list.text.as_bytes())).chain([seahash::hash(resources)]);
    seahash::hash(&hashes.flat_map(u64::to_le_bytes).collect::<Vec<u8>>())
}

fn build_from(folder: &Path, kind: Lists, agent: &Agent, sources: &[Source], resources: &Source) -> Result<Vec<&'static str>, BuildError> {
    let download = Download { agent, folder: folder.join("lists") };
    std::fs::create_dir_all(&download.folder)?;
    let lock = File::create(folder.join("lists.lock"))?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => BuildError::Busy,
        TryLockError::Error(error) => error.into(),
    })?;

    let (lists, found) = std::thread::scope(|scope| {
        let download = &download;
        let lists: Vec<_> = sources.iter().map(|source| scope.spawn(move || download.list(source))).collect();
        let found = download.obtain(resources.id, resources.addresses, |body| !readable_resources(body).is_empty());
        let lists: Vec<_> = lists.into_iter().map(|list| list.join().unwrap_or((None, false))).collect();
        (lists, found)
    });
    let complete = lists.iter().all(|(_, complete)| *complete) && found.current;
    let absent = sources.iter().zip(&lists).filter(|(_, (list, _))| list.is_none()).map(|(source, _)| source.id);
    let absent: Vec<_> = absent.chain(found.copy.is_none().then_some(resources.id)).collect();
    let lists: Vec<ListText> = lists.into_iter().filter_map(|(list, _)| list).collect();
    if lists.is_empty() {
        return Err(BuildError::NoLists);
    }

    let resources = found.copy.map(|copy| copy.body).unwrap_or_default();
    let stamp = Stamp { built: now(), incomplete: !complete, fingerprint: fingerprint(&lists, &resources) };
    let file = kind.file(folder);
    if !renew(&file, &stamp) {
        write(&file, lists, &resources, &stamp)?;
    }
    Ok(absent)
}

pub fn build(folder: &Path, kind: Lists) -> Result<Vec<&'static str>, BuildError> {
    let more: &[Source] = match kind {
        Lists::Ads => &[],
        Lists::AdsAndCookieBanners => &COOKIE_BANNERS,
    };
    build_from(folder, kind, &agent(true), &[&ADS, more].concat(), &RESOURCES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{Shutdown, TcpListener};
    use std::sync::{Arc, Mutex};

    const REDIRECT: &str = r#"[{"name":"noop.js","aliases":["noopjs"],"kind":{"mime":"application/javascript"},"content":"KGZ1bmN0aW9uKCl7fSkoKTs="},{"name":5}]"#;

    #[derive(Clone, Default)]
    struct Answer {
        status: u16,
        body: String,
        etag: &'static str,
    }

    #[derive(Clone, Default)]
    struct Server {
        answers: Arc<Mutex<HashMap<String, Answer>>>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        fn start() -> (Self, String) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            let server = Self::default();
            let own = server.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
                    let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default().to_owned();
                    let known = lines.take_while(|line| !line.is_empty()).find_map(|line| line.to_ascii_lowercase().strip_prefix("if-none-match: ").map(str::to_owned));
                    let answer = own.answers.lock().unwrap().get(&path).cloned().unwrap_or(Answer { status: 404, ..Answer::default() });
                    let same = answer.status == 200 && known.as_deref() == Some(answer.etag);
                    let (status, body) = if same { (304, "") } else { (answer.status, answer.body.as_str()) };
                    own.asked.lock().unwrap().push(format!("{path} {status}"));
                    let _ = write!(&stream, "HTTP/1.1 {status} x\r\nETag: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", answer.etag, body.len());
                    let _ = stream.shutdown(Shutdown::Write);
                }
            });
            (server, address)
        }

        fn set(&self, path: &str, status: u16, body: impl Into<String>, etag: &'static str) {
            self.answers.lock().unwrap().insert(path.into(), Answer { status, body: body.into(), etag });
        }

        fn asked(&self) -> Vec<String> {
            let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked.sort();
            asked
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("odin-shield-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn source(id: &'static str, address: String, trusted: bool) -> Source {
        Source { id, addresses: Vec::leak(vec![&*String::leak(address)]), trusted }
    }

    fn blocks(rules: &Rules, url: &str) -> bool {
        let request = adblock::request::Request::new(url, "https://page.example/", "image", "GET").unwrap();
        rules.engine.check_network_request(&request).should_block()
    }

    #[test]
    fn lists_are_downloaded_kept_and_asked_for_again_only_when_changed() {
        let folder = Folder::new("downloads");
        let (server, address) = Server::start();
        let sources = [source("one", format!("{address}/one.txt"), true), source("two", format!("{address}/two.txt"), false)];
        let resources = source("resources", format!("{address}/resources.json"), false);
        let run = || build_from(&folder.0, Lists::Ads, &agent(false), &sources, &resources);

        assert!(matches!(run(), Err(BuildError::NoLists)));
        assert!(Rules::read(&folder.0, Lists::Ads).is_none());
        server.asked();

        server.set("/one.txt", 200, "! one\n!#include part.txt\n!#include ../secret.txt\n||one.example^\n", "\"1\"");
        server.set("/part.txt", 200, "! part\n||part.example^\n!#include part.txt\n", "\"p\"");
        server.set("/two.txt", 200, "<html>Sign in to the network</html>", "\"2\"");
        server.set("/resources.json", 200, REDIRECT, "\"r\"");
        assert_eq!(run().unwrap(), ["two"]);
        let rules = Rules::read(&folder.0, Lists::Ads).unwrap();
        assert!(blocks(&rules, "https://one.example/a") && blocks(&rules, "https://part.example/a"));
        assert!(rules.stamp.incomplete, "a sign-in page is not a list");
        assert!(!server.asked().iter().any(|path| path.contains("secret")));

        server.set("/two.txt", 200, "[Adblock Plus 2.0]\n||two.example^\n", "\"3\"");
        run().unwrap();
        let rules = Rules::read(&folder.0, Lists::Ads).unwrap();
        assert!(blocks(&rules, "https://two.example/a") && blocks(&rules, "https://one.example/a"));
        assert!(!rules.stamp.incomplete && !rules.is_old());
        assert_eq!(server.asked(), ["/one.txt 304", "/part.txt 304", "/part.txt 304", "/part.txt 304", "/resources.json 304", "/two.txt 200"]);

        server.answers.lock().unwrap().values_mut().for_each(|answer| answer.status = 500);
        assert!(run().unwrap().is_empty());
        let offline = Rules::read(&folder.0, Lists::Ads).unwrap();
        assert!(offline.stamp.incomplete && blocks(&offline, "https://two.example/a"));
        assert_eq!(offline.stamp.fingerprint, rules.stamp.fingerprint);
    }

    #[test]
    fn damaged_files_are_built_again() {
        let folder = Folder::new("damaged");
        let (server, address) = Server::start();
        let sources = [source("one", format!("{address}/one.txt"), true)];
        let resources = source("resources", format!("{address}/resources.json"), false);
        server.set("/one.txt", 200, "! one\n||one.example^\n", "\"1\"");
        server.set("/resources.json", 200, REDIRECT, "\"r\"");
        let run = || build_from(&folder.0, Lists::Ads, &agent(false), &sources, &resources);
        run().unwrap();
        let file = Lists::Ads.file(&folder.0);
        let whole = std::fs::read(&file).unwrap();
        let mut damaged = vec![Vec::new(), b"words".to_vec(), whole[..whole.len() - 1].to_vec(), whole[..60].to_vec(), vec![0xff; 4096]];
        for place in (0..whole.len()).step_by(37).chain(0..48) {
            let mut bytes = whole.clone();
            bytes[place] ^= 0x55;
            damaged.push(bytes);
        }
        let unread = damaged.iter().filter(|bytes| {
            std::fs::write(&file, bytes).unwrap();
            Rules::read(&folder.0, Lists::Ads).is_none()
        });
        assert!(unread.count() + 16 >= damaged.len());

        std::fs::write(&file, &damaged[2]).unwrap();
        std::fs::write(folder.0.join("lists/one"), "{}\n! changed\n").unwrap();
        server.asked();
        run().unwrap();
        assert!(blocks(&Rules::read(&folder.0, Lists::Ads).unwrap(), "https://one.example/a"));
        assert_eq!(server.asked(), ["/one.txt 200", "/resources.json 304"]);
    }

    #[test]
    fn lists_that_are_gone_do_not_ask_every_hour() {
        let folder = Folder::new("gone");
        let (server, address) = Server::start();
        server.set("/one.txt", 200, "! one\n||one.example^\n", "\"1\"");
        server.set("/resources.json", 200, REDIRECT, "\"r\"");
        let sources = [source("one", format!("{address}/one.txt"), true), source("gone", format!("{address}/gone.txt"), true)];
        let resources = source("resources", format!("{address}/resources.json"), false);
        let absent = build_from(&folder.0, Lists::AdsAndCookieBanners, &agent(false), &sources, &resources).unwrap();
        assert_eq!(absent, ["gone"]);
        assert!(!Rules::read(&folder.0, Lists::AdsAndCookieBanners).unwrap().stamp.incomplete);
        assert!(Rules::read(&folder.0, Lists::Ads).is_none());
    }

    #[test]
    fn two_builds_do_not_meet() {
        let folder = Folder::new("busy");
        std::fs::create_dir_all(&folder.0).unwrap();
        let lock = File::create(folder.0.join("lists.lock")).unwrap();
        lock.lock().unwrap();
        let resources = source("resources", "http://127.0.0.1:1/".into(), false);
        assert!(matches!(build_from(&folder.0, Lists::Ads, &agent(false), &[], &resources), Err(BuildError::Busy)));
    }

    #[test]
    fn plain_addresses_are_refused_for_the_real_lists() {
        assert!(ADS.iter().chain(&COOKIE_BANNERS).chain([&RESOURCES]).flat_map(|source| source.addresses).all(|address| address.starts_with("https://")));
        assert!(agent(true).get("http://127.0.0.1:1/").call().is_err_and(|error| error.to_string().contains("https")));
    }
}
