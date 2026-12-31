use std::collections::{BTreeMap, BTreeSet};

use url::Url;

const MOST_KEPT: usize = 500;
const LONGEST_ADDRESS: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieSite {
    pub site: String,
    pub n: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Except(BTreeSet<String>),
    Only(BTreeSet<String>),
}

impl Scope {
    pub fn new<'a>(since: Option<i64>, kept: &[String], pages: impl IntoIterator<Item = (&'a str, i64)>) -> Self {
        let kept: BTreeSet<String> = kept_sites(kept).into_iter().collect();
        match since {
            Some(start) => {
                let visited = pages.into_iter().filter(|(_, time)| *time >= start).filter_map(|(url, _)| site_of_page(url));
                Self::Only(visited.filter(|site| !kept.contains(site)).collect())
            }
            None if kept.is_empty() => Self::All,
            None => Self::Except(kept),
        }
    }

    pub fn takes(&self, host: &str) -> bool {
        match self {
            Self::All => true,
            Self::Except(kept) => site_of(host).is_some_and(|site| !kept.contains(&site)),
            Self::Only(sites) => site_of(host).is_some_and(|site| sites.contains(&site)),
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Only(sites) if sites.is_empty())
    }
}

fn site_of_url(url: &Url) -> Option<String> {
    let host = url.host()?;
    let text = host.to_string();
    let site = match host {
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            psl::domain_str(name).unwrap_or(name).to_owned()
        }
        _ => text,
    };
    (!site.is_empty()).then_some(site)
}

pub(crate) fn site_of_page(url: &str) -> Option<String> {
    let url = Url::parse(url).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
    site_of_url(&url)
}

pub fn site_of(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > LONGEST_ADDRESS {
        return None;
    }
    if text.contains("://") {
        return site_of_page(text);
    }
    site_of_page(&format!("https://{}", text.trim_start_matches('.')))
}

pub fn kept_sites(list: &[String]) -> Vec<String> {
    list.iter().filter(|site| site_of(site).as_deref() == Some(site)).cloned().collect()
}

pub fn keep(list: &[String], text: &str, on: bool) -> Option<(String, Vec<String>)> {
    let site = site_of(text).filter(|site| !on || site.contains('.'))?;
    let mut sites = kept_sites(list);
    sites.retain(|other| *other != site);
    if on {
        sites.push(site.clone());
        sites.drain(..sites.len().saturating_sub(MOST_KEPT));
    }
    Some((site, sites))
}

pub fn cookie_sites<'a>(domains: impl IntoIterator<Item = &'a str>) -> Vec<CookieSite> {
    let mut count = BTreeMap::<String, u64>::new();
    for site in domains.into_iter().filter_map(site_of) {
        *count.entry(site).or_default() += 1;
    }
    let mut sites: Vec<_> = count.into_iter().map(|(site, n)| CookieSite { site, n }).collect();
    sites.sort_by_key(|site| std::cmp::Reverse(site.n));
    sites
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(sites: &[&str]) -> Vec<String> {
        sites.iter().map(|site| (*site).to_owned()).collect()
    }

    #[test]
    fn a_site_is_the_registrable_domain() {
        for (text, site) in [
            ("news.bbc.co.uk", "bbc.co.uk"),
            (".example.com", "example.com"),
            ("https://User@Sub.Example.com:8443/path?q#f", "example.com"),
            ("me.github.io", "me.github.io"),
            ("a.localhost", "a.localhost"),
            ("localhost", "localhost"),
            ("127.0.0.1:80", "127.0.0.1"),
            ("example.com.", "example.com"),
            ("пример.рф", "xn--e1afmkfd.xn--p1ai"),
        ] {
            assert_eq!(site_of(text).as_deref(), Some(site), "{text}");
        }
        for text in ["", "  ", "not an address", "file:///C:/x", "odin://start/", "https://", "...", &"a".repeat(5000)] {
            assert_eq!(site_of(text), None, "{text}");
        }
    }

    #[test]
    fn keeping_a_site_takes_only_addresses() {
        let (site, sites) = keep(&[], " HTTPS://www.Example.com/login ", true).unwrap();
        assert_eq!((site.as_str(), &sites), ("example.com", &list(&["example.com"])));
        assert_eq!(keep(&sites, "example.com", true).unwrap().1, sites);
        assert!(keep(&sites, "example.com", false).unwrap().1.is_empty());
        assert_eq!(keep(&sites, "not an address", true), None);
        assert_eq!(keep(&sites, "word", true), None);
        assert_eq!(kept_sites(&list(&["a.example.com", "", "../..", "example.com", "x y"])), list(&["example.com"]));
        let many: Vec<_> = (0..600).map(|n| format!("site{n}.com")).collect();
        let kept = keep(&many, "last.com", true).unwrap().1;
        assert_eq!((kept.len(), kept.last().map(String::as_str)), (500, Some("last.com")));
    }

    #[test]
    fn a_kept_site_is_outside_of_every_scope() {
        let kept = list(&["kept.com", "damaged entry"]);
        let pages = [("https://www.kept.com/", 100), ("https://a.new.com/", 100), ("https://old.com/", 10), ("file:///C:/new.com", 100), ("nonsense", 100)];
        let part = Scope::new(Some(50), &kept, pages);
        assert_eq!(part, Scope::Only(BTreeSet::from(["new.com".into()])));
        assert!(part.takes("b.new.com") && !part.takes("mail.kept.com") && !part.takes("old.com") && !part.takes(""));
        let whole = Scope::new(None, &kept, pages);
        assert!(whole.takes("old.com") && !whole.takes(".mail.kept.com") && !whole.takes("not a host"));
        assert_eq!(Scope::new(None, &[], []), Scope::All);
        let nothing = Scope::new(Some(500), &[], pages);
        assert!(nothing.is_empty() && !nothing.takes("new.com"));
        assert!(!whole.is_empty() && !Scope::All.is_empty());
    }

    #[test]
    fn cookies_are_counted_by_site() {
        let sites = cookie_sites([".b.com", "www.b.com", "z.com", "a.com", "", "b ad"]);
        let found: Vec<_> = sites.iter().map(|site| (site.site.as_str(), site.n)).collect();
        assert_eq!(found, [("b.com", 2), ("a.com", 1), ("z.com", 1)]);
    }
}
