use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows_sys::Win32::Security::FreeSid;
use windows_sys::Win32::Security::Isolation::CreateAppContainerProfile;

const FIRST: &str = "<!doctype html><title>First page</title><style>body{margin:0;background:#246}a{position:absolute;left:0;top:0;width:200px;height:100px;background:#fc0}
input{position:absolute;left:0;top:120px;width:300px;height:40px}#blank{left:220px}</style><a href=/second>second</a><a id=blank href=/third target=_blank>third</a><input id=field>
<div style=height:3000px></div>";

const MOUSE: &str = "<!doctype html><title>Mouse</title><style>*{position:absolute;left:0;width:200px;height:80px}#file{top:100px}#full{top:200px;background:#8a6}</style>
<div id=area style=background:#eee></div><input type=file id=file><div id=full></div><select style=left:220px><option>one<option>two</select><input type=color style=left:220px;top:100px>
<script>let log=[];area.onpointerdown=e=>log.push('down'+e.button);area.onpointerup=e=>log.push('up'+e.button);area.onmousemove=e=>{window.held=e.buttons}
full.onclick=()=>full.requestFullscreen()</script>";
const RESTLESS: &str = "<!doctype html><title>Restless</title><style>p{float:left;margin:1px;width:9px;height:9px;border:1px solid #333}</style><script>
document.cookie='rune=HUGINN;max-age=9999';for(let i=0;i<4000;i++)document.write('<p>.</p>');const all=document.getElementsByTagName('p');
let n=0;(function turn(){n++;for(const p of all)p.style.background=n%2?'#fc0':'#246';requestAnimationFrame(turn)})()</script>";
const KEEPER: &str = "<!doctype html><title>Keeper</title><script>document.cookie='rune=MIMISBRUNNR;max-age=9999';localStorage.rune='MIMISBRUNNR';
try{let r=indexedDB.open('MIMISBRUNNR');r.onupgradeneeded=()=>r.result.createObjectStore('MIMISBRUNNR');r.onsuccess=()=>{window.stored='all'}}catch{}</script>";

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut request = [0; 4096];
                let count = stream.read(&mut request).unwrap_or(0);
                let text = String::from_utf8_lossy(&request[..count]).into_owned();
                let body = match text.split(' ').nth(1) {
                    Some("/") => FIRST,
                    Some("/second") => "<!doctype html><title>Second page</title><p>two",
                    Some("/third") => "<!doctype html><title>Third page</title><p>three",
                    Some("/ask") => "<!doctype html><title>Asking</title><script>setTimeout(()=>{document.title=confirm('Sure?')?'yes':'no'},50)</script>",
                    Some("/mouse") => MOUSE,
                    Some("/uninvited") => "<!doctype html><title>Uninvited</title><script>window.open('/third')</script>",
                    Some("/thief") => "<!doctype html><title>Thief</title><script>setTimeout(()=>{location.href='file:///C:/Windows/win.ini'},50)</script>",
                    Some("/keeper") => KEEPER,
                    Some("/runaway") => "<!doctype html><title>Runaway</title><script>onload=()=>setTimeout(()=>{location.href='/hang'},100)</script>",
                    Some("/hang") => {
                        std::thread::sleep(Duration::from_secs(600));
                        return;
                    }
                    Some("/heavy") => "<!doctype html><title>Heavy page</title><img src='/hang'>",
                    Some("/drawing") => {
                        "<!doctype html><title>Nothing drawn</title><canvas id=c></canvas><script>const gl=c.getContext('webgl');\
                         gl.clearColor(1,0,0,1);gl.clear(gl.COLOR_BUFFER_BIT);const p=new Uint8Array(4);\
                         gl.readPixels(0,0,1,1,gl.RGBA,gl.UNSIGNED_BYTE,p);if(p.join()=='255,0,0,255')document.title='Drawn'</script>"
                    }
                    Some("/restless") => RESTLESS,
                    Some("/words") => "<!doctype html><title>Words</title><p>A Rune and another <b>rune</b>.<p style='display:none'>rune</p><p>Runes</p>",
                    Some("/slow") => {
                        std::thread::sleep(Duration::from_secs(2));
                        "<!doctype html><title>Slow page</title>"
                    }
                    _ => "",
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    address
}

const CLOSED: [(&str, &str); 4] = [
    ("HTTP_PROXY", "http://127.0.0.1:9"),
    ("HTTPS_PROXY", "http://127.0.0.1:9"),
    ("NO_PROXY", "localhost,127.0.0.1"),
    ("ODIN_HOSTS", "MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE *.localhost, EXCLUDE 127.0.0.1"),
];

struct Odin {
    child: Child,
    orders: Option<ChildStdin>,
    answers: Receiver<Value>,
}

impl Odin {
    fn start(profile: &Path) -> Self {
        Self::start_with(profile, &[], &[])
    }

    fn start_with(profile: &Path, arguments: &[&str], names: &[(&str, &Path)]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_odin"))
            .envs(CLOSED)
            .envs(names.iter().copied())
            .args(arguments)
            .env("ODIN_TEST", "1")
            .env("ODIN_PROFILE", profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (sender, answers) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line)
                    && sender.send(value).is_err()
                {
                    return;
                }
            }
        });
        Self { orders: child.stdin.take(), child, answers }
    }

    fn ask(&mut self, order: Value) -> Value {
        writeln!(self.orders.as_mut().unwrap(), "{order}").unwrap();
        self.answers.recv_timeout(Duration::from_secs(40)).unwrap_or_else(|_| panic!("no answer to {order}"))
    }

    fn key(&mut self, keys: &str) {
        self.ask(json!({ "do": "key", "keys": keys }));
    }

    fn state(&mut self) -> Value {
        self.ask(json!({ "do": "state" }))
    }

    fn until(&mut self, what: &str, check: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let state = self.state();
            if check(&state) {
                return state;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "{what}: {state:#}");
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn click(&mut self, x: f64, y: f64) {
        let area = self.state()["area"].clone();
        let (left, top) = (area[0].as_f64().unwrap(), area[1].as_f64().unwrap());
        self.ask(json!({ "do": "click", "x": left + x, "y": top + y }));
    }

    fn script(&mut self, code: &str) -> String {
        self.ask(json!({ "do": "script", "code": code }))["value"].as_str().unwrap_or_default().to_owned()
    }

    fn until_script(&mut self, code: &str, expected: &str) {
        let start = Instant::now();
        loop {
            let value = self.script(code);
            if value.contains(expected) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{code} gives {value}, not {expected}");
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn until_page(&mut self, code: &str, expected: &str) {
        let start = Instant::now();
        loop {
            let value = self.ask(json!({ "do": "script", "code": code }))["value"].to_string();
            if value.contains(expected) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{code} gives {value}, not {expected}");
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn quit(mut self) {
        self.ask(json!({ "do": "quit" }));
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "Odin does not close");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Odin {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn shown(state: &Value) -> &Value {
    &state["tabs"][state["active"].as_u64().unwrap() as usize]
}

fn title_is(title: &'static str) -> impl Fn(&Value) -> bool {
    move |state| shown(state)["title"] == title && shown(state)["loading"] == false
}

fn profile(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("odin-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_day_with_odin() {
    let site = serve();
    let folder = profile("day");
    let mut odin = Odin::start(&folder);
    let state = odin.state();
    assert_eq!(shown(&state)["page"], "Start");

    odin.ask(json!({ "do": "open", "text": site.trim_start_matches("http://") }));
    odin.until("the first page opens", title_is("First page"));

    odin.click(50.0, 140.0);
    odin.ask(json!({ "do": "type", "text": "Huginn" }));
    odin.until_script("document.querySelector('#field').value", "Huginn");
    odin.ask(json!({ "do": "compose", "steps": ["ko", "こ"], "text": "渡り鴉" }));
    odin.until_script("document.querySelector('#field').value", "Huginn渡り鴉");

    odin.click(50.0, 50.0);
    odin.until("a link opens", title_is("Second page"));
    odin.key("alt+ArrowLeft");
    odin.until("back works", title_is("First page"));
    odin.key("alt+ArrowRight");
    odin.until("forward works", title_is("Second page"));
    odin.key("alt+ArrowLeft");
    odin.until("back works again", title_is("First page"));

    odin.click(260.0, 50.0);
    let state = odin.until("a new tab opens", title_is("Third page"));
    assert_eq!(state["tabs"].as_array().unwrap().len(), 2);

    odin.key("ctrl+KeyD");
    odin.until("the bookmark is kept", |state| state["bookmarked"] == true);
    odin.key("ctrl+KeyW");
    let state = odin.until("the tab closes", title_is("First page"));
    assert_eq!(state["tabs"].as_array().unwrap().len(), 1);
    odin.key("ctrl+shift+KeyT");
    odin.until("the tab comes back", title_is("Third page"));

    odin.key("ctrl+Equal");
    odin.until("zoom works", |state| shown(state)["zoom"].as_f64().unwrap() > 1.05);

    odin.key("ctrl+KeyT");
    odin.until("a new tab is empty", |state| shown(state)["page"] == "Start" && state["editing"] == true);
    odin.ask(json!({ "do": "type", "text": "Second" }));
    odin.until("history is suggested", |state| state["suggestions"] == 2);
    odin.key("ArrowDown");
    odin.until("the arrow is taken", |_| true);
    odin.key("Enter");
    odin.until("the suggestion opens", title_is("Second page"));

    odin.ask(json!({ "do": "open", "text": format!("{site}/ask") }));
    odin.until("the page asks", |state| state["control"] == true);
    odin.key("Escape");
    odin.until("the question is answered", title_is("no"));

    odin.key("ctrl+KeyH");
    odin.until("history opens", |state| shown(state)["page"] == "History");
    odin.ask(json!({ "do": "set", "settings": { "language": "ja", "appearance": { "own": { "theme": "bone" } } } }));
    odin.until("the language changes", |state| state["language"] == "ja" && shown(state)["title"] == "履歴");
    let state = odin.state();
    let count = state["tabs"].as_array().unwrap().len();
    odin.quit();

    let mut odin = Odin::start(&folder);
    let state = odin.until("the tabs come back", |state| state["tabs"].as_array().unwrap().len() == count);
    assert_eq!(state["language"], "ja");
    assert_eq!(state["tabs"][0]["awake"], false);
    odin.key("ctrl+Digit1");
    odin.until("a kept tab wakes up", title_is("First page"));
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_start_page_can_be_arranged() {
    let site = serve();
    let folder = profile("start");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "resize", "width": 1360, "height": 860 }));
    odin.until("the stars come together", |state| state["mark"]["pictures"].as_u64() > Some(if state["animations"] == true { 20 } else { 0 }) && state["mark"]["arriving"] == false);
    assert_eq!(odin.state()["mark"]["failed"], false);

    let tile = |state: &Value, index: usize| state["tiles"][index].clone();
    let state = odin.state();
    let (from, to) = (tile(&state, 0), tile(&state, 3));
    odin.ask(json!({ "do": "drag", "x": from[0], "y": from[1], "to_x": to[0], "to_y": to[1] }));
    odin.until("a tile is moved", |state| state["dials"] == json!(["Wikipedia", "GitHub", "YouTube", "Reddit", "Twitch", "Steam"]));

    let last = tile(&odin.state(), 6);
    odin.ask(json!({ "do": "click", "x": last[0], "y": last[1] }));
    odin.state();
    odin.ask(json!({ "do": "type", "text": site }));
    odin.key("Enter");
    odin.until("a site is added", |state| state["dials"][6] == "127.0.0.1");
    odin.ask(json!({ "do": "click", "x": last[0], "y": last[1] }));
    odin.until("the added site opens", title_is("First page"));
    odin.until("the pictures of the stars are given back", |state| state["mark"]["size"].is_null());
    odin.quit();

    let mut odin = Odin::start(&folder);
    assert_eq!(odin.state()["dials"][6], "127.0.0.1");
    odin.quit();
}

fn count(state: &Value) -> usize {
    state["tabs"].as_array().unwrap().len()
}

#[test]
fn the_mouse_and_files_reach_the_page() {
    let site = serve();
    let folder = profile("mouse");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "open", "text": format!("{site}/mouse") }));
    odin.until("the page opens", title_is("Mouse"));

    let area = odin.state()["area"].clone();
    let at = |x: f64, y: f64| (area[0].as_f64().unwrap() + x, area[1].as_f64().unwrap() + y);
    let (x, y) = at(50.0, 40.0);
    odin.ask(json!({ "do": "click", "x": x, "y": y, "right": true }));
    odin.until("the menu of the page opens", |state| state["control"] == true && state["pressed"] == 0);
    odin.key("Escape");
    odin.until("the menu closes", |state| state["control"] == false);
    odin.click(60.0, 40.0);
    odin.ask(json!({ "do": "move", "x": x + 20.0, "y": y }));
    odin.until_script("log.join()", "down2,up2,down0,up0");
    odin.until_script("'held '+window.held", "held 0");
    assert!(odin.script("String(screen.width>300&&screen.availHeight>200)").contains("true"));

    let file = folder.join("runes.txt");
    std::fs::write(&file, "ansuz").unwrap();
    odin.ask(json!({ "do": "files", "paths": [file] }));
    odin.click(30.0, 110.0);
    odin.until_script("file.files.length?file.files[0].name:''", "runes.txt");

    odin.click(230.0, 20.0);
    std::thread::sleep(Duration::from_millis(400));
    odin.until("the list of the page opens", |state| state["control"] == true && state["page_focus"] == true);
    odin.key("Escape");
    odin.until("the list closes", |state| state["control"] == false && state["page_focus"] == true);
    odin.click(230.0, 120.0);
    odin.until("the choice of a colour opens", |state| state["control"] == true);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(odin.state()["control"], true);
    odin.key("Escape");
    odin.until("the choice of a colour closes", |state| state["control"] == false);

    odin.click(50.0, 240.0);
    odin.until("the page fills the screen", |state| state["full"] == true);
    odin.key("Escape");
    odin.until("the page leaves the full screen", |state| state["full"] == false);
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn pages_cannot_do_what_nobody_asked_for() {
    let site = serve();
    let folder = profile("rules");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "open", "text": format!("{site}/uninvited") }));
    odin.until("the page opens", title_is("Uninvited"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(count(&odin.state()), 1);

    odin.ask(json!({ "do": "open", "text": format!("{site}/thief") }));
    odin.until("the page opens", title_is("Thief"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(shown(&odin.state())["committed"], format!("{site}/thief"));

    let named = site.replace("http://", "http://raven:secret@");
    odin.ask(json!({ "do": "open", "text": format!("{named}/second") }));
    let state = odin.until("the page opens", title_is("Second page"));
    assert_eq!(state["address"], format!("{site}/second"));

    let file = folder.join("local.html");
    std::fs::write(&file, "<!doctype html><title>Local file</title>").unwrap();
    odin.ask(json!({ "do": "open", "text": file }));
    odin.until("a file of the user opens", title_is("Local file"));

    let second = Command::new(env!("CARGO_BIN_EXE_odin")).arg(format!("{site}/third")).env("ODIN_PROFILE", &folder).status().unwrap();
    assert!(second.success());
    let state = odin.until("the second start hands its address over", title_is("Third page"));
    assert_eq!(count(&state), 2);
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_page_that_never_answers_stops_nobody() {
    let site = serve();
    let folder = profile("slow");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "open", "text": format!("{site}/runaway") }));
    odin.until("the page opens", title_is("Runaway"));
    std::thread::sleep(Duration::from_millis(700));
    odin.ask(json!({ "do": "open", "text": format!("{site}/second") }));
    odin.until("another page opens while the first one hangs", title_is("Second page"));

    odin.ask(json!({ "do": "open", "text": format!("{site}/slow") }));
    std::thread::sleep(Duration::from_millis(400));
    odin.key("Escape");
    let state = odin.state();
    assert_eq!(state["address"], format!("{site}/second"));
    std::thread::sleep(Duration::from_secs(3));
    let state = odin.until("a stopped page does not come back", title_is("Second page"));
    assert_eq!(shown(&state)["committed"], format!("{site}/second"));

    odin.ask(json!({ "do": "open", "text": format!("{site}/heavy") }));
    odin.until("a page shows before all of it is there", |state| shown(state)["title"] == "Heavy page" && shown(state)["loading"] == true);
    odin.key("alt+ArrowLeft");
    odin.until("the way back does not wait for the heavy page", title_is("Second page"));

    odin.ask(json!({ "do": "open", "text": format!("{site}/drawing") }));
    odin.until("a page draws with WebGL", title_is("Drawn"));
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn odin_closes_while_a_page_keeps_drawing() {
    let site = serve();
    for round in 0..4 {
        let folder = profile("closing");
        let mut odin = Odin::start(&folder);
        odin.ask(json!({ "do": "open", "text": format!("{site}/restless") }));
        odin.until("the page opens", title_is("Restless"));
        std::thread::sleep(Duration::from_millis(500));
        odin.quit();
        let cookies = std::fs::read_to_string(folder.join("gungnir").join("cookie_jar.json")).unwrap_or_default();
        assert!(cookies.contains("HUGINN"), "round {round}: the cookies were not kept");
        std::fs::remove_dir_all(folder).unwrap();
    }
}

fn end_the_oldest_page_of(odin: &Odin) -> bool {
    let order = format!(
        "Get-CimInstance Win32_Process -Filter \"ParentProcessId={} and Name='odin.exe'\" | Sort-Object CreationDate | Select-Object -First 1 | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force; 'ended' }}",
        odin.child.id()
    );
    let output = Command::new("powershell").args(["-NoProfile", "-Command", &order]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).contains("ended")
}

#[test]
fn a_dead_page_takes_nothing_else_with_it() {
    let site = serve();
    let folder = profile("dead");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "open", "text": format!("{site}/keeper") }));
    odin.until("the page opens", title_is("Keeper"));
    assert!(end_the_oldest_page_of(&odin));
    odin.until("Odin notices that the page is gone", |state| shown(state)["crashed"].is_string());

    odin.ask(json!({ "do": "open", "text": format!("{site}/second") }));
    odin.until("the tab can be used again", title_is("Second page"));
    odin.quit();
    let cookies = std::fs::read_to_string(folder.join("gungnir").join("cookie_jar.json")).unwrap();
    assert!(cookies.contains("MIMISBRUNNR"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_dead_page_of_the_history_does_not_touch_the_page_in_front() {
    let site = serve();
    let other = site.replace("127.0.0.1", "localhost");
    let folder = profile("history");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "open", "text": format!("{site}/keeper") }));
    odin.until("the first page opens", title_is("Keeper"));
    odin.script("window.kept='first'");
    odin.ask(json!({ "do": "open", "text": format!("{other}/second") }));
    odin.until("the second page opens", title_is("Second page"));
    odin.script("window.kept='second'");

    assert!(end_the_oldest_page_of(&odin));
    std::thread::sleep(Duration::from_secs(1));
    let state = odin.until("the page in front stays", title_is("Second page"));
    assert!(shown(&state)["crashed"].is_null());
    assert!(odin.script("window.kept").contains("second"));

    odin.key("alt+ArrowLeft");
    odin.until("the lost page loads again", title_is("Keeper"));
    odin.until_script("String(window.kept)", "undefined");
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

type Log = Arc<Mutex<Vec<String>>>;

fn serve_cookies() -> (u16, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Log::default();
    let heads = log.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let heads = heads.clone();
            std::thread::spawn(move || {
                let head: Vec<String> = BufReader::new(&stream).lines().map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
                let head = head.join("\n").to_lowercase() + "\n";
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                let for_localhost = head.contains("\nhost: localhost");
                heads.lock().unwrap().push(head);
                let (own, other) = (format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"));
                let rune = if for_localhost { "other" } else { "own" };
                let (status, more, body) = match path.as_str() {
                    "/start" => ("200 OK", format!("Set-Cookie: rune={rune}; Max-Age=9999"), "<!doctype html><title>Start</title>".to_owned()),
                    "/plain" => ("200 OK", "Cache-Control: no-store".to_owned(), "<!doctype html><title>Plain</title>".to_owned()),
                    "/mixed" => (
                        "200 OK",
                        "Cache-Control: no-store".to_owned(),
                        format!(
                            "<!doctype html><title>Mixed</title><img src='{other}/pixel'><img src='/hop'><script>new WebSocket('ws://localhost:{port}/socket');\
                             new WebSocket('ws://127.0.0.1:{port}/own-socket');fetch('{other}/data',{{credentials:'include'}}).catch(()=>0).then(()=>window.done='all')</script>"
                        ),
                    ),
                    "/favicon.ico" => ("404 Not Found", "Cache-Control: no-store".to_owned(), String::new()),
                    "/hop" => ("302 Found", format!("Location: {other}/back"), String::new()),
                    "/away" => ("302 Found", format!("Location: {other}/plain"), String::new()),
                    "/back" => ("302 Found", format!("Location: {own}/last"), String::new()),
                    _ => ("200 OK", "Set-Cookie: spy=eye; Max-Age=9999\r\nCache-Control: no-store".to_owned(), String::new()),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\n{more}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    (port, log)
}

fn asked(log: &Log, path: &str) -> String {
    let start = Instant::now();
    loop {
        if let Some(head) = log.lock().unwrap().iter().rev().find(|head| head.split(' ').nth(1) == Some(path)) {
            return head.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{path} was never asked for");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn other_sites_get_no_cookies_but_the_signal() {
    let (port, log) = serve_cookies();
    let (own, other) = (format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"));
    let folder = profile("cookies");
    let mut odin = Odin::start(&folder);
    for (site, rune) in [(&other, "rune=other"), (&own, "rune=own")] {
        odin.ask(json!({ "do": "open", "text": format!("{site}/start") }));
        odin.until("the cookie is set", title_is("Start"));
        odin.ask(json!({ "do": "open", "text": format!("{site}/plain") }));
        odin.until("the next page opens", title_is("Plain"));
        assert!(asked(&log, "/plain").contains(rune));
        log.lock().unwrap().clear();
    }

    odin.ask(json!({ "do": "open", "text": format!("{own}/mixed") }));
    odin.until_page("window.done", "all");
    for path in ["/pixel", "/data", "/back", "/socket"] {
        let head = asked(&log, path);
        assert!(!head.contains("\ncookie:") && head.contains("\nsec-gpc: 1\n"), "{head}");
    }
    for path in ["/mixed", "/hop", "/last", "/own-socket"] {
        let head = asked(&log, path);
        assert!(head.contains("rune=own") && head.contains("\nsec-gpc: 1\n"), "{head}");
    }
    assert!(!log.lock().unwrap().iter().any(|head| head.starts_with("options")));

    log.lock().unwrap().clear();
    odin.ask(json!({ "do": "open", "text": format!("{other}/start") }));
    odin.until("the other site opens", title_is("Start"));
    let head = asked(&log, "/start");
    assert!(head.contains("rune=other") && !head.contains("spy=eye"), "{head}");

    odin.ask(json!({ "do": "open", "text": format!("{own}/away") }));
    let state = odin.until("the redirect arrives", title_is("Plain"));
    assert!(shown(&state)["url"].as_str().unwrap().starts_with(&other));
    let head = asked(&log, "/plain");
    assert!(head.contains("rune=other") && !head.contains("rune=own"), "{head}");
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_site_without_protection_keeps_the_cookies_of_others() {
    let (port, log) = serve_cookies();
    let (own, other) = (format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"));
    let folder = profile("unprotected");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "set", "settings": { "shield": { "exceptions": ["127.0.0.1"] } } }));
    odin.ask(json!({ "do": "open", "text": format!("{other}/start") }));
    odin.until("the cookie is set", title_is("Start"));
    odin.ask(json!({ "do": "open", "text": format!("{own}/mixed") }));
    odin.until_page("window.done", "all");
    let head = asked(&log, "/pixel");
    assert!(head.contains("rune=other") && !head.contains("sec-gpc"), "{head}");
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

const PROBED: usize = 8;

fn allowed(report: &Path) -> Vec<String> {
    let report: serde_json::Map<String, Value> = serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
    assert_eq!(report.len(), PROBED);
    report.into_iter().filter(|(_, done)| done == true).map(|(name, _)| name).collect()
}

fn containers_of_pages() -> Vec<PathBuf> {
    let packages = Path::new(&std::env::var_os("LOCALAPPDATA").unwrap()).join("Packages");
    let is_page = |path: &PathBuf| path.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase().starts_with("odin.page."));
    std::fs::read_dir(packages).unwrap().flatten().map(|entry| entry.path()).filter(is_page).collect()
}

fn make_container(name: &str) -> i32 {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut identity = std::ptr::null_mut();
    unsafe {
        let result = CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), std::ptr::null(), 0, &mut identity);
        FreeSid(identity);
        result
    }
}

fn forget_containers() {
    assert!(Command::new(env!("CARGO_BIN_EXE_odin")).arg("--forget-containers").status().unwrap().success());
}

#[test]
fn a_container_that_lost_its_folder_is_forgotten() {
    let name = "Odin.Page.4000";
    assert_eq!(make_container(name), 0);
    let folder = Path::new(&std::env::var_os("LOCALAPPDATA").unwrap()).join("Packages/odin.page.4000");
    std::fs::remove_dir_all(&folder).unwrap();
    forget_containers();
    assert_eq!(make_container(name), 0);
    forget_containers();
    assert!(!folder.exists());
}

#[test]
fn a_page_process_reaches_nothing_of_the_user() {
    let site = serve();
    let folder = profile("probe");
    let secret = folder.join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    let targets = json!({ "file": secret, "address": site.trim_start_matches("http://"), "process": std::process::id() }).to_string();
    let targets = Path::new(&targets);

    let free = Command::new(env!("CARGO_BIN_EXE_odin")).arg("--probe").env("ODIN_TEST", "1").env("ODIN_PROBE", targets).env("TMP", &folder).status();
    assert!(free.unwrap().success());
    assert_eq!(allowed(&folder.join("odin-probe.json")).len(), PROBED);

    let mut odin = Odin::start_with(&folder, &[], &[("ODIN_PROBE", targets)]);
    odin.ask(json!({ "do": "open", "text": format!("{site}/second") }));
    odin.until("the page opens", title_is("Second page"));
    let reports: Vec<PathBuf> = containers_of_pages().iter().map(|container| container.join("AC/Temp/odin-probe.json")).filter(|report| report.exists()).collect();
    assert!(!reports.is_empty());
    for report in reports {
        assert_eq!(allowed(&report), Vec::<String>::new());
    }
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

fn databases_in(folder: &Path) -> usize {
    let clusters = std::fs::read_dir(folder.join("gungnir/clientstorage/default_v1/bottles")).into_iter().flatten().flatten();
    clusters.flat_map(|cluster| std::fs::read_dir(cluster.path()).unwrap()).count()
}

fn makes_databases(odin: &mut Odin, folder: &Path, sites: &[&str]) {
    let before = databases_in(folder);
    for site in sites {
        odin.ask(json!({ "do": "open", "text": format!("{site}/keeper") }));
        odin.until("the page opens", title_is("Keeper"));
        odin.until_script("String(window.stored)", "all");
    }
    assert_eq!(databases_in(folder), before + sites.len());
}

#[test]
fn only_the_databases_of_kept_sites_stay() {
    let site = serve();
    let other = site.replace("127.0.0.1", "localhost");
    let folder = profile("databases");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "set", "settings": { "clear_on_exit": { "cookies": true }, "keep_cookies": ["localhost"] } }));
    makes_databases(&mut odin, &folder, &[&site, &other]);
    odin.quit();
    assert_eq!(databases_in(&folder), 1);

    let mut odin = Odin::start(&folder);
    makes_databases(&mut odin, &folder, &[&site]);
    odin.quit();
    assert_eq!(databases_in(&folder), 1);
    std::fs::remove_dir_all(folder).unwrap();
}

fn place(state: &Value, name: &str) -> Value {
    state["features"]["cleaning"]["places"][name].clone()
}

#[test]
fn cleaning_removes_the_databases_of_the_other_sites() {
    let site = serve();
    let other = site.replace("127.0.0.1", "localhost");
    let folder = profile("cleaning");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "resize", "width": 1360, "height": 1000 }));
    odin.ask(json!({ "do": "set", "settings": { "keep_cookies": ["localhost"] } }));
    makes_databases(&mut odin, &folder, &[&site, &other]);
    odin.ask(json!({ "do": "open", "text": "odin://cleaner" }));
    let mut state = odin.until("the space is measured", |state| place(state, "sites").is_array());
    let picks_sites = |state: &Value| state["features"]["cleaning"]["picked"].as_array().is_some_and(|picked| picked.contains(&json!("sites")));
    if !picks_sites(&state) {
        let row = place(&state, "sites");
        odin.ask(json!({ "do": "click", "x": row[0], "y": row[1] }));
        state = odin.until("the data of sites is picked", picks_sites);
    }
    let go = place(&state, "go");
    odin.ask(json!({ "do": "click", "x": go[0], "y": go[1] }));
    let state = odin.until("Odin asks or cleans", |state| state["features"]["cleaning"]["question"].is_string() || state["features"]["cleaning"]["databases"] == true);
    if state["features"]["cleaning"]["question"].is_string() {
        let state = odin.until("the answer can be given", |state| place(state, "yes").is_array());
        let yes = place(&state, "yes");
        odin.ask(json!({ "do": "click", "x": yes[0], "y": yes[1] }));
    }
    odin.until("the databases wait for the end", |state| state["features"]["cleaning"]["databases"] == true);
    assert_eq!(databases_in(&folder), 2);
    odin.quit();
    assert_eq!(databases_in(&folder), 1);
    std::fs::remove_dir_all(folder).unwrap();
}

fn proxy_without_encryption() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let mut request = [0; 4096];
            let count = stream.read(&mut request).unwrap_or(0);
            if !request[..count].starts_with(b"CONNECT old.example:80 ") {
                let _ = write!(stream, "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n");
            let _ = stream.read(&mut request);
            let body = "<!doctype html><title>Plain page</title>";
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    address
}

#[test]
fn a_site_loses_its_encryption_only_when_the_user_says_so() {
    let proxy = proxy_without_encryption();
    let folder = profile("plain");
    let mut odin = Odin::start_with(&folder, &[], &[("HTTP_PROXY", Path::new(&proxy)), ("HTTPS_PROXY", Path::new(&proxy))]);
    let failed = |address: &'static str| move |state: &Value| shown(state)["crashed"].is_string() && shown(state)["url"] == address;
    let upgraded = |state: &Value| state["features"]["shield"]["upgraded"] == true;

    for _ in 0..12 {
        odin.ask(json!({ "do": "open", "text": "http://old.example/a" }));
    }
    let state = odin.until("the encrypted address does not open", failed("https://old.example/a"));
    assert!(upgraded(&state));

    odin.ask(json!({ "do": "open", "text": "https://old.example/b" }));
    let state = odin.until("the other page does not open", failed("https://old.example/b"));
    assert!(!upgraded(&state), "the user asked for encryption");

    odin.ask(json!({ "do": "open", "text": "http://old.example/a" }));
    let state = odin.until("the way without encryption is offered", |state| failed("https://old.example/a")(state) && upgraded(state));
    let plain = state["features"]["shield"]["plain"].clone();
    odin.ask(json!({ "do": "click", "x": plain[0], "y": plain[1] }));
    let state = odin.until("the user opens the site without encryption", title_is("Plain page"));
    assert_eq!(state["address"], "http://old.example/a");
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_question_names_the_page_that_asks() {
    let site = serve();
    let other = site.replace("127.0.0.1", "localhost");
    let folder = profile("speaker");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "resize", "width": 1360, "height": 860 }));
    odin.ask(json!({ "do": "set", "settings": { "panels": [{ "id": "own", "name": "Runes", "url": format!("{other}/ask"), "icon": null }] } }));
    odin.ask(json!({ "do": "open", "text": site }));
    odin.until("the page opens", title_is("First page"));
    odin.ask(json!({ "do": "click", "x": 25, "y": 187 }));
    let state = odin.until("the page in the panel asks", |state| state["control"] == true);
    assert_eq!(state["active"], 0);
    assert!(state["features"]["asks"]["speaker"].as_str().unwrap().starts_with("localhost"));
    odin.key("Escape");
    odin.until("the question is answered", |state| state["tabs"][1]["title"] == "no");
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn files_are_opened_by_a_program_of_their_own() {
    let folder = profile("outside");
    let open = |file: &Path| Command::new(env!("CARGO_BIN_EXE_odin")).arg("--open-file").arg(file).status().unwrap().code();
    assert_eq!(open(&folder.join("no.cmd")), Some(2));
    let script = folder.join("two words.cmd");
    std::fs::write(&script, "@echo opened> \"%~dp0done.txt\"\r\n").unwrap();
    assert_eq!(open(&script), Some(0));
    let start = Instant::now();
    while !std::fs::read_to_string(folder.join("done.txt")).is_ok_and(|text| text.starts_with("opened")) {
        assert!(start.elapsed() < Duration::from_secs(20), "the file was not opened");
        std::thread::sleep(Duration::from_millis(60));
    }
    std::thread::sleep(Duration::from_millis(500));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_a_killed_private_window_leaves_is_swept() {
    let site = serve();
    let folder = profile("swept");
    let temp = folder.join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let mut odin = Odin::start_with(&folder, &["--private"], &[("TEMP", &temp), ("TMP", &temp)]);
    odin.ask(json!({ "do": "open", "text": format!("{site}/keeper") }));
    odin.until("the page opens", title_is("Keeper"));
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 1);
    drop(odin);
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 1);

    let swept = Command::new(env!("CARGO_BIN_EXE_odin")).arg("--sweep").env("TEMP", &temp).env("TMP", &temp).status().unwrap();
    assert!(swept.success());
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 0);
    std::fs::remove_dir_all(folder).unwrap();
}

fn files_with(folder: &Path, word: &str, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_with(&path, word, found);
        } else if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(word.len()).any(|part| part == word.as_bytes())) {
            found.push(path);
        }
    }
}

#[test]
fn a_private_window_leaves_nothing_behind() {
    let site = serve();
    let folder = profile("private");
    let temp = folder.join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let mut odin = Odin::start_with(&folder, &["--private"], &[("TEMP", &temp), ("TMP", &temp)]);
    odin.ask(json!({ "do": "open", "text": format!("{site}/keeper") }));
    odin.until("the page opens", title_is("Keeper"));
    assert!(odin.script("document.cookie+localStorage.rune").contains("MIMISBRUNNR"));
    odin.quit();
    let mut found = Vec::new();
    files_with(&folder, "MIMISBRUNNR", &mut found);
    files_with(&folder, site.trim_start_matches("http://"), &mut found);
    assert!(found.is_empty(), "{found:?}");
    let left: Vec<_> = std::fs::read_dir(&temp).unwrap().flatten().map(|entry| entry.path()).collect();
    assert!(left.is_empty(), "{left:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

fn on_chromium(title: &'static str) -> impl Fn(&Value) -> bool {
    move |state| shown(state)["engine"] == "chromium" && state["picture"] == true && title_is(title)(state)
}

fn end_chromium_of(odin: &Odin) {
    let filter = format!("ParentProcessId={} AND Name='odin-fallback.exe'", odin.child.id());
    let order = format!("Get-CimInstance Win32_Process -Filter \"{filter}\" | ForEach-Object {{ Stop-Process -Force -Id $_.ProcessId }}");
    assert!(Command::new("powershell").args(["-NoProfile", "-Command", &order]).status().unwrap().success());
}

#[test]
fn chromium_shows_the_sites_it_was_chosen_for() {
    let site = serve();
    let other = site.replace("127.0.0.1", "localhost");
    let folder = profile("chromium");
    let mut odin = Odin::start_with(&folder, &[], &[("ODIN_FALLBACK_REST", Path::new("1"))]);
    odin.ask(json!({ "do": "set", "settings": { "engines": { "localhost": "chromium" } } }));
    odin.ask(json!({ "do": "open", "text": site }));
    let state = odin.until("Gungnir opens a page", title_is("First page"));
    assert_eq!(shown(&state)["engine"], "gungnir");
    assert_eq!(state["chromium"], false);

    odin.ask(json!({ "do": "open", "text": format!("{other}/mouse") }));
    odin.until("Chromium opens a page", on_chromium("Mouse"));
    std::thread::sleep(Duration::from_millis(1200));
    let area = odin.state()["area"].clone();
    let (x, y) = (area[0].as_f64().unwrap() + 50.0, area[1].as_f64().unwrap() + 40.0);
    odin.ask(json!({ "do": "click", "x": x, "y": y, "right": true }));
    odin.until("the menu opens", |state| state["control"] == true);
    odin.key("Escape");
    odin.until("the menu closes", |state| state["control"] == false);
    odin.click(60.0, 40.0);
    odin.until_page("log.join()", "down0,up0");
    let file = folder.join("runes.txt");
    std::fs::write(&file, "ansuz").unwrap();
    odin.ask(json!({ "do": "files", "paths": [file] }));
    odin.click(30.0, 110.0);
    odin.until_page("file.files.length?file.files[0].name:''", "runes.txt");
    odin.click(50.0, 240.0);
    odin.until("the page fills the screen", |state| state["full"] == true);
    odin.key("Escape");
    odin.until("the page leaves the full screen", |state| state["full"] == false);

    odin.key("alt+ArrowLeft");
    let state = odin.until("back crosses the engines", title_is("First page"));
    assert_eq!(shown(&state)["engine"], "gungnir");
    odin.until("Chromium rests", |state| state["chromium"] == false);
    odin.key("alt+ArrowRight");
    odin.until("forward crosses the engines", on_chromium("Mouse"));

    odin.ask(json!({ "do": "open", "text": format!("{other}/ask") }));
    odin.until("the page asks", |state| state["control"] == true);
    odin.key("Escape");
    odin.until("the question is answered", title_is("no"));

    end_chromium_of(&odin);
    odin.until("the end of Chromium is told", |state| shown(state)["crashed"] == "Chromium stopped");
    odin.ask(json!({ "do": "open", "text": format!("{other}/second") }));
    odin.until("Chromium starts again", on_chromium("Second page"));
    odin.ask(json!({ "do": "open", "text": "http://localhost:1/" }));
    odin.until("a site that is not there is explained", |state| shown(state)["crashed"].as_str().is_some_and(|text| text.contains("ERR_")));
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_missing_chromium_is_explained() {
    let site = serve();
    let folder = profile("missing");
    let mut odin = Odin::start_with(&folder, &[], &[("ODIN_FALLBACK", Path::new("C:/nowhere/odin-fallback.exe"))]);
    odin.ask(json!({ "do": "set", "settings": { "engines": { "localhost": "chromium" } } }));
    odin.ask(json!({ "do": "open", "text": format!("{}/second", site.replace("127.0.0.1", "localhost")) }));
    odin.until("the missing part is told", |state| shown(state)["crashed"].as_str().is_some_and(|text| text.contains("no Chromium")));
    odin.ask(json!({ "do": "open", "text": format!("{site}/second") }));
    odin.until("other sites work", title_is("Second page"));
    odin.quit();
}

#[test]
fn workspaces_and_panels_stand_beside_the_page() {
    let site = serve();
    let folder = profile("beside");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "resize", "width": 1360, "height": 860 }));
    odin.ask(json!({ "do": "set", "settings": { "panels": [{ "id": "own", "name": "Runes", "url": format!("{site}/second"), "icon": null }] } }));
    odin.ask(json!({ "do": "open", "text": site }));
    odin.until("the page opens", title_is("First page"));

    odin.ask(json!({ "do": "click", "x": 25, "y": 187 }));
    let state = odin.until("the panel shows its site", |state| {
        state["panel"].is_string() && state["tabs"][1]["title"] == "Second page" && state["tabs"][1]["loading"] == false
    });
    assert_eq!(state["tabs"][1]["aside"], true);
    assert_eq!(state["active"], 0);
    assert!(state["aside_area"][2].as_f64() < state["area"][0].as_f64());
    odin.ask(json!({ "do": "click", "x": 25, "y": 187 }));
    let state = odin.until("the panel closes", |state| state["panel"].is_null());
    assert_eq!(count(&state), 2);

    odin.ask(json!({ "do": "run", "command": "pinTab" }));
    let state = odin.until("the tab is pinned", |state| shown(state)["pinned"] == true);
    assert_eq!(state["active"], 0);
    odin.ask(json!({ "do": "run", "command": "nextWorkspace" }));
    let state = odin.until("the other workspace opens", |state| state["workspace"] == 2);
    assert_eq!(shown(&state)["workspace"], 2);
    odin.ask(json!({ "do": "run", "command": "closeTab" }));
    let state = odin.state();
    assert_eq!(shown(&state)["workspace"], 2, "the last tab of a workspace is followed by a new one: {state}");
    odin.ask(json!({ "do": "run", "command": "previousWorkspace" }));
    odin.until("the first workspace comes back", |state| state["workspace"] == 1 && shown(state)["pinned"] == true);
    odin.quit();

    let mut odin = Odin::start(&folder);
    let state = odin.state();
    assert_eq!(state["workspace"], 1);
    assert_eq!(state["tabs"].as_array().unwrap().iter().filter(|tab| tab["pinned"] == true).count(), 1);
    assert!(state["tabs"].as_array().unwrap().iter().all(|tab| tab["aside"] == false));
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn words_are_found_in_a_page() {
    let site = serve();
    let folder = profile("find");
    let mut odin = Odin::start(&folder);
    odin.ask(json!({ "do": "open", "text": format!("{site}/words") }));
    odin.until("the page opens", title_is("Words"));
    odin.key("ctrl+KeyF");
    odin.until("the search opens", |state| state["find"]["open"] == true);
    odin.ask(json!({ "do": "type", "text": "rune" }));
    odin.until("the words are counted", |state| state["find"]["total"] == 3 && state["find"]["current"] == 1);
    odin.key("Enter");
    odin.until("the next one is chosen", |state| state["find"]["current"] == 2);
    odin.key("Escape");
    odin.until("the search closes", |state| state["find"]["open"] == false && state["page_focus"] == true);
    odin.quit();
    std::fs::remove_dir_all(folder).unwrap();
}
