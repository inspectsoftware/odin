use url::{Host, Url};

pub fn is_page(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "file"))
}

pub fn site_of(address: &str) -> String {
    let Ok(url) = Url::parse(address) else {
        return String::new();
    };
    match url.host() {
        Some(Host::Domain(host)) => psl::domain_str(host).unwrap_or(host).to_owned(),
        Some(host) => host.to_string(),
        None => String::new(),
    }
}

pub fn host_of(address: &str) -> Option<String> {
    Url::parse(address).ok()?.host_str().filter(|host| !host.is_empty()).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_the_domain_somebody_registered() {
        for (address, site) in [
            ("https://news.bbc.co.uk/a?b", "bbc.co.uk"),
            ("https://ravens.github.io/", "ravens.github.io"),
            ("http://127.0.0.1:8080/", "127.0.0.1"),
            ("http://[::1]/", "[::1]"),
            ("http://localhost:3000/", "localhost"),
            ("about:blank", ""),
            ("nothing", ""),
        ] {
            assert_eq!(site_of(address), site, "{address}");
        }
    }
}
