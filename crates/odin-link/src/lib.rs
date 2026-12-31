use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub type PageId = u64;

pub const PROGRAM: &str = "odin-fallback.exe";
pub const FOLDER: &str = "fallback";
pub const LINKED: &str = "odin-linked";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Setup {
    pub storage: String,
    pub keep: bool,
    pub silent: bool,
    pub language: String,
    pub accept_languages: String,
    pub frame_rate: u32,
    pub cache_bytes: Option<u64>,
    pub proxy: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub caps: bool,
    pub left: bool,
    pub middle: bool,
    pub right: bool,
    pub keypad: bool,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyStage {
    Down,
    Up,
    Text,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    Move { x: i32, y: i32, held: Held },
    Leave,
    Press { x: i32, y: i32, button: Button, down: bool, count: i32, held: Held },
    Wheel { x: i32, y: i32, dx: i32, dy: i32, held: Held },
    Key { stage: KeyStage, code: i32, native: i32, letter: u16, held: Held },
    Compose { text: String, from: u32, to: u32 },
    Commit { text: String },
    CancelCompose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PastePlain,
    Delete,
    SelectAll,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Biscuit {
    pub url: String,
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadOrder {
    Pause,
    Resume,
    Cancel,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Order {
    Setup(Setup),
    Open { page: PageId, url: String, size: Size, shown: bool, muted: bool, zoom: f64, early: String },
    Close { page: PageId },
    AskToClose { page: PageId },
    AskToLeave { page: PageId },
    Load { page: PageId, url: String },
    Reload { page: PageId, afresh: bool },
    Stop { page: PageId },
    Back { page: PageId },
    Forward { page: PageId },
    Resize { page: PageId, size: Size },
    Show { page: PageId, shown: bool, period: u32 },
    Focus { page: PageId, focused: bool },
    Input { page: PageId, input: Input },
    Edit { page: PageId, edit: Edit },
    Find { page: PageId, text: String, forward: bool, again: bool, case: bool },
    StopFind { page: PageId },
    Zoom { page: PageId, factor: f64 },
    Mute { page: PageId, muted: bool },
    Script { page: PageId, code: String },
    Ask { page: PageId, question: u64, code: String },
    Style { page: PageId, css: String },
    LeaveFullscreen { page: PageId },
    Used { page: PageId, slot: u32, stamp: u64 },
    Answer { request: u64, yes: bool, text: String },
    Refuse { request: u64 },
    Login { request: u64, name: Option<String>, password: String },
    Files { request: u64, paths: Vec<String> },
    Save { request: u64, path: Option<String> },
    Download { page: PageId, url: String },
    DownloadTo { download: u32, order: DownloadOrder },
    Cookies { list: Vec<Biscuit> },
    ListCookies,
    ForgetCookies { domains: Option<Vec<String>> },
    ForgetStorage { page: PageId, origins: Vec<String> },
    EmptyCache,
    ForgetPermissions { origin: String },
    Freeze { page: PageId, frozen: bool },
    Rate { rate: u32 },
    Proxy { server: Option<String> },
    Shield { lists: Option<String>, settings: serde_json::Value, plain: Vec<String> },
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Asking {
    Alert,
    Confirm,
    Prompt,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pick {
    One,
    Many,
    Folder,
    Save,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub x: i32,
    pub y: i32,
    pub link: Option<String>,
    pub image: Option<String>,
    pub media: Option<String>,
    pub selection: String,
    pub editable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub download: u32,
    pub received: i64,
    pub total: i64,
    pub speed: i64,
    pub path: String,
    pub done: bool,
    pub cancelled: bool,
    pub failed: bool,
    pub paused: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Guarded {
    Begun(String),
    Blocked(String),
    Upgraded(String),
    Looped(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum News {
    Ready { engine: String },
    Frame { page: PageId, period: u32, slot: u32, stamp: u64, texture: u64, width: u32, height: u32 },
    Address { page: PageId, url: String },
    Trail { page: PageId, urls: Vec<String>, place: usize },
    Title { page: PageId, title: String },
    Icon { page: PageId, width: u32, height: u32, rgba: String },
    Loading { page: PageId, loading: bool, back: bool, forward: bool },
    Begun { page: PageId },
    Loaded { page: PageId, status: i32 },
    Failed { page: PageId, url: String, code: i32, reason: String },
    Cursor { page: PageId, name: String },
    Hint { page: PageId, text: String },
    Status { page: PageId, text: String },
    Fullscreen { page: PageId, on: bool },
    Popup { page: PageId, child: Option<PageId>, url: String, front: bool },
    Outside { page: PageId, url: String },
    Menu { page: PageId, spot: Spot },
    Dialog { page: PageId, request: u64, kind: Asking, site: String, message: String, text: String },
    Login { page: PageId, request: u64, host: String, realm: String, proxy: bool },
    Permission { page: PageId, request: u64, site: String, wants: Vec<String> },
    PermissionGone { request: u64 },
    Files { page: PageId, request: u64, pick: Pick, name: String, extensions: Vec<String> },
    Save { page: PageId, request: u64, download: u32, url: String, name: String, mime: String, total: i64 },
    Progress { page: PageId, progress: Progress },
    Found { page: PageId, total: i32, current: i32, last: bool },
    Field { page: PageId, on: bool },
    Caret { page: PageId, x: i32, y: i32, width: i32, height: i32 },
    Blocked { page: PageId, url: String },
    Shielded { page: PageId, event: Guarded },
    Sending { page: PageId, files: i32 },
    CookieDomains { domains: Vec<String> },
    Process { page: PageId, pid: u32 },
    Answered { page: PageId, question: u64, value: String },
    Crashed { page: PageId, reason: String },
    Leaves { page: PageId, may: bool },
    ScreenWanted { page: PageId },
    Closed { page: PageId },
}

const INSIDE: [&str; 24] = [
    "about", "blob", "brave", "chrome", "chrome-devtools", "chrome-error", "chrome-extension", "chrome-search", "chrome-untrusted", "data", "devtools", "file",
    "filesystem", "ftp", "http", "https", "javascript", "odin", "odin-save", "resource", "vbscript", "view-source", "ws", "wss",
];

pub fn is_outside(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|letter: char| letter.is_ascii_alphabetic())
            && scheme.chars().all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter))
            && !INSIDE.contains(&&*scheme.to_ascii_lowercase())
    })
}

pub fn write(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

pub fn read<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    loop {
        line.clear();
        if from.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if !line.trim().is_empty() {
            return serde_json::from_str(&line).map(Some).map_err(Into::into);
        }
    }
}

pub fn pack(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|byte| [DIGITS[(byte >> 4) as usize] as char, DIGITS[(byte & 15) as usize] as char]).collect()
}

pub fn unpack(text: &str) -> Option<Vec<u8>> {
    let digit = |letter: u8| (letter as char).to_digit(16).map(|value| value as u8);
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    bytes.chunks_exact(2).map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_way() {
        let mut wire = Vec::new();
        write(&mut wire, &Order::Load { page: 7, url: "https://example.org/\nü".into() }).unwrap();
        write(&mut wire, &Order::Quit).unwrap();
        let mut from = io::Cursor::new(wire);
        match read::<Order>(&mut from).unwrap() {
            Some(Order::Load { page, url }) => assert_eq!((page, url.as_str()), (7, "https://example.org/\nü")),
            other => panic!("{other:?}"),
        }
        assert!(matches!(read::<Order>(&mut from).unwrap(), Some(Order::Quit)));
        assert!(read::<Order>(&mut from).unwrap().is_none());
    }

    #[test]
    fn pictures_survive_the_way() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(unpack(&pack(&bytes)), Some(bytes));
        assert_eq!(unpack("0"), None);
        assert_eq!(unpack("zz"), None);
    }

    #[test]
    fn links_to_other_programs_are_known() {
        for url in ["mailto:a@b.example", "TEL:123", "steam://run/1", "web+app:x"] {
            assert!(is_outside(url), "{url}");
        }
        for url in ["https://a.example/", "JavaScript:alert(1)", "about:blank", "C:/a.txt", "a b:c", "no scheme", ":x", "blob:https://a.example/1"] {
            assert!(!is_outside(url), "{url}");
        }
    }

    #[test]
    fn a_broken_message_is_an_error() {
        assert!(read::<News>(&mut io::Cursor::new(b"{\"Frame\":1}\n".to_vec())).is_err());
    }
}
