use url::Url;

pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
}

const fn engine(id: &'static str, name: &'static str, url: &'static str) -> Engine {
    Engine { id, name, url }
}

pub const ENGINES: [Engine; 9] = [
    engine("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    engine("brave", "Brave Search", "https://search.brave.com/search?q=%s"),
    engine("startpage", "Startpage", "https://www.startpage.com/sp/search?query=%s"),
    engine("google", "Google", "https://www.google.com/search?q=%s"),
    engine("bing", "Bing", "https://www.bing.com/search?q=%s"),
    engine("yandex", "Yandex", "https://yandex.com/search/?text=%s"),
    engine("qwant", "Qwant", "https://www.qwant.com/?q=%s"),
    engine("ecosia", "Ecosia", "https://www.ecosia.org/search?q=%s"),
    engine("perplexity", "Perplexity", "https://www.perplexity.ai/search/new?q=%s"),
];

pub fn engine_by_id(id: &str) -> &'static Engine {
    ENGINES.iter().find(|engine| engine.id == id).unwrap_or(&ENGINES[0])
}

pub fn find(text: &str, address: &str) -> Option<Url> {
    let words: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    Url::parse(&address.replace("%s", &words)).ok()
}

fn is_local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok()
}

fn looks_like_host(host: &str) -> bool {
    if is_local(host) {
        return true;
    }
    let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
    labels.len() > 1
        && labels.iter().all(|label| !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_'))
        && labels.last().is_some_and(|last| last.chars().count() > 1 && last.chars().all(char::is_alphabetic) || last.starts_with("xn--"))
}

fn local_file(text: &str) -> Option<Url> {
    let mut start = text.chars();
    let drive = start.next()?.is_ascii_alphabetic() && start.next()? == ':' && matches!(start.next()?, '\\' | '/');
    drive.then(|| Url::from_file_path(text).ok())?
}

pub fn openable(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let fine = match url.scheme() {
        "http" | "https" | "blob" => true,
        "file" => url.host_str().is_none(),
        "data" => url.path().starts_with("image/"),
        _ => url.as_str() == "about:blank",
    };
    fine.then_some(url)
}

pub fn resolve(input: &str, search: &str) -> Option<Url> {
    let text = input.trim();
    if text.is_empty() || text.starts_with("\\\\") {
        return None;
    }
    if let Some(url) = local_file(text) {
        return Some(url);
    }
    let lower = text.to_ascii_lowercase();
    if lower == "about:blank" || lower.starts_with("file:") {
        return openable(text);
    }
    if ["http://", "https://"].iter().any(|scheme| lower.starts_with(scheme))
        && let Ok(url) = Url::parse(text)
    {
        return Some(url);
    }
    let authority = text.split(['/', '?', '#']).next().unwrap_or_default();
    if !text.contains(char::is_whitespace) && !authority.contains('@') {
        let host = match authority.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => host,
            _ => authority,
        };
        if looks_like_host(host) {
            let scheme = if is_local(host) { "http" } else { "https" };
            if let Ok(url) = Url::parse(&format!("{scheme}://{text}")) {
                return Some(url);
            }
        }
    }
    find(text, search)
}

pub fn is_address(text: &str) -> bool {
    resolve(text, "").is_some()
}

pub fn from_command_line(text: &str) -> String {
    let path = std::path::Path::new(text);
    if path.exists()
        && let Ok(path) = std::path::absolute(path)
        && let Ok(url) = Url::from_file_path(path)
    {
        return url.into();
    }
    text.to_owned()
}

pub fn without_password(mut url: Url) -> Url {
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url
}

pub fn site(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(host.strip_prefix("www.").filter(|rest| rest.contains('.')).unwrap_or(host).to_owned())
}

pub fn parts(text: &str) -> (String, String) {
    let Ok(url) = Url::parse(text) else {
        return (String::new(), text.to_owned());
    };
    match (url.scheme(), site(text)) {
        ("http" | "https", Some(mut host)) => {
            if let Some(port) = url.port() {
                host.push_str(&format!(":{port}"));
            }
            let rest = &url[url::Position::BeforePath..];
            (host, if rest == "/" { String::new() } else { rest.to_owned() })
        }
        _ => (String::new(), text.to_owned()),
    }
}

pub fn short(url: &str) -> String {
    let (host, rest) = parts(url);
    host + &rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(text: &str) -> String {
        resolve(text, engine_by_id("duckduckgo").url).map(String::from).unwrap_or_default()
    }

    #[test]
    fn addresses_open_and_words_are_searched() {
        assert_eq!(go("example.com"), "https://example.com/");
        assert_eq!(go(" https://example.com/a b "), "https://example.com/a%20b");
        assert_eq!(go("example.com:8080/x?y#z"), "https://example.com:8080/x?y#z");
        assert_eq!(go("localhost:3000"), "http://localhost:3000/");
        assert_eq!(go("127.0.0.1"), "http://127.0.0.1/");
        assert_eq!(go("пример.рф"), "https://xn--e1afmkfd.xn--p1ai/");
        assert_eq!(go("huginn & muninn"), "https://duckduckgo.com/?q=huginn+%26+muninn");
        assert_eq!(go("3.14"), "https://duckduckgo.com/?q=3.14");
        assert_eq!(go("what?"), "https://duckduckgo.com/?q=what%3F");
        assert_eq!(go("me@example.com"), "https://duckduckgo.com/?q=me%40example.com");
        assert_eq!(go("javascript:alert(1)"), "https://duckduckgo.com/?q=javascript%3Aalert%281%29");
        assert_eq!(go("   "), "");
        assert_eq!(go("example.com/@odin"), "https://example.com/@odin");
        assert_eq!(go("C:\\a b\\ravens.html"), "file:///C:/a%20b/ravens.html");
        assert_eq!(go("file:///C:/ravens.html"), "file:///C:/ravens.html");
        assert_eq!(go("\\\\server\\share"), "");
        assert_eq!(go("file://server/share"), "");
    }

    #[test]
    fn every_engine_works_and_yandex_is_there() {
        for engine in &ENGINES {
            assert!(resolve("a b", engine.url).unwrap().as_str().contains("a+b"));
        }
        assert_eq!(engine_by_id("yandex").name, "Yandex");
        assert_eq!(engine_by_id("gone").id, "duckduckgo");
    }

    #[test]
    fn addresses_are_shown_short() {
        assert_eq!(site("https://www.com/").as_deref(), Some("www.com"));
        assert_eq!(site("https://www.www.example.com/").as_deref(), Some("www.example.com"));
        assert_eq!(short("https://www.example.com/"), "example.com");
        assert_eq!(short("https://example.com/a/"), "example.com/a/");
        assert_eq!(short("https://bank.example:pass@evil.example/x"), "evil.example/x");
        assert_eq!(short("odin://history"), "odin://history");
        assert_eq!(site("https://www.example.com/a").as_deref(), Some("example.com"));
        assert_eq!(site("data:text/html,x"), None);
        assert_eq!(parts("http://localhost:81/a?b"), ("localhost:81".into(), "/a?b".into()));
        let url = Url::parse("https://a:b@example.com/").unwrap();
        assert_eq!(without_password(url).as_str(), "https://example.com/");
    }

    #[test]
    fn words_are_no_address() {
        for address in ["example.com", "localhost:81/a", "https://example.com/", "127.0.0.1"] {
            assert!(is_address(address), "{address}");
        }
        for words in ["raven", "two ravens", "what is example.com", ""] {
            assert!(!is_address(words), "{words}");
        }
    }

    #[test]
    fn only_safe_addresses_open_from_links_and_lists() {
        for fine in ["https://example.com/", "data:image/png;base64,AA==", "blob:https://example.com/1", "file:///C:/a.html", "about:blank"] {
            assert!(openable(fine).is_some(), "{fine}");
        }
        for wrong in ["javascript:alert(1)", "data:text/html,x", "file://server/a", "mailto:a@example.com", "tel:1", "words", "about:config"] {
            assert!(openable(wrong).is_none(), "{wrong}");
        }
    }
}
