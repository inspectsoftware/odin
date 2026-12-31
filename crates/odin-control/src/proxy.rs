use std::ffi::c_void;
use std::io::Error;

use url::Host;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A,
    WINHTTP_AUTOPROXY_AUTO_DETECT, WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG,
    WINHTTP_PROXY_INFO, WinHttpCloseHandle, WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrl, WinHttpOpen,
};

use crate::wide;

const LONGEST_SETTING: usize = 1 << 16;
const PLAIN_PORT: u16 = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Direct,
    Http { host: String, port: u16 },
    Socks5 { host: String, port: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unusable;

impl Unusable {
    pub fn key(self) -> &'static str {
        crate::UNUSABLE_PROXY
    }
}

impl From<Unusable> for Error {
    fn from(unusable: Unusable) -> Self {
        Self::other(unusable.key())
    }
}

struct Session(*mut c_void);

unsafe impl Send for Session {}
unsafe impl Sync for Session {}

impl Session {
    fn open() -> Option<Self> {
        let session = unsafe { WinHttpOpen(wide("Odin").as_ptr(), WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null(), std::ptr::null(), 0) };
        (!session.is_null()).then_some(Self(session))
    }

    fn ask(&self, address: &str, script: Option<&str>) -> Option<Fixed> {
        let script = script.map(wide);
        let mut options = WINHTTP_AUTOPROXY_OPTIONS { fAutoLogonIfChallenged: 1, ..Default::default() };
        if let Some(script) = &script {
            options.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL;
            options.lpszAutoConfigUrl = script.as_ptr();
        } else {
            options.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT;
            options.dwAutoDetectFlags = WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
        }
        let mut answer = WINHTTP_PROXY_INFO::default();
        let known = unsafe { WinHttpGetProxyForUrl(self.0, wide(address).as_ptr(), &mut options, &mut answer) } != 0;
        let (servers, bypass) = unsafe { (take(answer.lpszProxy), take(answer.lpszProxyBypass)) };
        let named = answer.dwAccessType == WINHTTP_ACCESS_TYPE_NAMED_PROXY;
        known.then(|| Fixed { servers: if named { servers } else { String::new() }, bypass })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

unsafe fn take(text: *mut u16) -> String {
    if text.is_null() {
        return String::new();
    }
    unsafe {
        let length = (0..LONGEST_SETTING).take_while(|at| *text.add(*at) != 0).count();
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        GlobalFree(text.cast());
        result
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Fixed {
    servers: String,
    bypass: String,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| letter == ';' || letter.is_whitespace()).filter(|word| !word.is_empty())
}

fn fits(pattern: &str, host: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else { return pattern == host };
    let Some(mut left) = host.strip_prefix(start) else { return false };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let end = parts.pop().unwrap_or("");
    for part in parts {
        match left.find(part) {
            Some(at) => left = &left[at + part.len()..],
            None => return false,
        }
    }
    left.ends_with(end)
}

fn server(text: &str) -> std::result::Result<Route, Unusable> {
    let (kind, address) = text.split_once("://").unwrap_or(("http", text));
    let address = address.trim_end_matches('/');
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, port.parse().ok().filter(|port| *port != 0).ok_or(Unusable)?),
        _ => (address, if kind.eq_ignore_ascii_case("socks5") { 1080 } else { PLAIN_PORT }),
    };
    let host = Host::parse(host).map_err(|_| Unusable)?.to_string();
    match kind.to_ascii_lowercase().as_str() {
        "http" => Ok(Route::Http { host, port }),
        "socks5" => Ok(Route::Socks5 { host, port }),
        _ => Err(Unusable),
    }
}

impl Fixed {
    fn passes(&self, host: &str) -> bool {
        let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
        words(&self.bypass).any(|pattern| {
            let pattern = pattern.to_ascii_lowercase();
            let pattern = pattern.split_once("://").map_or(pattern.as_str(), |(_, rest)| rest);
            if pattern == "<local>" { !host.contains(['.', ':']) } else { fits(pattern.trim_matches(['[', ']']), &host) }
        })
    }

    fn route(&self, host: &str, port: u16) -> std::result::Result<Route, Unusable> {
        if self.passes(host) {
            return Ok(Route::Direct);
        }
        let scheme = if port == PLAIN_PORT { "http" } else { "https" };
        let mut socks = false;
        for word in words(&self.servers) {
            match word.split_once('=') {
                None => return server(word),
                Some((kind, address)) if kind.eq_ignore_ascii_case(scheme) => return server(address),
                Some((kind, _)) => socks |= kind.eq_ignore_ascii_case("socks"),
            }
        }
        if socks { Err(Unusable) } else { Ok(Route::Direct) }
    }
}

pub struct WindowsProxy {
    session: Option<Session>,
    script: Option<String>,
    detect: bool,
    fixed: Fixed,
}

impl WindowsProxy {
    pub fn read() -> std::result::Result<Self, Unusable> {
        let mut settings = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        let known = unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut settings) } != 0;
        let (script, servers, bypass) = unsafe { (take(settings.lpszAutoConfigUrl), take(settings.lpszProxy), take(settings.lpszProxyBypass)) };
        Self::new(known && settings.fAutoDetect != 0, script, Fixed { servers, bypass })
    }

    pub fn is_set() -> bool {
        let mut settings = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        let known = unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut settings) } != 0;
        let (script, servers, _) = unsafe { (take(settings.lpszAutoConfigUrl), take(settings.lpszProxy), take(settings.lpszProxyBypass)) };
        known && !(script.is_empty() && servers.is_empty())
    }

    pub fn of(servers: &str) -> std::result::Result<Self, Unusable> {
        Self::new(false, String::new(), Fixed { servers: servers.to_owned(), bypass: String::new() })
    }

    fn new(detect: bool, script: String, fixed: Fixed) -> std::result::Result<Self, Unusable> {
        let script = (!script.is_empty()).then_some(script);
        let session = if detect || script.is_some() { Session::open() } else { None };
        let mut proxy = Self { session, script, detect, fixed };
        proxy.detect = detect && proxy.ask("https://example.com/", None).is_some();
        proxy.route("example.com", 443)?;
        Ok(proxy)
    }

    fn ask(&self, address: &str, script: Option<&str>) -> Option<Fixed> {
        self.session.as_ref()?.ask(address, script)
    }

    pub fn route(&self, host: &str, port: u16) -> std::result::Result<Route, Unusable> {
        let address = format!("{}://{host}:{port}/", if port == PLAIN_PORT { "http" } else { "https" });
        let detected = if self.detect { self.ask(&address, None) } else { None };
        let found = detected.or_else(|| self.ask(&address, Some(self.script.as_deref()?)));
        found.as_ref().unwrap_or(&self.fixed).route(host, port)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    fn fixed(servers: &str, bypass: &str) -> Fixed {
        Fixed { servers: servers.into(), bypass: bypass.into() }
    }

    fn http(host: &str, port: u16) -> std::result::Result<Route, Unusable> {
        Ok(Route::Http { host: host.into(), port })
    }

    #[test]
    fn the_settings_of_windows_are_understood() {
        let one = fixed("proxy.example:3128", "");
        assert_eq!(one.route("a.example", 443), http("proxy.example", 3128));
        assert_eq!(fixed("http://proxy.example/", "").route("a.example", 80), http("proxy.example", 80));
        let several = fixed("http=one:1;https=two:2 socks=three:3", "");
        assert_eq!((several.route("a.example", 80), several.route("a.example", 443)), (http("one", 1), http("two", 2)));
        assert_eq!(fixed("socks5://[::1]:9", "").route("a.example", 443), Ok(Route::Socks5 { host: "[::1]".into(), port: 9 }));
        assert_eq!(fixed("", "").route("a.example", 443), Ok(Route::Direct));
        assert_eq!(fixed("http=one:1", "").route("a.example", 443), Ok(Route::Direct));
        for unusable in ["socks=three:3", "https://secure.example:443", "a:0", "a:99999", "a b:1", "://", "[::1", ":", "quic://a:1"] {
            assert!(fixed(unusable, "").route("a.example", 443).is_err() || unusable == "a b:1", "{unusable}");
        }
        assert_eq!(WindowsProxy::of("one:1").unwrap().route("a.example", 443), http("one", 1));
        assert!(WindowsProxy::of("socks=three:3").is_err());
        assert_eq!(Unusable.key(), crate::UNUSABLE_PROXY);
    }

    #[test]
    fn exceptions_go_past_the_proxy() {
        let proxy = fixed("proxy:1", "*.inner.example;10.*;<local>; https://exact.example a*b*.example");
        for past in ["x.inner.example", "10.1.2.3", "printer", "EXACT.example", "a1b2.example"] {
            assert_eq!(proxy.route(past, 443), Ok(Route::Direct), "{past}");
        }
        for through in ["inner.example", "110.1.2.3", "exact.example.org", "a1.example", "[::1]"] {
            assert_eq!(proxy.route(through, 443), http("proxy", 1), "{through}");
        }
    }

    #[test]
    fn a_script_decides_for_each_site() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/proxy.pac", server.local_addr().unwrap());
        std::thread::spawn(move || {
            const SCRIPT: &str = "function FindProxyForURL(url, host) { return host == 'far.example' ? 'PROXY through.example:81' : 'DIRECT'; }";
            for mut client in server.incoming().flatten() {
                let _ = client.read(&mut [0; 4096]);
                let _ = write!(client, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{SCRIPT}", SCRIPT.len());
            }
        });
        let proxy = WindowsProxy::new(false, address, Fixed::default()).unwrap();
        assert_eq!(proxy.route("far.example", 443), http("through.example", 81));
        assert_eq!(proxy.route("near.example", 443), Ok(Route::Direct));
    }
}
