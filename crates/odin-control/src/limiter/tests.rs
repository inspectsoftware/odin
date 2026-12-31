use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener as Listener, TcpStream as Stream};
use std::sync::mpsc;

use super::*;
use crate::process::tests::eventually;

const KB: u64 = 1024;
const FAST: Speed = Speed { down: 1 << 30, up: 1 << 30 };

fn ways(route: Route) -> Ways {
    Ways {
        admit: Box::new(|pid| pid == std::process::id()),
        resolve: Box::new(|host| if host.ends_with(".test") { Ok(vec!["127.0.0.1".parse().unwrap()]) } else { Err(ErrorKind::NotFound.into()) }),
        route: Box::new(move |_, _| Ok(route.clone())),
    }
}

fn read_until_blank(from: &mut impl Read) -> String {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && from.read(&mut byte).is_ok_and(|count| count == 1) {
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

fn number_in(head: &str, name: &str) -> usize {
    head.lines().find_map(|line| line.strip_prefix(name)).map_or(0, |value| value.trim().parse().unwrap())
}

fn site() -> (u16, mpsc::Receiver<String>) {
    let listener = Listener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, heads) = mpsc::channel();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let sender = sender.clone();
            std::thread::spawn(move || {
                loop {
                    let head = read_until_blank(&mut client);
                    if head.is_empty() {
                        return;
                    }
                    let mut body = vec![0; number_in(&head, "Content-Length:")];
                    client.read_exact(&mut body).unwrap();
                    let size = head.split_once('/').and_then(|(_, rest)| rest.split_once(' ')?.0.parse().ok()).unwrap_or(0);
                    let _ = sender.send(head);
                    let _ = client.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").as_bytes());
                    let _ = client.write_all(&vec![7; size]);
                }
            });
        }
    });
    (port, heads)
}

fn tunnel(limiter: &Limiter, address: &str) -> (Stream, String) {
    let mut stream = Stream::connect(("127.0.0.1", limiter.port())).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(stream, "CONNECT {address} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
    let answer = read_until_blank(&mut stream);
    (stream, answer)
}

fn fetch(stream: &mut Stream, down: u64, up: u64) -> f64 {
    let start = Instant::now();
    write!(stream, "POST /{down} HTTP/1.1\r\nContent-Length: {up}\r\n\r\n").unwrap();
    stream.write_all(&vec![1; up as usize]).unwrap();
    let size = number_in(&read_until_blank(stream), "Content-Length:");
    assert_eq!(size as u64, down);
    let mut body = vec![0; size];
    stream.read_exact(&mut body).unwrap();
    assert!(body.iter().all(|byte| *byte == 7));
    start.elapsed().as_secs_f64()
}

fn assert_near(took: f64, ideal: f64) {
    assert!(took > ideal * 0.85 && took < ideal * 1.4, "{took:.2} s instead of {ideal:.2} s");
}

#[test]
fn the_speed_holds_both_ways_for_all_connections_together_and_can_be_changed() {
    let (site, _heads) = site();
    let address = format!("site.test:{site}");
    let mut limiter = Limiter::start(ways(Route::Direct), Speed { down: 1000 * KB, up: 500 * KB }).unwrap();
    let mut connections = [tunnel(&limiter, &address).0, tunnel(&limiter, &address).0];
    limiter.measure();
    let down = fetch(&mut connections[0], 1000 * KB, 0);
    let measured = limiter.measure().unwrap();
    let up = fetch(&mut connections[0], 0, 500 * KB);
    let start = Instant::now();
    std::thread::scope(|scope| {
        for connection in &mut connections {
            scope.spawn(|| fetch(connection, 500 * KB, 0));
        }
    });
    let both = start.elapsed().as_secs_f64();
    println!("1000 KB down {down:.2} s, 500 KB up {up:.2} s, two at once {both:.2} s, measured {measured:?}");
    for took in [down, up, both] {
        assert_near(took, 1.0);
    }
    assert!(measured.down > 700 * KB && measured.down < 1100 * KB);

    limiter.set_speed(Some(Speed { down: 4 * KB, up: 4 * KB }));
    let faster = std::thread::spawn(move || fetch(&mut connections[0], 2000 * KB, 0));
    std::thread::sleep(Duration::from_millis(500));
    limiter.set_speed(Some(Speed { down: 2000 * KB, up: 2000 * KB }));
    let took = faster.join().unwrap();
    println!("2000 KB at 4 KB/s, after half a second at 2000 KB/s: {took:.2} s");
    assert_near(took, 1.5);
}

#[test]
fn sites_on_this_computer_are_not_slowed_down() {
    let (site, _heads) = site();
    let limiter = Limiter::start(ways(Route::Direct), Speed { down: 8 * KB, up: 8 * KB }).unwrap();
    let mut connection = tunnel(&limiter, &format!("127.0.0.1:{site}")).0;
    assert!(fetch(&mut connection, 1000 * KB, 100 * KB) < 2.0);
}

#[test]
fn a_stopped_limiter_takes_nobody_new_and_lets_the_others_finish() {
    let (site, _heads) = site();
    let limiter = Limiter::start(ways(Route::Direct), Speed { down: 50 * KB, up: 50 * KB }).unwrap();
    let mut connection = tunnel(&limiter, &format!("site.test:{site}")).0;
    let (port, shared) = (limiter.port(), Arc::downgrade(&limiter.shared));
    let rest = std::thread::spawn(move || (fetch(&mut connection, 3000 * KB, 0), connection));
    std::thread::sleep(Duration::from_millis(300));
    drop(limiter);
    let (took, connection) = rest.join().unwrap();
    assert!(took < 3.0, "{took}");
    assert!(eventually(|| Stream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(200)).is_err()));
    assert!(shared.upgrade().is_some());
    drop(connection);
    assert!(eventually(|| shared.upgrade().is_none()));
}

#[test]
fn strangers_and_nonsense_are_refused() {
    let (site, heads) = site();
    let limiter = Limiter::start(Ways { admit: Box::new(|_| false), ..ways(Route::Direct) }, FAST).unwrap();
    let mut stranger = Stream::connect(("127.0.0.1", limiter.port())).unwrap();
    let _ = write!(stranger, "CONNECT site.test:{site} HTTP/1.1\r\n\r\n");
    let mut answer = Vec::new();
    let _ = stranger.read_to_end(&mut answer);
    assert!(answer.is_empty() && heads.try_recv().is_err());

    let limiter = Limiter::start(ways(Route::Direct), FAST).unwrap();
    let ask = |request: &[u8]| {
        let mut stream = Stream::connect(("127.0.0.1", limiter.port())).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let _ = stream.write_all(request);
        let _ = stream.shutdown(Shutdown::Write);
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    };
    assert!(ask(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", limiter.port()).as_bytes()).starts_with("HTTP/1.1 400"));
    assert!(ask(b"\x05\x01\x00\r\n\r\n").starts_with("HTTP/1.1 400"));
    assert!(ask(&vec![b'a'; 200_000]).is_empty());
    assert!(ask(b"").is_empty());
    assert!(tunnel(&limiter, "nowhere.example:443").1.starts_with("HTTP/1.1 502"));
    assert!(tunnel(&limiter, &format!("site.test:{site}")).1.starts_with("HTTP/1.1 200"));
}

#[test]
fn plain_requests_reach_their_site_one_for_each_connection() {
    let (site, heads) = site();
    let limiter = Limiter::start(ways(Route::Direct), FAST).unwrap();
    let mut stream = Stream::connect(("127.0.0.1", limiter.port())).unwrap();
    write!(stream, "POST http://site.test:{site}/5 HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\nProxy-Connection: keep-alive\r\n\r\nabc").unwrap();
    assert!(read_until_blank(&mut stream).starts_with("HTTP/1.1 200"));
    stream.read_exact(&mut [0; 5]).unwrap();
    assert_eq!(heads.recv().unwrap(), format!("POST /5 HTTP/1.1\r\nHost: site.test:{site}\r\nConnection: close\r\nContent-Length: 3\r\n\r\n"));
    let _ = write!(stream, "GET http://other.test/ HTTP/1.1\r\n\r\n");
    assert!(!matches!(stream.read(&mut [0; 16]), Ok(1..)));
    assert!(heads.recv_timeout(Duration::from_millis(200)).is_err());
}

fn proxy_once(answer: impl FnOnce(&mut Stream) + Send + 'static) -> u16 {
    let listener = Listener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || answer(&mut listener.accept().unwrap().0));
    port
}

#[test]
fn the_proxy_of_windows_stays_in_the_way() {
    let route = |port| Route::Http { host: "127.0.0.1".into(), port };
    let port = proxy_once(|client| {
        assert!(read_until_blank(client).starts_with("CONNECT far.example:443 HTTP/1.1\r\n"));
        client.write_all(b"HTTP/1.1 200 OK\r\nVia: x\r\n\r\nhello").unwrap();
    });
    let limiter = Limiter::start(ways(route(port)), FAST).unwrap();
    let (mut stream, answer) = tunnel(&limiter, "far.example:443");
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    assert_eq!((answer.as_bytes(), text.as_str()), (CONNECTED, "hello"));

    let port = proxy_once(|client| {
        let head = read_until_blank(client);
        client.write_all(head.lines().next().unwrap().as_bytes()).unwrap();
    });
    let limiter = Limiter::start(ways(route(port)), FAST).unwrap();
    let mut stream = Stream::connect(("127.0.0.1", limiter.port())).unwrap();
    write!(stream, "GET http://far.example/x HTTP/1.1\r\n\r\n").unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    assert_eq!(text, "GET http://far.example/x HTTP/1.1");

    let port = proxy_once(|client| {
        read_until_blank(client);
        client.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n").unwrap();
    });
    let limiter = Limiter::start(ways(route(port)), FAST).unwrap();
    assert!(tunnel(&limiter, "far.example:443").1.starts_with("HTTP/1.1 502"));
}

#[test]
fn a_socks_proxy_gets_the_name_of_the_site() {
    let port = proxy_once(|client| {
        let mut hello = [0; 3];
        client.read_exact(&mut hello).unwrap();
        assert_eq!(hello, [5, 1, 0]);
        client.write_all(&[5, 0]).unwrap();
        let mut request = [0; 18];
        client.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"\x05\x01\x00\x03\x0bfar.example\x01\xbb");
        client.write_all(&[5, 0, 0, 3, 2, b'a', b'b', 0, 0]).unwrap();
        client.write_all(b"hello").unwrap();
    });
    let limiter = Limiter::start(ways(Route::Socks5 { host: "127.0.0.1".into(), port }), FAST).unwrap();
    let mut text = String::new();
    tunnel(&limiter, "far.example:443").0.read_to_string(&mut text).unwrap();
    assert_eq!(text, "hello");
}
