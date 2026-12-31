use url::{Host, Url};

const TRACKING: [&str; 28] = [
    "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "fbclid", "yclid", "ysclid", "msclkid", "twclid", "ttclid", "igshid", "igsh",
    "mc_eid", "mc_cid", "_openstat", "oly_anon_id", "oly_enc_id", "vero_id", "_hsenc", "_hsmi", "mkt_tok", "ml_subscriber",
    "ml_subscriber_hash", "rb_clickid", "s_cid", "wickedid", "srsltid",
];

pub fn site_of(url: &str) -> String {
    let Ok(url) = Url::parse(url) else {
        return String::new();
    };
    match url.host() {
        Some(Host::Domain(host)) => {
            let host = host.trim_end_matches('.');
            psl::domain_str(host).unwrap_or(host).to_owned()
        }
        Some(address) => address.to_string(),
        None => String::new(),
    }
}

fn tracks(pair: &str) -> bool {
    let name = pair.split('=').next().unwrap_or_default().to_ascii_lowercase();
    name.starts_with("utm_") || TRACKING.contains(&name.as_str())
}

pub fn strip_tracking(url: &str) -> Option<String> {
    let mut url = Url::parse(url).ok()?;
    let query = url.query()?;
    if !query.split('&').any(tracks) {
        return None;
    }
    let kept: Vec<&str> = query.split('&').filter(|pair| !tracks(pair)).collect();
    let kept = kept.join("&");
    url.set_query(Some(kept.as_str()).filter(|query| !query.is_empty()));
    Some(url.into())
}

fn is_local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(host)) => !host.trim_end_matches('.').contains('.') || [".localhost", ".local", ".test"].iter().any(|end| host.ends_with(end)),
        _ => true,
    }
}

pub fn https_version(url: &str) -> Option<String> {
    let mut url = Url::parse(url).ok()?;
    if url.scheme() != "http" || url.port().is_some() || is_local(&url) {
        return None;
    }
    url.set_scheme("https").ok()?;
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_the_registrable_domain() {
        for (url, expected) in [
            ("https://news.bbc.co.uk/x", "bbc.co.uk"),
            ("https://www.example.com.:8080/", "example.com"),
            ("https://odin.github.io/", "odin.github.io"),
            ("https://github.io/", "github.io"),
            ("https://a.b.nowhere/", "b.nowhere"),
            ("http://localhost:80/", "localhost"),
            ("http://192.168.0.1/", "192.168.0.1"),
            ("http://[::1]/", "[::1]"),
            ("https://кто.рф/", "xn--j1ail.xn--p1ai"),
            ("https://user:pass@evil.example/", "evil.example"),
            ("data:text/html,x", ""),
            ("about:blank", ""),
            ("words", ""),
            ("https://./", ""),
        ] {
            assert_eq!(site_of(url), expected, "{url}");
        }
    }

    #[test]
    fn tracking_leaves_addresses_and_nothing_else_changes() {
        let stripped = |url| strip_tracking(url).unwrap_or_default();
        assert_eq!(stripped("https://a.com/?utm_source=x&id=5&FBCLID=1"), "https://a.com/?id=5");
        assert_eq!(stripped("https://a.com/?utm_source=x#top"), "https://a.com/#top");
        assert_eq!(stripped("https://a.com/?q=a%2Bb+c&gclid=1"), "https://a.com/?q=a%2Bb+c");
        for same in ["https://a.com/?q=a%2Bb+c&empty", "https://a.com/#?utm_source=x", "https://a.com/", "words?utm_a=1", "https://a.com/?"] {
            assert_eq!(strip_tracking(same), None, "{same}");
        }
    }

    #[test]
    fn plain_addresses_become_encrypted_unless_they_are_local() {
        assert_eq!(https_version("http://example.com/x?y#z").as_deref(), Some("https://example.com/x?y#z"));
        for same in [
            "http://localhost/", "http://router/", "http://a.localhost/", "http://nas.local/", "http://a.test/", "http://192.168.0.1/", "http://[::1]/",
            "http://example.com:8080/", "https://example.com/", "ws://example.com/", "words",
        ] {
            assert_eq!(https_version(same), None, "{same}");
        }
    }
}
