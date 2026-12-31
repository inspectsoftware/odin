use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::{Host, Url};

use crate::file;

pub const FEED: Feed = Feed {
    address: "https://github.com/inspectsoftware/odin/releases/latest/download",
    keys: &[key(include_bytes!("../keys/main.txt")), key(include_bytes!("../keys/spare.txt"))],
};
pub const FIRST_CHECK: Duration = Duration::from_secs(60);
pub const EVERY: Duration = Duration::from_secs(24 * 3600);
pub const READY_NOTICE: &str = "Odin {version} is ready. It installs itself when you close the browser.";

const DESCRIPTION: &str = "latest.json";
const SIGNATURE: &str = "latest.json.sig";
const SIGNATURE_BYTES: u64 = 64;
const DESCRIPTION_BYTES: u64 = 64 * 1024;
const INSTALLER_BYTES: u64 = 1024 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug)]
pub struct Feed<'a> {
    pub address: &'a str,
    pub keys: &'a [[u8; 32]],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NoFeed,
    Idle,
    Checking,
    Latest,
    Loading,
    Ready,
    Failed,
}

impl Status {
    #[cfg(test)]
    pub const ALL: [Self; 7] = [Self::NoFeed, Self::Idle, Self::Checking, Self::Latest, Self::Loading, Self::Ready, Self::Failed];

    pub fn text(self) -> Option<&'static str> {
        Some(match self {
            Self::NoFeed => "This version has no update address yet, so new versions have to be installed by hand.",
            Self::Idle => return None,
            Self::Checking => "Looking for a new version…",
            Self::Latest => "You have the latest version.",
            Self::Loading => "Loading version {version}: {percent}",
            Self::Ready => "Version {version} is ready.",
            Self::Failed => "The check did not work. Odin will try again later.",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub status: Status,
    pub version: Option<String>,
    pub percent: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version([u32; 3]);

#[derive(Deserialize)]
struct Description {
    version: String,
    file: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Debug)]
struct Release {
    version: Version,
    from: Url,
    size: u64,
    sha256: [u8; 32],
}

struct State {
    info: Info,
    ready: Option<Release>,
}

pub struct Updates {
    feed: Option<(Url, Vec<[u8; 32]>)>,
    folder: PathBuf,
    current: Option<Version>,
    state: Mutex<State>,
}

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut number = || parts.next().filter(|part| part.bytes().all(|b| b.is_ascii_digit()))?.parse().ok();
        let version = Self([number()?, number()?, number()?]);
        parts.next().is_none().then_some(version)
    }

    fn text(self) -> String {
        let Self([major, minor, patch]) = self;
        format!("{major}.{minor}.{patch}")
    }
}

impl Release {
    fn read(bytes: &[u8], feed: &Url) -> Option<Self> {
        let raw: Description = serde_json::from_slice(bytes).ok()?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        let fine = raw.file.len() <= 100 && raw.file.ends_with(".exe") && !raw.file.starts_with('.') && raw.file.bytes().all(plain);
        let release = Self {
            version: Version::parse(&raw.version)?,
            from: feed.join(&raw.file).ok()?,
            size: raw.size,
            sha256: from_hex(&raw.sha256)?,
        };
        (fine && (1..=INSTALLER_BYTES).contains(&raw.size)).then_some(release)
    }

    fn name(&self) -> String {
        format!("Odin-Setup-{}.exe", self.version.text())
    }
}

const fn digit(letter: u8) -> u8 {
    match letter {
        b'0'..=b'9' => letter - b'0',
        b'a'..=b'f' => letter - b'a' + 10,
        _ => panic!("a key is written in small hexadecimal letters"),
    }
}

const fn key(text: &[u8]) -> [u8; 32] {
    let mut key = [0; 32];
    let mut place = 0;
    while place < key.len() {
        key[place] = digit(text[2 * place]) << 4 | digit(text[2 * place + 1]);
        place += 1;
    }
    key
}

pub fn from_hex(text: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

fn feed_address(feed: &str) -> Option<Url> {
    let url = Url::parse(&format!("{}/", feed.trim_end_matches('/'))).ok()?;
    let own_computer = matches!(url.host(), Some(Host::Ipv4(address)) if address.is_loopback());
    (url.scheme() == "https" || url.scheme() == "http" && own_computer).then_some(url)
}

fn copy_checked(from: impl Read, to: &mut impl Write, release: &Release, mut progress: impl FnMut(u8)) -> io::Result<bool> {
    let mut from = from.take(release.size + 1);
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0;
    loop {
        let count = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hash.update(&buffer[..count]);
        to.write_all(&buffer[..count])?;
        done += count as u64;
        progress((done.min(release.size) * 100 / release.size) as u8);
    }
    Ok(done == release.size && hash.finalize()[..] == release.sha256)
}

fn is_whole(path: &Path, release: &Release) -> bool {
    let size = fs::metadata(path).map(|file| file.len());
    size.is_ok_and(|size| size == release.size)
        && File::open(path).is_ok_and(|file| copy_checked(file, &mut io::sink(), release, |_| {}).unwrap_or(false))
}

impl Updates {
    pub fn new(feed: Option<Feed>, folder: &Path, current: &str) -> Self {
        let feed = feed.and_then(|feed| Some((feed_address(feed.address)?, feed.keys.to_vec())));
        let status = if feed.is_some() { Status::Idle } else { Status::NoFeed };
        let info = Info { status, version: None, percent: 0 };
        Self { feed, folder: folder.into(), current: Version::parse(current), state: Mutex::new(State { info, ready: None }) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn info(&self) -> Info {
        self.state().info.clone()
    }

    pub fn check(&self, changed: impl Fn(Info)) {
        let Some((feed, keys)) = &self.feed else {
            return;
        };
        let tell = |change: &dyn Fn(&mut Info)| {
            let info = {
                let mut state = self.state();
                change(&mut state.info);
                state.info.clone()
            };
            changed(info);
        };
        {
            let mut state = self.state();
            if matches!(state.info.status, Status::Checking | Status::Loading | Status::Ready) {
                return;
            }
            state.info.status = Status::Checking;
        }
        changed(self.info());
        let status = match self.look(feed, keys) {
            None => Status::Failed,
            Some(release) if self.current.is_none_or(|current| release.version <= current) => Status::Latest,
            Some(release) => {
                tell(&|info| *info = Info { status: Status::Loading, version: Some(release.version.text()), percent: 0 });
                let loaded = self.load(&release, |percent| {
                    if self.info().percent != percent {
                        tell(&|info| info.percent = percent);
                    }
                });
                if loaded {
                    self.state().ready = Some(release);
                    Status::Ready
                } else {
                    Status::Failed
                }
            }
        };
        tell(&|info| info.status = status);
    }

    pub fn installer(&self) -> Option<PathBuf> {
        let release = self.state().ready.clone()?;
        let path = self.folder.join(release.name());
        if is_whole(&path, &release) {
            return Some(path);
        }
        let mut state = self.state();
        state.ready = None;
        state.info.status = Status::Failed;
        None
    }

    fn ask(&self, address: &Url) -> Option<ureq::Body> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(address.scheme() == "https")
            .max_redirects(5)
            .timeout_connect(Some(PATIENCE))
            .timeout_recv_response(Some(PATIENCE))
            .timeout_per_read(Some(PATIENCE))
            .user_agent("Odin")
            .build()
            .into();
        agent.get(address.as_str()).call().ok().map(|answer| answer.into_body())
    }

    fn read(&self, address: &Url, most: u64) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        self.ask(address)?.into_reader().take(most + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= most).then_some(bytes)
    }

    fn look(&self, feed: &Url, keys: &[[u8; 32]]) -> Option<Release> {
        let description = self.read(&feed.join(DESCRIPTION).ok()?, DESCRIPTION_BYTES)?;
        let signature = self.read(&feed.join(SIGNATURE).ok()?, SIGNATURE_BYTES)?;
        let signed = keys.iter().any(|key| UnparsedPublicKey::new(&ED25519, key).verify(&description, &signature).is_ok());
        if signed { Release::read(&description, feed) } else { None }
    }

    fn load(&self, release: &Release, progress: impl FnMut(u8)) -> bool {
        let path = self.folder.join(release.name());
        self.remove_others(&path);
        if is_whole(&path, release) {
            return true;
        }
        let part = file::beside(&path, ".part");
        let loaded = self.fetch(release, &part, progress).unwrap_or(false) && fs::rename(&part, &path).is_ok();
        if !loaded {
            let _ = fs::remove_file(&part);
        }
        loaded
    }

    fn fetch(&self, release: &Release, to: &Path, progress: impl FnMut(u8)) -> io::Result<bool> {
        fs::create_dir_all(&self.folder)?;
        let body = self.ask(&release.from).ok_or(io::ErrorKind::NotConnected)?;
        let mut file = File::create(to)?;
        let whole = copy_checked(body.into_reader(), &mut file, release, progress)?;
        file.sync_all()?;
        Ok(whole)
    }

    fn remove_others(&self, wanted: &Path) {
        for old in fs::read_dir(&self.folder).into_iter().flatten().flatten().map(|file| file.path()) {
            let ours = old.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("Odin-Setup-"));
            if ours && old != wanted {
                let _ = fs::remove_file(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Folder;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, LazyLock};

    const SPARE: u8 = 7;
    static SETUP: [u8; 300_000] = [1; 300_000];

    struct Server {
        feed: String,
        asked: Arc<Mutex<Vec<String>>>,
    }

    fn pair(seed: u8) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
    }

    fn feed(address: &str) -> Option<Feed<'_>> {
        static KEYS: LazyLock<[[u8; 32]; 2]> = LazyLock::new(|| [1, SPARE].map(|seed| pair(seed).public_key().as_ref().try_into().unwrap()));
        Some(Feed { address, keys: &*KEYS })
    }

    fn serve(description: String, setup: &'static [u8]) -> Server {
        let signature = pair(1).sign(description.as_bytes()).as_ref().to_vec();
        serve_signed(description, signature, setup)
    }

    fn serve_signed(description: String, signature: Vec<u8>, setup: &'static [u8]) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let feed = format!("http://{}/odin", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let head: Vec<String> = BufReader::new(&stream).lines().map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
                let (status, body) = match head[0].split(' ').nth(1) {
                    Some("/odin/latest.json") => ("200 OK", description.as_bytes()),
                    Some("/odin/latest.json.sig") => ("200 OK", &signature[..]),
                    Some("/odin/setup.exe") => ("200 OK", setup),
                    _ => ("404 Not Found", &b""[..]),
                };
                log.lock().unwrap().push(head.join("\n"));
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
        });
        Server { feed, asked }
    }

    fn describe(version: &str, file: &str, size: usize) -> String {
        let sha256: String = Sha256::digest(SETUP).iter().map(|byte| format!("{byte:02x}")).collect();
        format!(r#"{{"version":"{version}","file":"{file}","size":{size},"sha256":"{sha256}"}}"#)
    }

    fn check(updates: &Updates) -> Vec<Status> {
        let seen = Mutex::new(Vec::new());
        updates.check(|info| seen.lock().unwrap().push(info.status));
        let mut seen = seen.into_inner().unwrap();
        seen.dedup();
        seen
    }

    #[test]
    fn without_a_feed_nothing_happens() {
        let folder = Folder::new("no-feed");
        for feed in [None, feed("http://updates.example/"), feed("ftp://127.0.0.1/"), feed("")] {
            let updates = Updates::new(feed, &folder.0, "0.1.0");
            assert!(check(&updates).is_empty());
            assert_eq!((updates.info().status, updates.installer()), (Status::NoFeed, None));
        }
    }

    #[test]
    fn a_new_version_is_loaded_and_checked_again_before_it_runs() {
        let folder = Folder::new("new-version");
        let server = serve(describe("9.9.9", "setup.exe", SETUP.len()), &SETUP);
        fs::write(folder.0.join("Odin-Setup-0.0.9.exe"), "old").unwrap();
        fs::write(folder.0.join("notes.txt"), "mine").unwrap();
        let updates = Updates::new(feed(&server.feed), &folder.0, "0.1.0");
        assert_eq!(updates.installer(), None);
        assert_eq!(check(&updates), [Status::Checking, Status::Loading, Status::Ready]);
        assert_eq!(updates.info(), Info { status: Status::Ready, version: Some("9.9.9".into()), percent: 100 });
        assert!(check(&updates).is_empty());
        let path = updates.installer().unwrap();
        assert_eq!(fs::read(&path).unwrap(), SETUP);
        assert_eq!(folder.names(), ["Odin-Setup-9.9.9.exe", "notes.txt"]);

        let again = Updates::new(feed(&server.feed), &folder.0, "0.1.0");
        assert_eq!(check(&again).last(), Some(&Status::Ready));
        let asked = server.asked.lock().unwrap().clone();
        assert_eq!(asked.iter().filter(|head| head.contains("setup.exe")).count(), 1);
        assert!(asked.iter().all(|head| head.to_lowercase().contains("user-agent: odin\n") || head.to_lowercase().ends_with("user-agent: odin")));

        fs::write(&path, [2; SETUP.len()]).unwrap();
        assert_eq!((updates.installer(), updates.info().status), (None, Status::Failed));
    }

    #[test]
    fn the_same_or_an_older_version_is_no_update() {
        let folder = Folder::new("same-version");
        for version in ["0.1.0", "0.0.99"] {
            let server = serve(describe(version, "setup.exe", SETUP.len()), &SETUP);
            assert_eq!(check(&Updates::new(feed(&server.feed), &folder.0, "0.1.0")), [Status::Checking, Status::Latest]);
        }
        assert!(folder.names().is_empty());
    }

    #[test]
    fn a_wrong_installer_is_thrown_away() {
        let folder = Folder::new("wrong");
        for (size, setup) in [(SETUP.len(), &[2; SETUP.len()][..]), (SETUP.len() - 1, &SETUP), (SETUP.len() + 1, &SETUP), (SETUP.len(), b"")] {
            let server = serve(describe("9.9.9", "setup.exe", size), setup);
            let updates = Updates::new(feed(&server.feed), &folder.0, "0.1.0");
            assert_eq!(check(&updates), [Status::Checking, Status::Loading, Status::Failed]);
            assert_eq!(updates.installer(), None);
            assert!(folder.names().is_empty());
            assert_eq!(check(&updates).len(), 3);
        }
    }

    #[test]
    fn a_description_without_our_signature_is_refused() {
        let folder = Folder::new("unsigned");
        let ours = describe("9.9.9", "setup.exe", SETUP.len());
        let signed = |seed, text: &str| pair(seed).sign(text.as_bytes()).as_ref().to_vec();
        let long = [signed(1, &ours), vec![0]].concat();
        for signature in [Vec::new(), vec![0; 64], signed(2, &ours), signed(1, &describe("9.9.8", "setup.exe", SETUP.len())), long] {
            let server = serve_signed(ours.clone(), signature, &SETUP);
            let updates = Updates::new(feed(&server.feed), &folder.0, "0.1.0");
            assert_eq!(check(&updates), [Status::Checking, Status::Failed]);
            assert!(updates.installer().is_none() && folder.names().is_empty());
            assert!(!server.asked.lock().unwrap().iter().any(|head| head.contains("setup.exe")));
        }
    }

    #[test]
    fn the_spare_key_signs_as_well() {
        let folder = Folder::new("spare");
        let description = describe("9.9.9", "setup.exe", SETUP.len());
        let signature = pair(SPARE).sign(description.as_bytes()).as_ref().to_vec();
        let server = serve_signed(description, signature, &SETUP);
        assert_eq!(check(&Updates::new(feed(&server.feed), &folder.0, "0.1.0")).last(), Some(&Status::Ready));
    }

    #[test]
    fn the_own_feed_is_encrypted_and_has_two_different_keys() {
        assert_eq!(feed_address(FEED.address).unwrap().scheme(), "https");
        assert_eq!(FEED.keys.len(), 2);
        assert_ne!(FEED.keys[0], FEED.keys[1]);
    }

    #[test]
    fn a_bad_description_is_refused() {
        let address = feed_address("https://updates.example/odin").unwrap();
        let good = describe("1.2.3", "setup.exe", 5);
        assert_eq!(Release::read(good.as_bytes(), &address).unwrap().from.as_str(), "https://updates.example/odin/setup.exe");
        for bad in [
            String::new(),
            "[]".into(),
            good.replace("1.2.3", "1.2"),
            good.replace("1.2.3", "1.2.3-beta"),
            good.replace("1.2.3", "1.2.99999999999"),
            good.replace("setup.exe", "../setup.exe"),
            good.replace("setup.exe", "https://other.example/setup.exe"),
            good.replace("setup.exe", "setup.bat"),
            good.replace(":5,", ":0,"),
            good.replace(":5,", ":99999999999,"),
            good.replace(r#""sha256":""#, r#""sha256":"ж"#),
        ] {
            assert!(Release::read(bad.as_bytes(), &address).is_none(), "{bad}");
        }
        let folder = Folder::new("bad-description");
        let server = serve(" ".repeat(DESCRIPTION_BYTES as usize + 1), &SETUP);
        assert_eq!(check(&Updates::new(feed(&server.feed), &folder.0, "0.1.0")), [Status::Checking, Status::Failed]);
        assert_eq!(check(&Updates::new(feed("http://127.0.0.1:1/"), &folder.0, "0.1.0")), [Status::Checking, Status::Failed]);
        assert!(Version::parse("0.10.0") > Version::parse("0.9.9"));
    }
}
