use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use regex::{NoExpand, Regex};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::address::{host_of, site_of};
use crate::clock::{from_local, now, numbers, stamp};
use crate::file;
use crate::spaces::cut;

mod machine;

const KEEP: usize = 50;
const IN_A_MINUTE: usize = 10;
const MINUTE: u64 = 60_000;
const READ: u64 = 256 * 1024;
const MESSAGE: usize = 2000;
const FACT: usize = 300;

static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)[a-z][a-z0-9+.-]*://[^\s"`]+|\b(?:data|blob|mailto|javascript):[^\s"`]+"#).expect("a fixed pattern"));
static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)[a-z]:[\\/][^"\n]*|\\\\[^\s"]+\\[^"\n]*"#).expect("a fixed pattern"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    PageCrashed,
    PageMemory,
    PageStuck,
    OdinClosed,
    OdinError,
    PartStopped,
}

impl Kind {
    pub const ALL: [Self; 6] = [Self::PageCrashed, Self::PageMemory, Self::PageStuck, Self::OdinClosed, Self::OdinError, Self::PartStopped];

    fn code(self) -> &'static str {
        match self {
            Self::PageCrashed => "page-crashed",
            Self::PageMemory => "page-memory",
            Self::PageStuck => "page-stuck",
            Self::OdinClosed => "odin-closed",
            Self::OdinError => "odin-error",
            Self::PartStopped => "part-stopped",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::PageCrashed => "A page crashed",
            Self::PageMemory => "A page ran out of memory",
            Self::PageStuck => "A page stopped responding",
            Self::OdinClosed => "Odin closed unexpectedly",
            Self::OdinError => "An error inside Odin",
            Self::PartStopped => "A part of Odin stopped",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Crashed,
    Abnormal,
    Killed,
    OutOfMemory,
    LaunchFailed,
    Integrity,
}

impl Reason {
    fn word(self) -> &'static str {
        match self {
            Self::Crashed => "crashed",
            Self::Abnormal => "abnormal-exit",
            Self::Killed => "killed",
            Self::OutOfMemory => "oom",
            Self::LaunchFailed => "launch-failed",
            Self::Integrity => "integrity-failure",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Gone<'a> {
    pub reason: Reason,
    pub code: Option<i32>,
    pub detail: &'a str,
}

#[derive(Clone, Copy, Debug)]
pub enum Incident<'a> {
    PageGone { address: &'a str, gone: Gone<'a> },
    PageStuck { address: &'a str },
    PartStopped { part: &'a str, gone: Gone<'a> },
}

#[derive(Clone, Debug)]
pub struct About {
    pub version: String,
    pub engine: String,
}

#[derive(Clone, Copy, Debug)]
pub enum TabsAfter {
    OpenedAgain,
    KeptAside,
    CopyUsed,
}

#[derive(Clone, Copy, Debug)]
pub struct Ending {
    pub last_seen: Option<u64>,
    pub tabs: TabsAfter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub id: String,
    pub kind: Kind,
    pub place: String,
    pub time: u64,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Marker {
    time: Option<u64>,
    version: Option<String>,
}

pub struct Journal {
    folder: PathBuf,
    marker: PathBuf,
    about: About,
    started: u64,
    recent: Mutex<Vec<(u64, String)>>,
    ending: AtomicBool,
}

type Facts<'a> = Vec<(&'a str, String)>;

pub fn unexpected_end(tabs_are_open: bool) -> &'static str {
    if tabs_are_open { "Odin closed unexpectedly last time. Your tabs are open again." } else { "Odin closed unexpectedly last time." }
}

fn one_line(text: &str, length: usize) -> String {
    cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), length)
}

fn place_of(address: &str) -> String {
    match Url::parse(address) {
        Ok(url) if url.scheme() == "odin" => format!("odin://{}", url.host_str().unwrap_or_default()),
        Ok(url) if url.scheme() == "file" => "a file on this computer".into(),
        _ => Some(site_of(address)).filter(|site| !site.is_empty()).unwrap_or_else(|| "unknown".into()),
    }
}

fn without_private_parts(text: &str) -> String {
    let text = ADDRESS.replace_all(text, NoExpand("<address>"));
    FILE.replace_all(&text, NoExpand("<file>")).into_owned()
}

fn reason(gone: &Gone, address: &str) -> String {
    let mut out = gone.reason.word().to_owned();
    if let Some(code) = gone.code {
        let _ = if code < 0 { write!(out, " (0x{code:08X})") } else { write!(out, " ({code})") };
    }
    let mut detail = one_line(&without_private_parts(gone.detail), FACT);
    if let Some(host) = host_of(address).filter(|host| host.contains('.')) {
        detail = detail.replace(&host, "<site>");
    }
    if !detail.is_empty() {
        let _ = write!(out, ": {detail}");
    }
    out
}

fn parse_name(name: &str) -> Option<(Kind, u64)> {
    let mut parts = name.strip_suffix(".txt")?.split(' ');
    let (date, clock, code) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let fine = date.len() == 10 && clock.len() == 8 && parts.next().is_none_or(digits) && parts.next().is_none();
    let kind = Kind::ALL.into_iter().find(|kind| kind.code() == code).filter(|_| fine)?;
    Some((kind, from_local(numbers(date, '-')?, numbers(clock, '-')?)?))
}

impl Journal {
    pub fn open(profile: &Path, about: About) -> Self {
        Self {
            folder: profile.join("Crash logs"),
            marker: profile.join("running.json"),
            about,
            started: now(),
            recent: Mutex::default(),
            ending: AtomicBool::new(false),
        }
    }

    pub fn begin(&self, ending: Ending) -> Option<String> {
        let left = match file::read(&self.marker, READ) {
            Ok(bytes) => Some(serde_json::from_slice::<Marker>(&bytes).unwrap_or_default()),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(_) => Some(Marker::default()),
        };
        let report = left.and_then(|marker| self.write_unexpected_end(&marker, ending));
        let marker = Marker { time: Some(self.started), version: Some(self.about.version.clone()) };
        if let Ok(bytes) = serde_json::to_vec(&marker) {
            let _ = fs::write(&self.marker, bytes);
        }
        report
    }

    pub fn end(&self) {
        self.ending.store(true, Ordering::Relaxed);
        let _ = fs::remove_file(&self.marker);
    }

    fn write_unexpected_end(&self, marker: &Marker, ending: Ending) -> Option<String> {
        let tabs = match ending.tabs {
            TabsAfter::OpenedAgain => "opened again",
            TabsAfter::KeptAside => "kept in Saved tabs",
            TabsAfter::CopyUsed => "the session file was damaged, the copy was used",
        };
        let facts = vec![
            ("Last seen", ending.last_seen.map(stamp).unwrap_or_default()),
            ("Started", marker.time.map(stamp).unwrap_or_default()),
            ("Version then", one_line(marker.version.as_deref().unwrap_or_default(), 20)),
            ("Tabs", tabs.into()),
        ];
        self.write(Kind::OdinClosed, facts, "It was a crash, a power cut, or somebody ended Odin in the Task Manager.")
    }

    pub fn record(&self, incident: Incident) -> Option<String> {
        match incident {
            Incident::PageGone { address, gone } => {
                let kind = if gone.reason == Reason::OutOfMemory { Kind::PageMemory } else { Kind::PageCrashed };
                self.write(kind, vec![("Site", place_of(address)), ("Reason", reason(&gone, address))], "")
            }
            Incident::PageStuck { address } => self.write(Kind::PageStuck, vec![("Site", place_of(address))], ""),
            Incident::PartStopped { part, gone } => {
                self.write(Kind::PartStopped, vec![("Part", one_line(&without_private_parts(part), FACT)), ("Reason", reason(&gone, ""))], "")
            }
        }
    }

    fn record_panic(&self, info: &PanicHookInfo) {
        let message = without_private_parts(info.payload_as_str().unwrap_or("no message"));
        let place = info.location().map_or_else(|| "unknown".into(), |at| format!("{}:{}:{}", machine::tail_of(at.file()), at.line(), at.column()));
        let thread = std::thread::current();
        let facts = vec![
            ("Origin", place),
            ("Thread", one_line(&without_private_parts(thread.name().unwrap_or("without a name")), FACT)),
        ];
        self.write(Kind::OdinError, facts, &format!("{}\n{}", cut(&message, MESSAGE), machine::frames()));
    }

    fn is_news(&self, key: String) -> bool {
        let Ok(mut recent) = self.recent.try_lock() else {
            return false;
        };
        let now = now();
        recent.retain(|(time, _)| now.saturating_sub(*time) < MINUTE);
        let news = recent.len() < IN_A_MINUTE && recent.iter().all(|(_, old)| *old != key);
        if news {
            recent.push((now, key));
        }
        news
    }

    fn write(&self, kind: Kind, facts: Facts, text: &str) -> Option<String> {
        if self.ending.load(Ordering::Relaxed) || !self.is_news(format!("{} {facts:?} {text}", kind.code())) {
            return None;
        }
        let now = now();
        let head = [("What happened", kind.text().to_owned()), ("Time", stamp(now))];
        let foot = [
            ("Odin", self.about.version.clone()),
            ("Engine", self.about.engine.clone()),
            ("Windows", machine::windows()),
            ("Memory", machine::memory()),
            ("Running for", format!("{} min", now.saturating_sub(self.started) / MINUTE)),
        ];
        let mut out = String::new();
        for (name, value) in head.into_iter().chain(facts).chain(foot).filter(|(_, value)| !value.is_empty()) {
            let _ = write!(out, "{:<15}{value}\r\n", format!("{name}:"));
        }
        if !text.is_empty() {
            let _ = write!(out, "\r\n{}\r\n", text.trim_end().replace('\n', "\r\n"));
        }
        let id = self.write_new(&format!("{} {}", stamp(now).replace(':', "-"), kind.code()), &out)?;
        for old in self.names().into_iter().skip(KEEP) {
            let _ = fs::remove_file(self.folder.join(old));
        }
        Some(id)
    }

    fn write_new(&self, base: &str, text: &str) -> Option<String> {
        fs::create_dir_all(&self.folder).ok()?;
        for number in 1..=IN_A_MINUTE + KEEP {
            let name = if number == 1 { format!("{base}.txt") } else { format!("{base} {number}.txt") };
            match OpenOptions::new().write(true).create_new(true).open(self.folder.join(&name)) {
                Ok(mut file) => return file.write_all(text.as_bytes()).is_ok().then_some(name),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return None,
            }
        }
        None
    }

    fn names(&self) -> Vec<String> {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let mut names: Vec<String> =
            files.filter_map(|file| file.file_name().into_string().ok()).filter(|name| parse_name(name).is_some()).collect();
        names.sort_unstable_by(|a, b| b.cmp(a));
        names
    }

    pub fn list(&self) -> Vec<Report> {
        let report = |id: String| {
            let (kind, time) = parse_name(&id)?;
            let text = self.read(&id).unwrap_or_default();
            let place = text.lines().find_map(|line| line.strip_prefix("Site:").or_else(|| line.strip_prefix("Part:")));
            Some(Report { place: place.unwrap_or_default().trim().into(), id, kind, time })
        };
        self.names().into_iter().filter_map(report).collect()
    }

    pub fn read(&self, id: &str) -> Option<String> {
        parse_name(id)?;
        let bytes = file::read(&self.folder.join(id), READ).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn remove(&self, id: &str) -> bool {
        parse_name(id).is_some() && fs::remove_file(self.folder.join(id)).is_ok()
    }

    pub fn clear(&self) {
        for name in self.names() {
            self.remove(&name);
        }
    }

    pub fn folder(&self) -> &Path {
        let _ = fs::create_dir_all(&self.folder);
        &self.folder
    }
}

pub fn install_panic_hook(journal: Arc<Journal>) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        journal.record_panic(info);
        before(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Folder;

    const GONE: Gone = Gone { reason: Reason::Crashed, code: Some(-1_073_741_819), detail: "" };
    const ENDING: Ending = Ending { last_seen: None, tabs: TabsAfter::OpenedAgain };

    fn journal(folder: &Folder) -> Journal {
        Journal::open(&folder.0, About { version: "1.2.3".into(), engine: "Servo 0.9".into() })
    }

    #[test]
    fn a_report_names_the_site_and_nothing_more() {
        let folder = Folder::new("report");
        let journal = journal(&folder);
        let address = "https://user:word@www.ravens.example/secret?token=12345";
        let detail = format!("no answer\nfrom www.ravens.example: {address} in 'C:\\Users\\Me\\a (b)\\c.txt'");
        let id = journal.record(Incident::PageGone { address, gone: Gone { detail: &detail, ..GONE } }).unwrap();
        let text = journal.read(&id).unwrap();
        assert!(text.contains("Site:          ravens.example\r\n"), "{text}");
        assert!(text.contains("Reason:        crashed (0xC0000005): no answer from <site>: <address> in '<file>\r\n"), "{text}");
        assert!(text.contains("Odin:          1.2.3\r\n") && text.contains("GB in the computer") && text.contains("Windows:       10."), "{text}");
        assert!(!text.contains("secret") && !text.contains("12345") && !text.contains("Users"));
        let [report] = &journal.list()[..] else { panic!("one report") };
        assert_eq!((report.id.as_str(), report.kind, report.place.as_str()), (id.as_str(), Kind::PageCrashed, "ravens.example"));
        assert!(now() - report.time < MINUTE);
    }

    #[test]
    fn places_are_told_without_details() {
        for (address, place) in [
            ("odin://settings/#x", "odin://settings"),
            ("file:///C:/Users/Me/a.html", "a file on this computer"),
            ("about:blank", "unknown"),
            ("data:text/html,secret", "unknown"),
            ("", "unknown"),
        ] {
            assert_eq!(place_of(address), place);
        }
    }

    #[test]
    fn messages_lose_what_is_private() {
        for (message, clean) in [
            ("open https://a.example/x_(y)/z failed", "open <address> failed"),
            ("bad data:text/html,<b>secret", "bad <address>"),
            (r#"Os { path: "C:\\Users\\O'Brien\\a (x86)\\b" }"#, r#"Os { path: "<file>" }"#),
            (r"read \\server\share\my file.txt", "read <file>"),
            ("called `Option::unwrap()` on a `None` value", "called `Option::unwrap()` on a `None` value"),
        ] {
            assert_eq!(without_private_parts(message), clean);
        }
    }

    #[test]
    fn repeated_trouble_does_not_fill_the_folder() {
        let folder = Folder::new("repeated");
        let journal = journal(&folder);
        let stuck = |site: usize| journal.record(Incident::PageStuck { address: &format!("https://site{site}.example/") });
        assert!(stuck(0).is_some());
        assert_eq!(stuck(0), None);
        assert_eq!((1..30).filter(|site| stuck(*site).is_some()).count(), IN_A_MINUTE - 1);
        assert_eq!(journal.list().len(), IN_A_MINUTE);
        journal.clear();
        assert!(journal.list().is_empty());
    }

    #[test]
    fn only_the_newest_reports_stay_and_other_files_are_left_alone() {
        let folder = Folder::new("limit");
        let journal = journal(&folder);
        let logs = journal.folder().to_owned();
        for second in 0..59 {
            fs::write(logs.join(format!("2020-01-01 10-00-{second:02} page-stuck.txt")), b"\xFF\xFESite:   x\n").unwrap();
        }
        for other in ["notes.txt", "2020-01-01 10-00-00 other.txt", "2020-99-01 10-00-00 page-stuck.txt", "2020-01-01 10-00-00 page-stuck 2 3.txt"] {
            fs::write(logs.join(other), "mine").unwrap();
        }
        let gone = Gone { reason: Reason::OutOfMemory, code: None, detail: "" };
        let id = journal.record(Incident::PartStopped { part: "GPU\nSite: x", gone }).unwrap();
        let list = journal.list();
        assert_eq!((list.len(), list[0].id.as_str(), list[0].place.as_str()), (KEEP, id.as_str(), "GPU Site: x"));
        assert_eq!(fs::read_dir(&logs).unwrap().count(), KEEP + 4);
        journal.clear();
        assert_eq!(fs::read_dir(&logs).unwrap().count(), 4);
    }

    #[test]
    fn names_from_a_page_cannot_leave_the_folder() {
        let folder = Folder::new("names");
        let journal = journal(&folder);
        journal.begin(ENDING);
        for id in ["../running.json", "..\\running.json", "", "2020-01-01 10-00-00 page-stuck\\..\\..\\..\\running.json", "2020-01-01 10-00-00 page-stuck \u{661}.txt"] {
            assert_eq!(journal.read(id), None);
            assert!(!journal.remove(id));
        }
        assert_eq!(folder.names(), ["running.json"]);
    }

    #[test]
    fn a_sudden_end_is_noticed_once() {
        let folder = Folder::new("ending");
        let first = journal(&folder);
        assert_eq!(first.begin(ENDING), None);
        let second = journal(&folder);
        let id = second.begin(Ending { last_seen: Some(now()), tabs: TabsAfter::KeptAside }).unwrap();
        let text = second.read(&id).unwrap();
        for part in ["Last seen:     2", "Started:       2", "Version then:  1.2.3", "kept in Saved tabs", "Task Manager.\r\n"] {
            assert!(text.contains(part), "{part} in {text}");
        }
        second.end();
        assert_eq!(second.record(Incident::PageStuck { address: "https://a.example/" }), None);
        assert_eq!(journal(&folder).begin(ENDING), None);
        for broken in ["", "[", r#"{"time":"x"}"#, r#"{"time":18446744073709551615,"version":null}"#] {
            fs::write(folder.0.join("running.json"), broken).unwrap();
            let journal = journal(&folder);
            assert!(journal.begin(ENDING).is_some(), "{broken}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_no_trouble() {
        let folder = Folder::new("denied");
        fs::write(folder.0.join("Crash logs"), "a file").unwrap();
        fs::create_dir(folder.0.join("running.json")).unwrap();
        let journal = journal(&folder);
        assert_eq!(journal.begin(ENDING), None);
        assert!(journal.list().is_empty());
        journal.end();
    }
}
