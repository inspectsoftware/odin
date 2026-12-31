mod bucket;
mod request;
mod wire;

use std::io::{ErrorKind, Result};
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{sleep, timeout};
use url::Host;
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS};
use windows_sys::Win32::Networking::WinSock::AF_INET;

use crate::proxy::{Route, Unusable, WindowsProxy};
use bucket::Bucket;
use request::{Body, Forwarded, Request, Target};
use wire::{connect_through_http, connect_through_socks, dial, pass, read_head};

const HEAD_WITHIN: Duration = Duration::from_secs(30);
const LAST_BYTES_WITHIN: Duration = Duration::from_secs(2);
const AFTER_FAILED_ACCEPT: Duration = Duration::from_millis(100);
const MOST_BLOCKING: usize = 32;
const BIGGEST_TABLE: u32 = 16 << 20;
const CONNECTED: &[u8] = b"HTTP/1.1 200 Connection established\r\n\r\n";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speed {
    pub down: u64,
    pub up: u64,
}

pub type Admit = Box<dyn Fn(u32) -> bool + Send + Sync>;
pub type Resolve = Box<dyn Fn(&str) -> Result<Vec<IpAddr>> + Send + Sync>;
pub type FindRoute = Box<dyn Fn(&str, u16) -> Result<Route> + Send + Sync>;

pub struct Ways {
    pub admit: Admit,
    pub resolve: Resolve,
    pub route: FindRoute,
}

impl Ways {
    pub fn of_windows(admit: Admit, proxy: WindowsProxy) -> Self {
        Self { admit, resolve: Box::new(resolve_with_windows), route: Box::new(move |host, port| Ok(proxy.route(host, port)?)) }
    }

    pub fn found_later(admit: Admit, read: impl Fn() -> std::result::Result<WindowsProxy, Unusable> + Send + Sync + 'static) -> Self {
        let proxy = OnceLock::new();
        let route = move |host: &str, port| Ok(proxy.get_or_init(&read).as_ref().map_err(|unusable| *unusable)?.route(host, port)?);
        Self { admit, resolve: Box::new(resolve_with_windows), route: Box::new(route) }
    }
}

fn resolve_with_windows(host: &str) -> Result<Vec<IpAddr>> {
    Ok((host.trim_matches(['[', ']']), 0).to_socket_addrs()?.map(|address| address.ip()).collect())
}

struct Shared {
    ways: Ways,
    port: u16,
    down: Bucket,
    up: Bucket,
}

pub struct Limiter {
    shared: Arc<Shared>,
    stop: Option<oneshot::Sender<()>>,
    counted: Option<(Instant, Speed)>,
}

impl Limiter {
    pub fn start(ways: Ways, speed: Speed) -> Result<Self> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared { ways, port, down: Bucket::new(Some(speed.down)), up: Bucket::new(Some(speed.up)) });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().max_blocking_threads(MOST_BLOCKING).build()?;
        let listener = {
            let _inside = runtime.enter();
            TcpListener::from_std(listener)?
        };
        let (stop, stopped) = oneshot::channel();
        let serving = shared.clone();
        std::thread::Builder::new().name("odin-limiter".into()).spawn(move || {
            runtime.block_on(listen(listener, serving, stopped));
            runtime.shutdown_background();
        })?;
        Ok(Self { shared, stop: Some(stop), counted: None })
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn set_speed(&self, speed: Option<Speed>) {
        self.shared.down.set(speed.map(|speed| speed.down));
        self.shared.up.set(speed.map(|speed| speed.up));
    }

    pub fn measure(&mut self) -> Option<Speed> {
        let now = (Instant::now(), Speed { down: self.shared.down.passed(), up: self.shared.up.passed() });
        let (at, before) = self.counted.replace(now)?;
        let seconds = now.0.duration_since(at).as_secs_f64();
        let speed = |now: u64, before: u64| (now.saturating_sub(before) as f64 / seconds) as u64;
        (seconds > 0.0).then(|| Speed { down: speed(now.1.down, before.down), up: speed(now.1.up, before.up) })
    }
}

impl Drop for Limiter {
    fn drop(&mut self) {
        self.set_speed(None);
        drop(self.stop.take());
    }
}

async fn listen(listener: TcpListener, shared: Arc<Shared>, mut stopped: oneshot::Receiver<()>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            Some(_) = open.join_next() => {}
            client = listener.accept() => match client {
                Ok((client, _)) => {
                    open.spawn(serve(client, shared.clone()));
                }
                Err(_) => sleep(AFTER_FAILED_ACCEPT).await,
            }
        }
    }
    drop(listener);
    while open.join_next().await.is_some() {}
}

fn owner_of(client: u16, server: u16) -> Option<u32> {
    let mut size = 0;
    let mut rows = Vec::<u32>::new();
    for _ in 0..4 {
        let status = unsafe {
            let to = if rows.is_empty() { std::ptr::null_mut() } else { rows.as_mut_ptr().cast() };
            GetExtendedTcpTable(to, &mut size, 0, u32::from(AF_INET), TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
        };
        if status == 0 && !rows.is_empty() {
            break;
        }
        if size == 0 || size > BIGGEST_TABLE {
            return None;
        }
        size += 4096;
        rows = vec![0; size as usize / 4];
    }
    let (count, rows) = rows.split_first()?;
    let here = u32::from(Ipv4Addr::LOCALHOST).to_be();
    let port = |port: u16| u32::from(port.to_be());
    let (rows, _) = rows.as_chunks::<{ size_of::<MIB_TCPROW_OWNER_PID>() / 4 }>();
    rows.iter()
        .take(*count as usize)
        .find(|row| row[1..5] == [here, port(client), here, port(server)])
        .map(|row| row[5])
}

async fn blocking<T: Send + 'static>(shared: &Arc<Shared>, work: impl FnOnce(&Shared) -> Result<T> + Send + 'static) -> Result<T> {
    let shared = shared.clone();
    spawn_blocking(move || work(&shared)).await.map_err(|_| ErrorKind::Other)?
}

async fn serve(client: TcpStream, shared: Arc<Shared>) {
    let _ = answer(client, &shared).await;
}

async fn answer(mut client: TcpStream, shared: &Arc<Shared>) -> Result<()> {
    let from = client.peer_addr()?.port();
    let admitted = blocking(shared, move |shared| Ok(owner_of(from, shared.port).is_some_and(|pid| (shared.ways.admit)(pid)))).await?;
    if !admitted {
        return Err(ErrorKind::PermissionDenied.into());
    }
    client.set_nodelay(true)?;
    let (head, rest) = timeout(HEAD_WITHIN, read_head(&mut client)).await??;
    let Ok(Request { target, body, plain }) = request::parse(&head) else { return refuse(client, "400 Bad Request").await };
    let limited = !target.is_this_computer();
    let Ok((mut far, first)) = reach(shared, target, plain).await else { return refuse(client, "502 Bad Gateway").await };
    let ended = {
        let ((client_from, mut client_to), (far_from, mut far_to)) = (client.split(), far.split());
        match first {
            Some(head) => {
                if limited {
                    shared.up.take(head.len()).await;
                }
                far_to.write_all(&head).await?;
            }
            None => client_to.write_all(CONNECTED).await?,
        }
        let (up, down) = (limited.then_some(&shared.up), limited.then_some(&shared.down));
        tokio::select! {
            result = pass(rest, client_from, far_to, up, body) => result.and(Err(ErrorKind::ConnectionAborted.into())),
            result = pass(Vec::new(), far_from, client_to, down, Body::Endless) => result,
        }
    };
    match ended {
        Ok(()) => drain(client).await,
        Err(error) => {
            client.set_zero_linger()?;
            Err(error)
        }
    }
}

async fn drain(mut client: TcpStream) -> Result<()> {
    let mut rest = [0; 4096];
    let _ = timeout(LAST_BYTES_WITHIN, async { while client.read(&mut rest).await.is_ok_and(|count| count > 0) {} }).await;
    Ok(())
}

async fn refuse(mut client: TcpStream, status: &str) -> Result<()> {
    client.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    client.shutdown().await?;
    drain(client).await
}

async fn addresses(shared: &Arc<Shared>, host: Host) -> Result<Vec<IpAddr>> {
    match host {
        Host::Ipv4(address) => Ok(vec![address.into()]),
        Host::Ipv6(address) => Ok(vec![address.into()]),
        Host::Domain(name) => blocking(shared, move |shared| (shared.ways.resolve)(&name)).await,
    }
}

async fn reach(shared: &Arc<Shared>, target: Target, plain: Option<Forwarded>) -> Result<(TcpStream, Option<Vec<u8>>)> {
    let direct = || plain.as_ref().map(|plain| plain.head(false));
    let route = if target.is_this_computer() {
        Route::Direct
    } else {
        let (host, port) = (target.host.to_string(), target.port);
        blocking(shared, move |shared| (shared.ways.route)(&host, port)).await?
    };
    match route {
        Route::Direct => Ok((dial(addresses(shared, target.host).await?, target.port).await?, direct())),
        Route::Http { host, port } => {
            let mut proxy = dial(blocking(shared, move |_| resolve_with_windows(&host)).await?, port).await?;
            if let Some(plain) = plain {
                return Ok((proxy, Some(plain.head(true))));
            }
            timeout(HEAD_WITHIN, connect_through_http(&mut proxy, &target)).await??;
            Ok((proxy, None))
        }
        Route::Socks5 { host, port } => {
            let mut proxy = dial(blocking(shared, move |_| resolve_with_windows(&host)).await?, port).await?;
            timeout(HEAD_WITHIN, connect_through_socks(&mut proxy, &target)).await??;
            Ok((proxy, direct()))
        }
    }
}

#[cfg(test)]
mod tests;
