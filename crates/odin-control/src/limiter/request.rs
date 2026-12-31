use std::net::Ipv6Addr;

use url::Host;

pub const LONGEST_HEAD: usize = 64 * 1024;

const MOST_HEADERS: usize = 200;
const LONGEST_NUMBER: u8 = 15;
const HOP_BY_HOP: [&str; 9] =
    ["connection", "host", "keep-alive", "proxy-authenticate", "proxy-authorization", "proxy-connection", "te", "trailer", "upgrade"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: Host,
    pub port: u16,
}

impl Target {
    fn parse(text: &str, usual_port: Option<u16>) -> Result<Self, Malformed> {
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or(Malformed)?;
            (Host::Ipv6(host.parse::<Ipv6Addr>().map_err(|_| Malformed)?), port)
        } else {
            let (host, port) = text.split_at(text.find(':').unwrap_or(text.len()));
            (Host::parse(host).map_err(|_| Malformed)?, port)
        };
        let port = match port.strip_prefix(':') {
            Some(digits) if digits.bytes().all(|digit| digit.is_ascii_digit()) => digits.parse().map_err(|_| Malformed)?,
            None if port.is_empty() => usual_port.ok_or(Malformed)?,
            _ => return Err(Malformed),
        };
        if port == 0 { Err(Malformed) } else { Ok(Self { host, port }) }
    }

    pub fn is_this_computer(&self) -> bool {
        match &self.host {
            Host::Domain(name) => {
                let name = name.strip_suffix('.').unwrap_or(name);
                name == "localhost" || name.ends_with(".localhost")
            }
            Host::Ipv4(address) => address.is_loopback(),
            Host::Ipv6(address) => address.is_loopback() || address.to_ipv4_mapped().is_some_and(|address| address.is_loopback()),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Body {
    Left(u64),
    Chunked(Chunk),
    Endless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chunk {
    Size { size: u64, digits: u8 },
    Extension(u64),
    SizeEnd(u64),
    Data(u64),
    DataReturn,
    DataEnd,
    Trailer { empty: bool },
    TrailerEnd { empty: bool },
    Done,
}

impl Chunk {
    const START: Self = Self::Size { size: 0, digits: 0 };

    fn after(self, byte: u8) -> Result<Self, Malformed> {
        Ok(match (self, byte) {
            (Self::Size { size, digits: 1.. }, b'\r') => Self::SizeEnd(size),
            (Self::Size { size, digits: 1.. }, b';' | b' ' | b'\t') => Self::Extension(size),
            (Self::Size { size, digits }, _) if digits < LONGEST_NUMBER => {
                let digit = char::from(byte).to_digit(16).ok_or(Malformed)?;
                Self::Size { size: size * 16 + u64::from(digit), digits: digits + 1 }
            }
            (Self::Extension(size), b'\r') => Self::SizeEnd(size),
            (Self::Extension(size), _) if byte != b'\n' => Self::Extension(size),
            (Self::SizeEnd(0), b'\n') => Self::Trailer { empty: true },
            (Self::SizeEnd(size), b'\n') => Self::Data(size),
            (Self::DataReturn, b'\r') => Self::DataEnd,
            (Self::DataEnd, b'\n') => Self::START,
            (Self::Trailer { empty }, b'\r') => Self::TrailerEnd { empty },
            (Self::Trailer { .. }, _) if byte != b'\n' => Self::Trailer { empty: false },
            (Self::TrailerEnd { empty: true }, b'\n') => Self::Done,
            (Self::TrailerEnd { empty: false }, b'\n') => Self::Trailer { empty: true },
            _ => return Err(Malformed),
        })
    }
}

impl Body {
    pub fn accept(&mut self, data: &[u8]) -> Result<usize, Malformed> {
        match self {
            Self::Endless => Ok(data.len()),
            Self::Left(left) => {
                let taken = data.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
                *left -= taken as u64;
                Ok(taken)
            }
            Self::Chunked(chunk) => {
                let mut at = 0;
                while at < data.len() && *chunk != Chunk::Done {
                    if let Chunk::Data(left) = *chunk {
                        let taken = (data.len() - at).min(usize::try_from(left).unwrap_or(usize::MAX));
                        at += taken;
                        *chunk = if taken as u64 == left { Chunk::DataReturn } else { Chunk::Data(left - taken as u64) };
                    } else {
                        *chunk = chunk.after(data[at])?;
                        at += 1;
                    }
                }
                Ok(at)
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Forwarded {
    start: String,
    end: String,
    path: String,
    target: String,
    headers: Vec<u8>,
}

impl Forwarded {
    pub fn head(&self, to_proxy: bool) -> Vec<u8> {
        let target = if to_proxy { &self.target } else { "" };
        [self.start.as_bytes(), target.as_bytes(), self.path.as_bytes(), self.end.as_bytes(), &self.headers].concat()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub target: Target,
    pub body: Body,
    pub plain: Option<Forwarded>,
}

pub fn parse(head: &[u8]) -> Result<Request, Malformed> {
    let mut headers = [httparse::EMPTY_HEADER; MOST_HEADERS];
    let mut parsed = httparse::Request::new(&mut headers);
    if !parsed.parse(head).is_ok_and(|status| status.is_complete()) {
        return Err(Malformed);
    }
    let (Some(method), Some(address), Some(version)) = (parsed.method, parsed.path, parsed.version) else { return Err(Malformed) };
    if method == "CONNECT" {
        return Ok(Request { target: Target::parse(address, None)?, body: Body::Endless, plain: None });
    }
    let rest = address.get(..7).filter(|scheme| scheme.eq_ignore_ascii_case("http://")).and_then(|_| address.get(7..)).ok_or(Malformed)?;
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let target = Target::parse(authority, Some(80))?;
    let body = body_of(parsed.headers)?;
    let slash = if path.starts_with('/') { "" } else { "/" };
    let host = if target.port == 80 { target.host.to_string() } else { format!("{}:{}", target.host, target.port) };
    let plain = Forwarded {
        start: format!("{method} "),
        target: format!("http://{host}"),
        path: format!("{slash}{path}"),
        end: format!(" HTTP/1.{version}\r\nHost: {host}\r\nConnection: close\r\n"),
        headers: end_to_end(parsed.headers),
    };
    Ok(Request { target, body, plain: Some(plain) })
}

fn values<'a>(headers: &'a [httparse::Header], name: &'a str) -> impl Iterator<Item = Result<&'a str, Malformed>> {
    headers.iter().filter(move |header| header.name.eq_ignore_ascii_case(name)).map(|header| std::str::from_utf8(header.value).map_err(|_| Malformed))
}

fn body_of(headers: &[httparse::Header]) -> Result<Body, Malformed> {
    let mut length = None;
    for value in values(headers, "content-length") {
        let value = value?.trim();
        if value.is_empty() || !value.bytes().all(|digit| digit.is_ascii_digit()) || length.is_some() {
            return Err(Malformed);
        }
        length = Some(value.parse().map_err(|_| Malformed)?);
    }
    let mut encodings = values(headers, "transfer-encoding");
    match (encodings.next().transpose()?, encodings.next(), length) {
        (None, _, length) => Ok(Body::Left(length.unwrap_or(0))),
        (Some(encoding), None, None) if encoding.trim().eq_ignore_ascii_case("chunked") => Ok(Body::Chunked(Chunk::START)),
        _ => Err(Malformed),
    }
}

fn end_to_end(headers: &[httparse::Header]) -> Vec<u8> {
    let named: Vec<&str> = values(headers, "connection").flatten().flat_map(|value| value.split(',')).map(str::trim).collect();
    let mut kept = Vec::new();
    for header in headers {
        let has_name = |name: &&str| name.eq_ignore_ascii_case(header.name);
        let frames = ["content-length", "transfer-encoding"].iter().any(has_name);
        if !HOP_BY_HOP.iter().any(has_name) && (frames || !named.iter().any(has_name)) {
            kept.extend([header.name.as_bytes(), b": ", header.value, b"\r\n"].concat());
        }
    }
    kept.extend(b"\r\n");
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(head: &str, to_proxy: bool) -> String {
        String::from_utf8(parse(head.as_bytes()).unwrap().plain.unwrap().head(to_proxy)).unwrap()
    }

    #[test]
    fn a_plain_request_is_rewritten_for_the_site() {
        let head = "GET http://a.example:8080/x?y=1 HTTP/1.1\r\nHost: evil.example\r\nProxy-Connection: keep-alive\r\nProxy-Authorization: Basic x\r\nConnection: X-Hop, Content-Length\r\nX-Hop: 1\r\nContent-Length: 3\r\nCookie: a=b\r\n\r\n";
        assert_eq!(text(head, false), "GET /x?y=1 HTTP/1.1\r\nHost: a.example:8080\r\nConnection: close\r\nContent-Length: 3\r\nCookie: a=b\r\n\r\n");
        assert!(text(head, true).starts_with("GET http://a.example:8080/x?y=1 HTTP/1.1\r\n"));
        assert!(text("GET HTTP://a.example?q HTTP/1.0\r\n\r\n", false).starts_with("GET /?q HTTP/1.0\r\nHost: a.example\r\n"));
        assert_eq!(parse(head.as_bytes()).unwrap().body, Body::Left(3));
    }

    #[test]
    fn tunnels_name_a_host_and_a_port() {
        for (address, host, port) in [("a.example:443", "a.example", 443), ("[::1]:80", "[::1]", 80), ("127.1:9", "127.0.0.1", 9), ("пример.рф:443", "xn--e1afmkfd.xn--p1ai", 443)] {
            let target = Target::parse(address, None).unwrap();
            assert_eq!((target.host.to_string().as_str(), target.port), (host, port));
        }
    }

    #[test]
    fn hostile_heads_are_refused() {
        let long = format!("GET http://a.example/ HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(MOST_HEADERS + 1));
        for head in [
            "",
            "\0\0\0",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "GET https://a.example/ HTTP/1.1\r\n\r\n",
            "GET ftp://a.example/ HTTP/1.1\r\n\r\n",
            "GET http:// HTTP/1.1\r\n\r\n",
            "GET http://user:pass@a.example/ HTTP/1.1\r\n\r\n",
            "GET http://a.example:0/ HTTP/1.1\r\n\r\n",
            "GET http://a.example:65536/ HTTP/1.1\r\n\r\n",
            "GET http://a.example:+80/ HTTP/1.1\r\n\r\n",
            "GET http://[::1/ HTTP/1.1\r\n\r\n",
            "CONNECT a.example HTTP/1.1\r\n\r\n",
            "CONNECT a.example: HTTP/1.1\r\n\r\n",
            "CONNECT a.example:443/x HTTP/1.1\r\n\r\n",
            "CONNECT :443 HTTP/1.1\r\n\r\n",
            "POST http://a.example/ HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
            "POST http://a.example/ HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            "POST http://a.example/ HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "POST http://a.example/ HTTP/1.1\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
            "POST http://a.example/ HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n",
            &long,
        ] {
            assert_eq!(parse(head.as_bytes()), Err(Malformed), "{head:?}");
        }
    }

    #[test]
    fn a_body_ends_where_it_says() {
        let mut left = Body::Left(5);
        assert_eq!((left.accept(b"abc"), left.accept(b"deGET "), left.accept(b"x")), (Ok(3), Ok(2), Ok(0)));
        let chunks = b"4;name=x\r\nabcd\r\nA\r\n0123456789\r\n0\r\nTrailer: 1\r\n\r\n";
        let mut whole = Body::Chunked(Chunk::START);
        assert_eq!(whole.accept(&[chunks, &b"GET "[..]].concat()), Ok(chunks.len()));
        let mut single = Body::Chunked(Chunk::START);
        assert!(chunks.iter().all(|byte| single.accept(&[*byte]) == Ok(1)));
        assert_eq!(single, Body::Chunked(Chunk::Done));
        for bad in ["\r\n", "x\r\n", "1\r\nabc", "1\nab", "FFFFFFFFFFFFFFFFFF\r\n", "0\r\n\n"] {
            assert_eq!(Body::Chunked(Chunk::START).accept(bad.as_bytes()), Err(Malformed), "{bad:?}");
        }
    }

    #[test]
    fn this_computer_is_recognised() {
        for (address, local) in [
            ("localhost:1", true),
            ("A.LOCALHOST.:1", true),
            ("127.8.8.8:1", true),
            ("[::1]:1", true),
            ("[::ffff:127.0.0.1]:1", true),
            ("localhost.example:1", false),
            ("192.168.0.1:1", false),
        ] {
            assert_eq!(Target::parse(address, None).unwrap().is_this_computer(), local, "{address}");
        }
    }
}
