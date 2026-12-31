use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::task::JoinSet;
use tokio::time::timeout;
use url::Host;

use super::bucket::Bucket;
use super::request::{Body, LONGEST_HEAD, Target};

const CONNECT_WITHIN: Duration = Duration::from_secs(20);
const NEXT_ADDRESS_AFTER: Duration = Duration::from_millis(250);
const MOST_ADDRESSES: usize = 6;
const PIECE: usize = 64 * 1024;

pub async fn read_head(from: &mut TcpStream) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut data = Vec::with_capacity(2048);
    loop {
        if from.read_buf(&mut data).await? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        if let Some(at) = data.windows(4).position(|end| end == b"\r\n\r\n") {
            let rest = data.split_off(at + 4);
            return Ok((data, rest));
        }
        if data.len() > LONGEST_HEAD {
            return Err(ErrorKind::InvalidData.into());
        }
    }
}

pub async fn dial(addresses: Vec<IpAddr>, port: u16) -> Result<TcpStream> {
    let mut waiting = addresses.into_iter().take(MOST_ADDRESSES);
    let mut attempts = JoinSet::new();
    let mut problem = Error::from(ErrorKind::NotFound);
    loop {
        let more = waiting.next();
        let last = more.is_none();
        if let Some(address) = more {
            attempts.spawn(async move { timeout(CONNECT_WITHIN, TcpStream::connect(SocketAddr::new(address, port))).await? });
        }
        let ended = if last { attempts.join_next().await } else { timeout(NEXT_ADDRESS_AFTER, attempts.join_next()).await.unwrap_or_default() };
        match ended {
            Some(Ok(Ok(stream))) => {
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Some(Ok(Err(error))) => problem = error,
            Some(Err(_)) => {}
            None if last => return Err(problem),
            None => {}
        }
    }
}

pub async fn connect_through_http(proxy: &mut TcpStream, target: &Target) -> Result<()> {
    let Target { host, port } = target;
    proxy.write_all(format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").as_bytes()).await?;
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        answer.push(proxy.read_u8().await?);
        if answer.len() > LONGEST_HEAD {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Response::new(&mut headers);
    let agreed = parsed.parse(&answer).is_ok() && parsed.code.is_some_and(|code| (200..300).contains(&code));
    if agreed { Ok(()) } else { Err(ErrorKind::ConnectionRefused.into()) }
}

pub async fn connect_through_socks(proxy: &mut TcpStream, target: &Target) -> Result<()> {
    proxy.write_all(&[5, 1, 0]).await?;
    let mut answer = [0; 2];
    proxy.read_exact(&mut answer).await?;
    if answer != [5, 0] {
        return Err(ErrorKind::ConnectionRefused.into());
    }
    let mut request = vec![5, 1, 0];
    match &target.host {
        Host::Ipv4(address) => request.extend([&[1], &address.octets()[..]].concat()),
        Host::Ipv6(address) => request.extend([&[4], &address.octets()[..]].concat()),
        Host::Domain(name) => {
            request.extend([3, u8::try_from(name.len()).map_err(|_| ErrorKind::InvalidInput)?]);
            request.extend(name.as_bytes());
        }
    }
    request.extend(target.port.to_be_bytes());
    proxy.write_all(&request).await?;
    let mut reply = [0; 4];
    proxy.read_exact(&mut reply).await?;
    let length = match reply {
        [5, 0, _, 1] => 4,
        [5, 0, _, 4] => 16,
        [5, 0, _, 3] => usize::from(proxy.read_u8().await?),
        _ => return Err(ErrorKind::ConnectionRefused.into()),
    };
    proxy.read_exact(&mut vec![0; length + 2]).await.map(|_| ())
}

async fn send(mut data: &[u8], to: &mut WriteHalf<'_>, bucket: Option<&Bucket>) -> Result<()> {
    while !data.is_empty() {
        let (now, later) = data.split_at(data.len().min(bucket.map_or(PIECE, Bucket::slice)));
        if let Some(bucket) = bucket {
            bucket.take(now.len()).await;
        }
        to.write_all(now).await?;
        data = later;
    }
    Ok(())
}

pub async fn pass(first: Vec<u8>, from: ReadHalf<'_>, mut to: WriteHalf<'_>, bucket: Option<&Bucket>, mut body: Body) -> Result<()> {
    let mut data = first;
    loop {
        let ours = body.accept(&data).map_err(|_| ErrorKind::InvalidData)?;
        send(&data[..ours], &mut to, bucket).await?;
        if ours < data.len() {
            return Err(ErrorKind::InvalidData.into());
        }
        drop(data);
        from.readable().await?;
        data = Vec::with_capacity(bucket.map_or(PIECE, Bucket::slice));
        match from.try_read_buf(&mut data) {
            Ok(0) => return to.shutdown().await,
            Err(error) if error.kind() != ErrorKind::WouldBlock => return Err(error),
            _ => {}
        }
    }
}
