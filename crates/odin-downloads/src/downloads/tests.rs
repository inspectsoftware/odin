use std::io::Write;
use std::net::TcpStream;
use std::sync::mpsc::{Receiver, channel};

use super::*;
use crate::record::Action;
use crate::testing::{Asked, Folder, Server, send};

const PATIENCE: Duration = Duration::from_secs(20);

struct Desk {
    downloads: Downloads,
    events: Mutex<Receiver<Event>>,
    folder: Folder,
    profile: Folder,
}

fn open(profile: &Path) -> (Downloads, Mutex<Receiver<Event>>) {
    let (sender, events) = channel();
    let sender = Mutex::new(sender);
    let downloads = Downloads::open(Some(profile), move |event| {
        let _ = sender.lock().unwrap().send(event);
    });
    (downloads, Mutex::new(events))
}

impl Desk {
    fn new(name: &str) -> Self {
        let profile = Folder::new(&format!("{name}-profile"));
        let (downloads, events) = open(&profile);
        Self { downloads, events, folder: Folder::new(name), profile }
    }

    fn reopen(&mut self) {
        self.downloads.close();
        (self.downloads, self.events) = open(&self.profile);
    }

    fn request(&self, url: Url) -> Request {
        Request { url, headers: Vec::new(), name: None, mime: None, place: Place::Folder(self.folder.to_path_buf()), private: false, only: Only::Any }
    }

    fn start(&self, url: Url) -> Id {
        self.downloads.start(self.request(url)).unwrap()
    }

    fn wait<T>(&self, pick: impl Fn(Event) -> Option<T>) -> T {
        let events = self.events.lock().unwrap();
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if let Some(found) = pick(events.recv_timeout(left).expect("the event comes")) {
                return found;
            }
        }
    }

    fn ended(&self, id: &Id) -> Record {
        self.wait(|event| matches!(event, Event::Ended { id: ended, .. } if ended == *id).then_some(()));
        self.record(id)
    }

    fn received(&self, id: &Id, least: u64) {
        let end = Instant::now() + PATIENCE;
        while self.record(id).received < least {
            assert!(Instant::now() < end, "the data comes");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn record(&self, id: &Id) -> Record {
        self.downloads.get(id).unwrap()
    }

    fn saved(&self) -> String {
        fs::read_to_string(self.profile.join(FILE)).unwrap_or_default()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.downloads.close();
    }
}

fn data(length: usize) -> Vec<u8> {
    (0..length).map(|at| (at * 31 % 251) as u8).collect()
}

fn piece(asked: &Asked, stream: &mut TcpStream, whole: &[u8], end: usize) {
    let from = asked.from().unwrap_or(0);
    let head = match asked.from() {
        Some(from) => format!("206 Partial Content\r\nETag: \"1\"\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}", whole.len() - 1, whole.len(), whole.len() - from),
        None => format!("200 OK\r\nETag: \"1\"\r\nContent-Length: {}", whole.len()),
    };
    send(stream, &head, &whole[from..end.max(from)]);
}

fn stall(stream: &mut TcpStream) {
    let _ = stream.set_read_timeout(Some(PATIENCE));
    let _ = std::io::copy(stream, &mut std::io::sink());
}

#[test]
fn a_file_arrives_with_its_name_mark_and_place_in_the_list() {
    let desk = Desk::new("whole");
    let server = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Disposition: attachment; filename=\"..\\\\raven.txt\"\r\nContent-Length: 5", b"caw 1"));
    let mut request = desk.request(server.url("/get?id=1"));
    request.headers = vec![("Cookie".into(), "a=b".into()), ("User-Agent".into(), "Odin".into()), ("Referer".into(), "https://a.example/page".into())];
    let id = desk.downloads.start(request.clone()).unwrap();
    let record = desk.ended(&id);
    assert_eq!((record.state, record.name.as_str(), record.received, record.total), (State::Completed, "raven.txt", 5, 5));
    assert_eq!(fs::read(&record.file).unwrap(), b"caw 1");
    let mark = fs::read_to_string(format!("{}:Zone.Identifier", record.file.display())).unwrap();
    assert!(mark.contains("ReferrerUrl=https://a.example/page") && mark.contains("/get?id=1"));
    let asked = &server.asked()[0];
    assert_eq!((asked.header("cookie"), asked.header("user-agent"), asked.header("accept-encoding")), (Some("a=b"), Some("Odin"), Some("identity")));

    let second = desk.ended(&desk.downloads.start(request).unwrap());
    assert_eq!(second.name, "raven (1).txt");
    assert_eq!(desk.folder.names(), ["raven (1).txt", "raven.txt"]);
    assert_eq!(desk.downloads.list(false).iter().map(|record| record.name.as_str()).collect::<Vec<_>>(), ["raven (1).txt", "raven.txt"]);
    assert_eq!(desk.downloads.untouched().len(), 2);
    fs::write(&record.file, "changed").unwrap();
    assert_eq!(desk.downloads.untouched().len(), 1);
    assert!(!desk.saved().contains("a=b"));
}

#[test]
fn a_broken_connection_goes_on_where_it_stopped() {
    let desk = Desk::new("resume");
    let whole = data(300_000);
    let body = whole.clone();
    let server = Server::new(move |asked, number, stream| piece(asked, stream, &body, (number * 120_000).min(body.len())));
    let record = desk.ended(&desk.start(server.url("/a.bin")));
    assert_eq!(record.state, State::Completed);
    assert!(fs::read(&record.file).unwrap() == whole);
    let asked = server.asked();
    assert!(asked.len() >= 3);
    assert_eq!(asked[1].header("if-range"), Some("\"1\""));
    assert!(asked[1].from().unwrap() > 0);
}

#[test]
fn another_version_or_a_wrong_piece_starts_from_the_beginning() {
    let desk = Desk::new("changed");
    let server = Server::new(|asked, number, stream| match (asked.path.as_str(), number) {
        (_, 1) => send(stream, "200 OK\r\nLast-Modified: Mon, 01 Jan 2024 00:00:00 GMT\r\nContent-Length: 9", b"old"),
        _ => send(stream, "200 OK\r\nContent-Length: 3", b"new"),
    });
    let record = desk.ended(&desk.start(server.url("/a.bin")));
    assert_eq!(fs::read(&record.file).unwrap(), b"new");
    assert_eq!(server.asked()[1].header("if-range"), Some("Mon, 01 Jan 2024 00:00:00 GMT"));

    for lie in ["Content-Range: bytes 0-8/9", "Content-Range: bytes 3-8/99", "Content-Range: bytes 3-8/9\r\nETag: \"2\"", "X: y"] {
        let server = Server::new(move |asked, number, stream| match (number, asked.from()) {
            (1, _) => send(stream, "200 OK\r\nETag: \"1\"\r\nContent-Length: 9", b"old"),
            (_, Some(_)) => send(stream, &format!("206 Partial Content\r\n{lie}\r\nContent-Length: 6"), b"lie---"),
            _ => send(stream, "200 OK\r\nETag: \"2\"\r\nContent-Length: 4", b"true"),
        });
        let record = desk.ended(&desk.start(server.url("/b.bin")));
        assert_eq!(fs::read(&record.file).unwrap(), b"true", "{lie}");
    }
}

#[test]
fn a_server_that_lies_about_the_length_gives_no_finished_file() {
    let desk = Desk::new("lie");
    let server = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Length: 5000", b"short"));
    let record = desk.ended(&desk.start(server.url("/a.bin")));
    assert_eq!((record.state, record.failure), (State::Interrupted, Some(Failure::Network)));
    assert_eq!(server.asked().len(), 1);
    assert_eq!(desk.folder.names(), ["a.bin.part"]);
    assert_eq!(record.actions(), [Action::Retry, Action::Remove]);
    desk.downloads.forget(std::slice::from_ref(&record.id));
    assert!(desk.folder.names().is_empty());

    let endless = Server::new(|_, _, stream| send(stream, "200 OK\r\nETag: \"1\"\r\nContent-Length: 5000", b"short"));
    let record = desk.ended(&desk.start(endless.url("/a.bin")));
    assert_eq!(record.state, State::Interrupted);
    assert_eq!(endless.asked().len(), 4);

    let longer = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Length: 2", b"longer"));
    let record = desk.ended(&desk.start(longer.url("/c.bin")));
    assert_eq!(fs::read(&record.file).unwrap(), b"lo");
}

#[test]
fn a_length_that_is_not_told_is_fine() {
    let desk = Desk::new("chunks");
    let server = Server::new(|asked, _, stream| match asked.path.as_str() {
        "/chunks" => send(stream, "200 OK\r\nTransfer-Encoding: chunked", b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"),
        "/cut" => send(stream, "200 OK\r\nTransfer-Encoding: chunked", b"3\r\nabc\r\n9\r\nde"),
        _ => send(stream, "200 OK", b"abcde"),
    });
    for path in ["/chunks", "/open"] {
        let record = desk.ended(&desk.start(server.url(path)));
        assert_eq!((record.state, record.received, record.total), (State::Completed, 5, 0));
    }
    assert_eq!(desk.ended(&desk.start(server.url("/cut"))).state, State::Interrupted);
}

#[test]
fn redirects_are_followed_without_giving_secrets_away() {
    let desk = Desk::new("redirect");
    let target = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Length: 2", b"ok"));
    let away = target.url("/deep/end.txt").as_str().replace("127.0.0.1", "localhost");
    let server = Server::new(move |asked, _, stream| {
        let to = match asked.path.as_str() {
            "/start" => "next",
            "/next" => away.as_str(),
            "/file" => "file:///C:/Windows/win.ini",
            _ => "/loop",
        };
        send(stream, &format!("302 Found\r\nLocation: {to}\r\nContent-Length: 0"), b"");
    });
    let mut request = desk.request(server.url("/start"));
    request.headers = vec![("Cookie".into(), "a=b".into()), ("Referer".into(), "http://a.example/secret".into())];
    let record = desk.ended(&desk.downloads.start(request).unwrap());
    assert_eq!((record.state, record.name.as_str()), (State::Completed, "end.txt"));
    assert_eq!(server.asked()[1].header("cookie"), Some("a=b"));
    let last = &target.asked()[0];
    assert_eq!((last.header("cookie"), last.header("referer")), (None, Some("http://a.example/")));
    for path in ["/file", "/loop"] {
        let record = desk.ended(&desk.start(server.url(path)));
        assert_eq!((record.state, record.failure), (State::Interrupted, Some(Failure::Server)));
    }
}

#[test]
fn failures_are_told_apart_and_leave_no_files() {
    let desk = Desk::new("failures");
    let server = Server::new(|asked, _, stream| match asked.path.as_str() {
        "/missing" => send(stream, "404 Not Found\r\nContent-Length: 1", b"x"),
        "/broken" => send(stream, "500 Oops\r\nContent-Length: 1", b"x"),
        "/empty" => send(stream, "204 No Content", b""),
        "/unasked" => send(stream, "206 Partial Content\r\nContent-Range: bytes 5-5/9\r\nContent-Length: 1", b"x"),
        "/noise" => {
            let _ = stream.write_all(b"\x16\x03\0\0\r\n\r\nnonsense");
        }
        _ => {}
    });
    let failure = |url: Url| desk.ended(&desk.start(url)).failure.unwrap();
    assert_eq!(failure(server.url("/missing")), Failure::Missing);
    for path in ["/broken", "/empty", "/unasked", "/noise"] {
        assert_eq!(failure(server.url(path)), Failure::Server, "{path}");
    }
    assert_eq!(failure(server.url("/hangup")), Failure::Network);
    let plain = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let secured = Url::parse(&format!("https://{}/", plain.local_addr().unwrap())).unwrap();
    thread::spawn(move || {
        let (mut stream, _) = plain.accept().unwrap();
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx");
        stall(&mut stream);
    });
    assert_eq!(failure(secured), Failure::Unsafe);
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    assert_eq!(failure(Url::parse(&format!("http://{closed}/")).unwrap()), Failure::Network);
    assert!(desk.folder.names().is_empty());

    fs::write(desk.folder.join("file"), "x").unwrap();
    let mut request = desk.request(server.url("/ok"));
    request.place = Place::Folder(desk.folder.join("file"));
    let good = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Length: 1", b"x"));
    request.url = good.url("/ok");
    assert_eq!(desk.ended(&desk.downloads.start(request).unwrap()).failure, Some(Failure::Disk));
    for address in ["file:///C:/a", "data:,x", "odin://start/", "javascript:1"] {
        assert_eq!(desk.downloads.start(desk.request(Url::parse(address).unwrap())), None);
    }
}

#[test]
fn a_paused_download_waits_and_goes_on() {
    let desk = Desk::new("pause");
    let whole = data(40_000_000);
    let body = whole.clone();
    let server = Server::new(move |asked, _, stream| piece(asked, stream, &body, body.len()));
    let id = desk.start(server.url("/a.bin"));
    desk.downloads.pause(&id);
    thread::sleep(Duration::from_millis(100));
    let before = desk.record(&id);
    thread::sleep(Duration::from_millis(300));
    let after = desk.record(&id);
    assert_eq!((after.state, after.received, after.speed), (State::Paused, before.received, 0));
    assert_eq!(after.actions(), [Action::Resume, Action::Cancel]);
    assert_eq!(desk.downloads.summary().active, 1);
    desk.downloads.resume(&id);
    let record = desk.ended(&id);
    assert_eq!(record.state, State::Completed);
    assert!(fs::read(&record.file).unwrap() == whole);
    assert_eq!(desk.downloads.summary(), Summary::default());
}

#[test]
fn a_silent_server_can_be_cancelled_at_once_and_tried_again() {
    let desk = Desk::new("cancel");
    let server = Server::new(|_, number, stream| {
        if number == 1 {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nETag: \"1\"\r\nContent-Length: 9\r\n\r\nabc");
            stall(stream);
        } else {
            send(stream, "200 OK\r\nContent-Length: 9", b"abcdefghi");
        }
    });
    let id = desk.start(server.url("/a.bin"));
    desk.wait(|_| desk.folder.join("a.bin.part").exists().then_some(()));
    let start = Instant::now();
    desk.downloads.cancel(&id);
    assert_eq!(desk.ended(&id).state, State::Cancelled);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(desk.folder.names().is_empty());
    desk.downloads.cancel(&id);
    desk.downloads.pause(&id);
    desk.downloads.retry(&id, None);
    let record = desk.ended(&id);
    assert_eq!((record.state, record.name.as_str()), (State::Completed, "a.bin"));
    assert_eq!(server.asked()[1].from(), None);
}

#[test]
fn a_program_waits_for_consent_even_after_a_restart() {
    let mut desk = Desk::new("danger");
    let server = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Disposition: attachment; filename=\"photo\u{202E}gpj.exe\"\r\nContent-Length: 2", b"MZ"));
    let first = desk.ended(&desk.start(server.url("/a.jpg")));
    assert_eq!((first.state, first.dangerous, first.name.as_str()), (State::Unconfirmed, true, "photogpj.exe"));
    assert_eq!(first.actions(), [Action::Confirm, Action::Cancel]);
    let second = desk.ended(&desk.start(server.url("/a.jpg")));
    assert_eq!(desk.folder.names(), ["photogpj (1).exe.part", "photogpj.exe.part"]);
    desk.downloads.cancel(&second.id);
    assert_eq!(desk.folder.names(), ["photogpj.exe.part"]);
    desk.reopen();
    assert_eq!(desk.record(&first.id).state, State::Unconfirmed);
    desk.downloads.confirm(&first.id);
    assert_eq!(desk.ended(&first.id).state, State::Completed);
    assert_eq!(desk.folder.names(), ["photogpj.exe"]);

    let third = desk.ended(&desk.start(server.url("/a.jpg")));
    fs::remove_file(desk.folder.join("photogpj (1).exe.part")).unwrap();
    fs::write(desk.folder.join("photogpj (1).exe.part"), "swapped").unwrap();
    desk.downloads.confirm(&third.id);
    assert_eq!(desk.ended(&third.id).failure, Some(Failure::Disk));
    desk.downloads.retry(&third.id, None);
    assert_eq!(desk.ended(&third.id).state, State::Unconfirmed);
    desk.downloads.clear();
    assert_eq!(desk.folder.names(), ["photogpj (1).exe.part", "photogpj.exe"]);
}

#[test]
fn a_download_cut_off_by_the_end_of_odin_can_go_on_later() {
    let mut desk = Desk::new("restart");
    let whole = data(500_000);
    let body = whole.clone();
    let server = Server::new(move |asked, number, stream| {
        if number == 1 {
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nETag: \"1\"\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes());
            for piece in body[..200_000].chunks(10_000) {
                let _ = stream.write_all(piece);
                thread::sleep(Duration::from_millis(30));
            }
            stall(stream);
        } else {
            piece(asked, stream, &body, body.len());
        }
    });
    let mut request = desk.request(server.url("/a.bin"));
    request.headers = vec![("Cookie".into(), "secret".into())];
    let id = desk.downloads.start(request).unwrap();
    desk.received(&id, 100_000);
    desk.reopen();
    assert!(!desk.saved().contains("secret"));
    let record = desk.record(&id);
    assert_eq!(record.state, State::Interrupted);
    desk.downloads.retry(&id, Some(vec![("Cookie".into(), "fresh".into())]));
    let ended = desk.ended(&id);
    assert_eq!((ended.state, ended.name.as_str()), (State::Completed, "a.bin"));
    assert!(fs::read(&ended.file).unwrap() == whole);
    let asked = &server.asked()[1];
    assert_eq!((asked.from(), asked.header("cookie")), (Some(record.received as usize), Some("fresh")));
    assert_eq!(desk.folder.names(), ["a.bin"]);
}

#[test]
fn private_downloads_leave_no_trace_in_the_profile() {
    let desk = Desk::new("private");
    let server = Server::new(|asked, _, stream| {
        if asked.path == "/slow" {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc");
            stall(stream);
        } else {
            send(stream, "200 OK\r\nContent-Length: 2", b"ok");
        }
    });
    let private = |path| Request { private: true, ..desk.request(server.url(path)) };
    let done = desk.ended(&desk.downloads.start(private("/hidden.txt")).unwrap());
    desk.ended(&desk.start(server.url("/open.txt")));
    let mark = fs::read_to_string(format!("{}:Zone.Identifier", done.file.display())).unwrap();
    assert!(mark.contains("ZoneId=3") && !mark.contains("127.0.0.1"));
    desk.downloads.start(private("/slow")).unwrap();
    desk.wait(|_| desk.folder.join("slow.part").exists().then_some(()));
    assert_eq!((desk.downloads.list(true).len(), desk.downloads.list(false).len()), (2, 1));
    assert!(desk.saved().contains("open.txt") && !desk.saved().contains("hidden") && !desk.saved().contains("slow"));
    desk.downloads.end_private();
    assert!(desk.downloads.list(true).is_empty());
    assert_eq!(desk.folder.names(), ["hidden.txt", "open.txt"]);
}

#[test]
fn the_user_can_choose_the_place_or_change_their_mind() {
    let desk = Desk::new("choose");
    let server = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Length: 3", b"new"));
    let ask = || Request { place: Place::Ask(desk.folder.to_path_buf()), ..desk.request(server.url("/a.txt")) };
    let chosen = desk.folder.join("mine.txt");
    fs::write(&chosen, "old").unwrap();
    let id = desk.downloads.start(ask()).unwrap();
    let suggested = desk.wait(|event| match event {
        Event::Choose { name, .. } => Some(name),
        _ => None,
    });
    assert_eq!(suggested, "a.txt");
    desk.downloads.choose(&id, Some(chosen.clone()));
    assert_eq!(desk.ended(&id).file, chosen);
    assert_eq!(fs::read_to_string(&chosen).unwrap(), "new");
    let id = desk.downloads.start(ask()).unwrap();
    desk.wait(|event| matches!(event, Event::Choose { .. }).then_some(()));
    desk.downloads.choose(&id, None);
    assert!(desk.downloads.get(&id).is_none());
    assert_eq!(desk.folder.names(), ["mine.txt"]);
}

#[test]
fn data_of_a_page_becomes_a_file() {
    let desk = Desk::new("bytes");
    let url = Url::parse(&format!("data:text/csv;base64,{}", "QUJD".repeat(5_000))).unwrap();
    let request = Request { mime: Some("text/csv".into()), name: Some("table".into()), ..desk.request(url) };
    let record = desk.ended(&desk.downloads.save(request, b"a;b".to_vec()));
    assert_eq!((record.state, record.name.as_str(), record.url.as_str()), (State::Completed, "table.csv", "data:text/csv;base64"));
    assert_eq!(fs::read(&record.file).unwrap(), b"a;b");
    let program = Request { name: Some("a.exe".into()), ..desk.request(Url::parse("blob:https://a.example/1").unwrap()) };
    let record = desk.ended(&desk.downloads.save(program, b"MZ".to_vec()));
    assert_eq!(record.state, State::Unconfirmed);
    desk.downloads.cancel(&record.id);
    assert_eq!(desk.record(&record.id).actions(), [Action::Remove]);
    desk.downloads.retry(&record.id, None);
    assert_eq!(desk.record(&record.id).state, State::Cancelled);
}

#[test]
fn the_other_engine_reports_its_downloads() {
    let desk = Desk::new("foreign");
    let request = |name: &str| Request { name: Some(name.into()), ..desk.request(Url::parse("https://a.example/x").unwrap()) };
    let news = |received, state| Report { received, total: 4, speed: 7, state };
    let part = desk.downloads.accept(1, request("film.mp4")).unwrap();
    assert_eq!(part, desk.folder.join("film.mp4.part"));
    assert_eq!(desk.downloads.accept(2, request("film.mp4")).unwrap(), desk.folder.join("film (1).mp4.part"));
    fs::write(&part, "film").unwrap();
    desk.downloads.report(1, news(2, ForeignState::Running));
    let list = desk.downloads.list(false);
    let (other, film) = (&list[0], &list[1]);
    assert_eq!((film.received, film.speed, film.progress()), (2, 7, Some(0.5)));
    desk.downloads.pause(&film.id);
    let order = |event| match event {
        Event::Foreign { key, order } => Some((key, order)),
        _ => None,
    };
    assert_eq!(desk.wait(order), (1, Order::Pause));
    desk.downloads.report(1, news(2, ForeignState::Paused));
    assert_eq!(desk.record(&film.id).state, State::Paused);
    desk.downloads.report(1, news(4, ForeignState::Completed));
    desk.downloads.report(1, news(4, ForeignState::Completed));
    let done = desk.ended(&film.id);
    assert_eq!((done.state, done.name.as_str()), (State::Completed, "film.mp4"));
    let mark = fs::read_to_string(format!("{}:Zone.Identifier", done.file.display())).unwrap();
    assert!(mark.contains("HostUrl=https://a.example/x"));

    fs::write(desk.folder.join("film (1).mp4.part"), "fi").unwrap();
    desk.downloads.cancel(&other.id);
    assert_eq!(desk.wait(order), (2, Order::Cancel));
    desk.downloads.report(2, news(2, ForeignState::Cancelled));
    assert_eq!(desk.folder.names(), ["film.mp4"]);
    assert_eq!(desk.downloads.list(false).len(), 2);

    let part = desk.downloads.accept(3, request("setup.exe")).unwrap();
    fs::write(part, "MZ").unwrap();
    desk.downloads.report(3, news(4, ForeignState::Completed));
    let id = desk.downloads.list(false)[0].id.clone();
    assert_eq!(desk.ended(&id).state, State::Unconfirmed);
    desk.downloads.accept(4, request("gone.txt")).unwrap();
    desk.downloads.report(4, news(4, ForeignState::Completed));
    let id = desk.downloads.list(false)[0].id.clone();
    let gone = desk.ended(&id);
    assert_eq!((gone.name.as_str(), gone.state, gone.failure), ("gone.txt", State::Interrupted, Some(Failure::Disk)));
    desk.downloads.report(99, news(1, ForeignState::Running));
}

#[test]
fn a_late_report_does_not_hide_that_the_other_engine_paused() {
    let desk = Desk::new("late");
    desk.downloads.accept(1, desk.request(Url::parse("https://a.example/film.mp4").unwrap())).unwrap();
    let id = desk.downloads.list(false)[0].id.clone();
    let news = |state| Report { received: 2, total: 4, speed: 7, state };
    desk.downloads.report(1, news(ForeignState::Running));
    desk.downloads.pause(&id);
    desk.downloads.report(1, news(ForeignState::Running));
    let _ = desk.events.lock().unwrap().try_iter().count();
    desk.downloads.report(1, news(ForeignState::Paused));
    assert_eq!(desk.record(&id).state, State::Paused);
    assert!(desk.events.lock().unwrap().try_iter().any(|event| matches!(event, Event::Changed)));
}

#[test]
fn a_damaged_or_hostile_list_does_no_harm() {
    let folder = Folder::new("hostile");
    let victim = folder.join("victim.part");
    fs::write(&victim, "precious").unwrap();
    let path = |name: &str| serde_json::to_string(&folder.join(name).to_string_lossy()).unwrap();
    let entry = |id: &str, more: &str| format!(r#"{{"id":"{id}","name":"a.exe","file":{},"url":"https://a.example/","state":"completed","received":1,"total":1,"time":1{more}}}"#, path("a.exe"));
    let list = [
        entry("old", r#","speed":5,"stamp":"1:2:3","failure":"unheard of""#),
        entry("old", ""),
        entry("part", &format!(r#","part":{{"path":{},"identity":null}}"#, path("victim.part"))),
        entry("wrong", &format!(r#","part":{{"path":{},"identity":"1:2"}}"#, path("victim.part"))),
        entry("away", &format!(r#","part":{{"path":{},"identity":"1:2"}}"#, path("a.txt"))),
        entry("live", "").replace("completed", "progressing"),
        entry("state", "").replace("completed", "stolen"),
        entry("minus", "").replace("\"received\":1", "\"received\":-1"),
        entry("url", "").replace("https://a.example/", "::"),
        "7".into(),
        "null".into(),
    ];
    fs::write(folder.join(FILE), format!("[{}]", list.join(","))).unwrap();
    let (downloads, _events) = open(&folder);
    let ids: Vec<_> = downloads.list(false).into_iter().map(|record| record.id.0).collect();
    assert_eq!(ids, ["old", "part", "wrong", "live"]);
    assert_eq!(downloads.get(&Id("live".into())).unwrap().state, State::Interrupted);
    assert!(downloads.untouched().is_empty());
    downloads.clear();
    assert_eq!(fs::read_to_string(&victim).unwrap(), "precious");
    for text in ["", "{}", "[[[[", "\u{0}"] {
        fs::write(folder.join(FILE), text).unwrap();
        assert!(open(&folder).0.list(false).is_empty());
    }
}

#[test]
fn a_profile_that_cannot_be_written_is_reported_once() {
    let folder = Folder::new("blocked");
    let (downloads, events) = open(&folder);
    fs::create_dir(folder.join(FILE)).unwrap();
    downloads.clear();
    downloads.clear();
    let told = events.lock().unwrap().try_iter().filter(|event| *event == Event::CannotSave).count();
    assert_eq!(told, 1);
}

#[test]
fn the_limit_takes_the_oldest_and_spares_the_newest() {
    let desk = Desk::new("limit");
    let megabyte = vec![0; MB as usize];
    for number in 0..4 {
        let request = Request { name: Some(format!("{number}.bin")), ..desk.request(Url::parse("data:,x").unwrap()) };
        desk.ended(&desk.downloads.save(request, megabyte.clone()));
    }
    let names = |limit| desk.downloads.over_limit(limit).into_iter().map(|record| record.name).collect::<Vec<_>>();
    assert!(names(4).is_empty());
    assert_eq!(names(3), ["0.bin", "1.bin"]);
    assert_eq!(names(0), ["0.bin", "1.bin", "2.bin"]);
    assert!(names(u64::MAX).is_empty());
    fs::remove_file(desk.folder.join("0.bin")).unwrap();
    assert!(names(3).is_empty());
}

#[test]
fn the_list_stays_short() {
    let desk = Desk::new("short");
    let mut table = lock(&desk.downloads.0.table);
    for _ in 0..KEEP + 5 {
        let id = table.add(desk.request(Url::parse("https://a.example/").unwrap()), &Arc::new(Job::default()));
        table.find(&id).unwrap().record.state = State::Completed;
    }
    table.trim();
    assert_eq!(table.items.len(), KEEP);
    drop(table);
    let mut address = String::from("https://a.example/");
    address.push_str(&"a".repeat(LONGEST_URL));
    assert_eq!(desk.downloads.start(desk.request(Url::parse(&address).unwrap())), None);
    assert!(desk.downloads.set_proxy(Some("http://127.0.0.1:9")) && !desk.downloads.set_proxy(Some("::")) && desk.downloads.set_proxy(None));
}

#[test]
fn everything_but_this_computer_goes_through_the_proxy() {
    let desk = Desk::new("proxy");
    let server = Server::new(|_, _, stream| send(stream, "200 OK\r\nContent-Length: 2", b"ok"));
    assert!(desk.downloads.set_proxy(Some(server.url("/").as_str())));
    let record = desk.ended(&desk.start(Url::parse("http://a.example/far.txt").unwrap()));
    assert_eq!((record.state, record.name.as_str()), (State::Completed, "far.txt"));
    desk.ended(&desk.start(server.url("/near.txt")));
    let paths: Vec<_> = server.asked().into_iter().map(|asked| asked.path).collect();
    assert_eq!(paths, ["http://a.example/far.txt", "/near.txt"]);
}

#[test]
fn a_listener_may_use_the_list() {
    let folder = Folder::new("listener");
    fs::create_dir(folder.join(FILE)).unwrap();
    let place = Arc::new(Mutex::new(None::<Downloads>));
    let (sender, ended) = channel();
    let (known, sender) = (Arc::clone(&place), Mutex::new(sender));
    let downloads = Downloads::open(Some(&folder), move |event| {
        let known = lock(&known).clone();
        if let Some(downloads) = known {
            downloads.summary();
            if event == Event::CannotSave {
                downloads.clear();
            }
        }
        if matches!(event, Event::Ended { .. }) {
            let _ = lock(&sender).send(());
        }
    });
    *lock(&place) = Some(downloads.clone());
    let url = Url::parse("data:,x").unwrap();
    let place_of_file = Place::Folder(folder.to_path_buf());
    downloads.save(Request { url, headers: Vec::new(), name: Some("a.txt".into()), mime: None, place: place_of_file, private: false, only: Only::Any }, b"x".to_vec());
    ended.recv_timeout(PATIENCE).unwrap();
    *lock(&place) = None;
}

#[test]
fn a_page_is_not_taken_for_a_file() {
    let desk = Desk::new("pages");
    let server = Server::new(|asked, _, stream| {
        let head = match asked.path.as_str() {
            "/page.zip" => "200 OK\r\nContent-Type: text/html; charset=utf-8",
            "/sent.html" => "200 OK\r\nContent-Type: text/html\r\nContent-Disposition: Attachment; filename=a.html",
            "/none.zip" => "404 Not Found\r\nContent-Type: text/html",
            _ => "200 OK\r\nContent-Type: text/plain",
        };
        send(stream, &format!("{head}\r\nContent-Length: 1"), b"x");
    });
    let start = |path, only| desk.downloads.start(Request { only, ..desk.request(server.url(path)) }).unwrap();
    for (path, only) in [("/page.zip", Only::NotPage), ("/none.zip", Only::NotPage), ("/a.txt", Only::Attachment)] {
        let id = start(path, only);
        desk.wait(|event| {
            assert!(!matches!(event, Event::Started { .. } | Event::Ended { .. }), "{path}");
            (event == Event::NotFile { id: id.clone() }).then_some(())
        });
        assert!(desk.downloads.list(false).is_empty() && desk.downloads.get(&id).is_none(), "{path}");
    }
    assert!(desk.folder.names().is_empty() && desk.saved().is_empty());
    for (path, only) in [("/b.txt", Only::NotPage), ("/sent.html", Only::NotPage), ("/sent.html", Only::Attachment)] {
        let id = start(path, only);
        desk.wait(|event| (event == Event::Started { id: id.clone() }).then_some(()));
        assert_eq!(desk.ended(&id).state, State::Completed, "{path}");
    }
}
