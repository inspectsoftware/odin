use std::io;
use std::sync::Arc;
use std::time::Duration;

use rustls::crypto::aws_lc_rs;
use ureq::http::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderName, HeaderValue, IF_RANGE, LOCATION, PROXY_AUTHORIZATION, RANGE, REFERER};
use ureq::http::{Response, StatusCode, header};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body, Error, Proxy};
use url::{Host, Url};

use crate::downloads::Headers;
use crate::job::Job;
use crate::record::{Failure, is_web};

const MOST_HOPS: usize = 20;
const CONNECT: Duration = Duration::from_secs(30);
const SILENCE: Duration = Duration::from_secs(60);
const NO_SUCH_HOST: [i32; 2] = [11_001, 11_004];

const OURS: [HeaderName; 9] = [
    header::ACCEPT_ENCODING,
    header::CONNECTION,
    header::CONTENT_LENGTH,
    header::EXPECT,
    header::HOST,
    header::IF_RANGE,
    header::RANGE,
    header::TE,
    header::TRANSFER_ENCODING,
];

#[derive(Debug, PartialEq)]
pub(crate) enum Halt {
    Stopped,
    Broken(Failure),
    Failed(Failure),
}

pub(crate) struct Rest {
    pub from: u64,
    pub validator: String,
}

pub(crate) fn proxy_of(address: &str) -> Option<Proxy> {
    Proxy::new(address).ok()
}

pub(crate) fn is_this_computer(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

fn agent(url: &Url, proxy: Option<Proxy>) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(aws_lc_rs::default_provider()))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .proxy(proxy.or_else(Proxy::try_from_env).filter(|_| !is_this_computer(url)))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("")
        .accept_encoding("identity")
        .timeout_connect(Some(CONNECT))
        .timeout_per_read(Some(SILENCE))
        .timeout_per_write(Some(SILENCE))
        .build()
        .new_agent()
}

pub(crate) fn headers_of(given: &Headers) -> HeaderMap {
    given
        .iter()
        .filter_map(|(name, value)| Some((name.parse::<HeaderName>().ok()?, HeaderValue::from_bytes(value.as_bytes()).ok()?)))
        .filter(|(name, _)| !OURS.contains(name))
        .collect()
}

fn strip(headers: &mut HeaderMap, from: &Url, to: &Url) {
    if from.origin() == to.origin() {
        return;
    }
    for secret in [COOKIE, AUTHORIZATION, PROXY_AUTHORIZATION] {
        headers.remove(secret);
    }
    let referrer = headers.remove(REFERER).and_then(|value| Url::parse(value.to_str().ok()?).ok());
    if let Some(referrer) = referrer.filter(|referrer| referrer.scheme() == to.scheme() || to.scheme() == "https")
        && let Ok(origin) = HeaderValue::from_str(&format!("{}/", referrer.origin().ascii_serialization()))
    {
        headers.insert(REFERER, origin);
    }
}

pub(crate) fn text(headers: &HeaderMap, name: HeaderName) -> Option<String> {
    let bytes = headers.get(name)?.as_bytes();
    Some(String::from_utf8(bytes.to_vec()).unwrap_or_else(|_| bytes.iter().copied().map(char::from).collect()))
}

fn next_hop(url: &Url, response: &Response<Body>) -> Result<Option<Url>, Halt> {
    if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let target = text(response.headers(), LOCATION).and_then(|address| url.join(&address).ok()).filter(is_web);
    target.map(Some).ok_or(Halt::Failed(Failure::Server))
}

pub(crate) fn fetch(job: &Job, proxy: Option<&Proxy>, start: &Url, given: &Headers, rest: Option<&Rest>) -> Result<(Url, Response<Body>), Halt> {
    let mut url = start.clone();
    let mut headers = headers_of(given);
    for _ in 0..MOST_HOPS {
        url.set_fragment(None);
        let response = send(job, proxy, &url, &headers, rest)?;
        let Some(next) = next_hop(&url, &response)? else {
            return Ok((url, response));
        };
        strip(&mut headers, &url, &next);
        url = next;
    }
    Err(Halt::Failed(Failure::Server))
}

fn send(job: &Job, proxy: Option<&Proxy>, url: &Url, headers: &HeaderMap, rest: Option<&Rest>) -> Result<Response<Body>, Halt> {
    let agent = agent(url, proxy.cloned());
    if !job.attach(&agent) {
        return Err(Halt::Stopped);
    }
    let mut request = agent.get(url.as_str());
    for (name, value) in headers {
        request = request.header(name, value);
    }
    if let Some(rest) = rest {
        request = request.header(RANGE, format!("bytes={}-", rest.from)).header(IF_RANGE, &rest.validator);
    }
    request.call().map_err(|error| if job.is_stopped() { Halt::Stopped } else { halt(&error) })
}

fn halt(error: &Error) -> Halt {
    match error {
        Error::Rustls(_) | Error::Tls(_) => Halt::Failed(Failure::Unsafe),
        Error::Io(error) if error.get_ref().is_some_and(|inner| inner.is::<rustls::Error>()) => Halt::Failed(Failure::Unsafe),
        Error::HostNotFound => Halt::Broken(Failure::NoSite),
        Error::Io(error) if error.raw_os_error().is_some_and(|code| NO_SUCH_HOST.contains(&code)) => Halt::Broken(Failure::NoSite),
        Error::Io(error) if error.kind() == io::ErrorKind::InvalidData => Halt::Failed(Failure::Server),
        Error::Io(_) | Error::Timeout(_) | Error::ConnectionFailed => Halt::Broken(Failure::Network),
        _ => Halt::Failed(Failure::Server),
    }
}

pub(crate) fn refusal(status: StatusCode) -> Failure {
    match status.as_u16() {
        404 | 410 => Failure::Missing,
        _ => Failure::Server,
    }
}

pub(crate) fn content_range(headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let value = text(headers, header::CONTENT_RANGE)?;
    let (range, total) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = range.split_once('-')?;
    let (first, last) = (first.trim().parse::<u64>().ok()?, last.trim().parse::<u64>().ok()?);
    let total = total.trim().parse::<u64>().ok();
    (first <= last && total.is_none_or(|total| last < total)).then_some((first, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        headers_of(&pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect())
    }

    #[test]
    fn secrets_stay_with_their_site() {
        let sent = [("Cookie", "a=b"), ("Authorization", "x"), ("Referer", "https://a.example/secret?page"), ("User-Agent", "Odin")];
        let url = |text| Url::parse(text).unwrap();
        let mut same = headers(&sent);
        strip(&mut same, &url("https://a.example/1"), &url("https://a.example/2"));
        assert_eq!(same.len(), 4);
        let mut other = headers(&sent);
        strip(&mut other, &url("https://a.example/1"), &url("https://b.example/2"));
        assert_eq!(text(&other, REFERER).unwrap(), "https://a.example/");
        assert_eq!(other.len(), 2);
        let mut open = headers(&sent);
        strip(&mut open, &url("https://a.example/1"), &url("http://a.example/2"));
        assert_eq!(open.len(), 1);
    }

    #[test]
    fn headers_that_would_break_the_request_are_left_out() {
        let kept = headers(&[("Host", "evil"), ("range", "bytes=5-"), ("bad name", "x"), ("X", "a\r\nb: c"), ("Cookie", "ворон=1")]);
        assert_eq!(kept.len(), 1);
        assert_eq!(text(&kept, COOKIE).unwrap(), "ворон=1");
    }

    #[test]
    fn ranges_are_read_strictly() {
        let range = |value| content_range(&headers(&[("Content-Range", value)]));
        assert_eq!(range("bytes 5-9/10"), Some((5, Some(10))));
        assert_eq!(range("bytes 5-9/*"), Some((5, None)));
        for wrong in ["bytes 5-10/10", "bytes 9-5/10", "5-9/10", "bytes */10", "bytes -1-5/10", "bytes 1-99999999999999999999/*", ""] {
            assert_eq!(range(wrong), None, "{wrong}");
        }
    }
}
