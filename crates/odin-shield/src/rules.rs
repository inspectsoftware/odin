use std::fs::File;
use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adblock::lists::ParseOptions;
use adblock::resources::{PermissionMask, Resource};
use adblock::{Engine, FilterSet};

const MAGIC: [u8; 8] = *b"ODINSHL1";
const HEAD: usize = 48;
const LARGEST_FILE: u64 = 256 << 20;
const FRESH: Duration = Duration::from_secs(3 * 24 * 60 * 60);
const FRESH_WHEN_INCOMPLETE: Duration = Duration::from_secs(60 * 60);
const UBLOCK_TRUST: PermissionMask = PermissionMask::from_bits(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lists {
    Ads,
    AdsAndCookieBanners,
}

impl Lists {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ads => "ads",
            Self::AdsAndCookieBanners => "full",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Ads, Self::AdsAndCookieBanners].into_iter().find(|kind| kind.name() == name)
    }

    pub fn file(self, folder: &Path) -> PathBuf {
        folder.join(format!("shield-{}.bin", self.name()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub built: u64,
    pub incomplete: bool,
    pub fingerprint: u64,
}

pub struct Rules {
    pub(crate) engine: Engine,
    pub(crate) stamp: Stamp,
}

pub(crate) struct ListText {
    pub text: String,
    pub trusted: bool,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub(crate) fn write_atomically(file: &Path, parts: &[&[u8]]) -> io::Result<()> {
    let mut beside = file.as_os_str().to_owned();
    beside.push(".tmp");
    let write = || {
        let mut target = File::create(&beside)?;
        parts.iter().try_for_each(|part| target.write_all(part))?;
        drop(target);
        std::fs::rename(&beside, file)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&beside);
    })
}

pub(crate) fn read_limited(file: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(file).ok()?;
    let length = file.metadata().ok()?.len();
    let mut bytes = Vec::with_capacity(usize::try_from(length.min(limit)).ok()?);
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

pub(crate) fn readable_resources(json: &[u8]) -> Vec<Resource> {
    let entries: Vec<serde_json::Value> = serde_json::from_slice(json).unwrap_or_default();
    entries.into_iter().filter_map(|entry| serde_json::from_value(entry).ok()).collect()
}

fn compiled(lists: Vec<ListText>) -> Option<Engine> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut set = FilterSet::new(false);
        for ListText { text, trusted } in lists {
            let permissions = if trusted { UBLOCK_TRUST } else { PermissionMask::default() };
            set.add_filter_list(text, ParseOptions { permissions, ..ParseOptions::default() });
        }
        Engine::new_with_filter_set(set)
    }))
    .ok()
}

fn number(bytes: &[u8], place: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(place..place + 8)?.try_into().ok()?))
}

fn head(stamp: &Stamp, resources: &[u8]) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    head[..8].copy_from_slice(&MAGIC);
    let numbers = [stamp.built, stamp.incomplete.into(), stamp.fingerprint, resources.len() as u64];
    head[8..40].copy_from_slice(numbers.map(u64::to_le_bytes).as_flattened());
    let check = seahash::hash(&head[..40]) ^ seahash::hash(resources);
    head[40..].copy_from_slice(&check.to_le_bytes());
    head
}

fn split(bytes: &[u8]) -> Option<(Stamp, &[u8], &[u8])> {
    let (found, rest) = bytes.split_at_checked(HEAD)?;
    let stamp = Stamp { built: number(found, 8)?, incomplete: number(found, 16)? != 0, fingerprint: number(found, 24)? };
    let (resources, engine) = rest.split_at_checked(usize::try_from(number(found, 32)?).ok()?)?;
    (head(&stamp, resources) == found).then_some((stamp, resources, engine))
}

pub(crate) fn write(file: &Path, lists: Vec<ListText>, resources: &[u8], stamp: &Stamp) -> io::Result<()> {
    let engine = compiled(lists).ok_or_else(|| io::Error::other("the lists could not be compiled"))?.serialize();
    write_atomically(file, &[&head(stamp, resources), resources, &engine])
}

#[cfg(feature = "build")]
pub(crate) fn renew(file: &Path, stamp: &Stamp) -> bool {
    let Some(bytes) = read_limited(file, LARGEST_FILE) else {
        return false;
    };
    let Some((old, resources, engine)) = split(&bytes) else {
        return false;
    };
    old.fingerprint == stamp.fingerprint
        && Engine::default().deserialize(engine).is_ok()
        && write_atomically(file, &[&head(stamp, resources), resources, engine]).is_ok()
}

pub fn compile(folder: &Path, kind: Lists, texts: Vec<String>) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let lists = texts.into_iter().map(|text| ListText { text, trusted: true }).collect();
    write(&kind.file(folder), lists, b"[]", &Stamp { built: now(), ..Stamp::default() })
}

impl Rules {
    pub fn read(folder: &Path, kind: Lists) -> Option<Self> {
        let bytes = read_limited(&kind.file(folder), LARGEST_FILE)?;
        let (stamp, resources, rules) = split(&bytes)?;
        let mut engine = Engine::default();
        engine.deserialize(rules).ok()?;
        engine.use_resources(readable_resources(resources));
        Some(Self { engine, stamp })
    }

    pub fn from_text(text: &str) -> Self {
        let lists = vec![ListText { text: text.to_owned(), trusted: true }];
        Self { engine: compiled(lists).unwrap_or_default(), stamp: Stamp { built: now(), ..Stamp::default() } }
    }

    pub fn is_old(&self) -> bool {
        self.fresh_for().is_zero()
    }

    pub fn fresh_for(&self) -> Duration {
        let limit = if self.stamp.incomplete { FRESH_WHEN_INCOMPLETE } else { FRESH };
        let age = now().checked_sub(self.stamp.built).map(Duration::from_secs);
        age.and_then(|age| limit.checked_sub(age)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Decision, Kind, Request, Settings, Shield};
    use std::fmt::Write as _;
    use std::hint::black_box;
    use std::time::Instant;

    fn realistic_list() -> String {
        let mut text = String::from("! Title: generated\n");
        for n in 0..70_000 {
            let _ = writeln!(text, "||tracker{n}.site{}.example^$third-party", n % 900);
        }
        for n in 0..12_000 {
            let _ = writeln!(text, "/ads{n}/banner-\n-ad-{n}x250.\n&zone{n}=\n||cdn{n}.example/*/promo/*.js$script,domain=page{n}.example|news.example");
            let _ = writeln!(text, "@@||tracker{n}.site{}.example/player$domain=page{n}.example", n % 900);
        }
        for n in 0..400 {
            let _ = writeln!(text, "/^https?:\\/\\/[a-z]{{8,15}}\\.top{n}\\/[0-9]{{4}}\\//$script,third-party,domain=page{n}.example");
        }
        for n in 0..20 {
            let _ = writeln!(text, "/^https?:\\/\\/[a-z]{{8,15}}\\.any{n}\\/[0-9]{{4}}\\//$script,third-party");
        }
        for n in 0..20_000 {
            let _ = writeln!(text, "##.ad-box-{n}\n###ad_{n}\nsite{n}.example##.promo > div:nth-child({n})");
        }
        for n in 0..3_000 {
            let _ = writeln!(text, "##div[data-ad-{n}]\npage{n}.example##+js(set, ad{n}, false)");
        }
        text
    }

    #[test]
    fn decisions_are_quick_and_the_file_is_read_fast() {
        let folder = std::env::temp_dir().join(format!("odin-shield-speed-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let start = Instant::now();
        let lists = vec![ListText { text: realistic_list(), trusted: true }];
        let resource = r#"{"name":"r","aliases":[],"kind":{"mime":"application/javascript"},"content":"KGZ1bmN0aW9uKCl7fSkoKTs="}"#;
        let resources = format!("[{}]", vec![resource; 12_000].join(","));
        write(&Lists::Ads.file(&folder), lists, resources.as_bytes(), &Stamp { built: now(), ..Stamp::default() }).unwrap();
        println!("built in {:?}, {} KB", start.elapsed(), std::fs::metadata(Lists::Ads.file(&folder)).unwrap().len() / 1024);
        let start = Instant::now();
        let rules = Rules::read(&folder, Lists::Ads).unwrap();
        println!("read in {:?}", start.elapsed());
        std::fs::remove_dir_all(&folder).unwrap();

        let mut shield = Shield::new(Settings::default(), 0);
        shield.use_rules(rules);
        let urls: Vec<String> = (0..5_000)
            .map(|n| match n % 5 {
                0 => format!("https://tracker{n}.site{}.example/collect?id={n}&page=https%3A%2F%2Fnews.example%2Farticle", n % 900),
                1 => format!("https://static.news.example/assets/js/chunk-{n:08x}.min.js?v=20261231"),
                2 => format!("https://images.media{n}.example/photos/2026/12/31/{n}/large/picture-{n}x250.webp"),
                3 => format!("https://api.news.example/v2/articles/{n}/comments?limit=20&offset={n}&sort=new&token=eyJhbGciOiJIUzI1NiJ9"),
                _ => format!("https://fonts.cdn{n}.example/s/inter/v13/{n}.woff2"),
            })
            .collect();
        let round = |shield: &mut Shield| {
            let mut slowest = Duration::ZERO;
            let start = Instant::now();
            for url in &urls {
                let one = Instant::now();
                let request = Request { url, page: "https://news.example/article/1", referrer: None, kind: Kind::Script, method: "GET", private: false };
                black_box(shield.check(Some(1), &request) == Decision::Block);
                slowest = slowest.max(one.elapsed());
            }
            (start.elapsed() / urls.len() as u32, slowest)
        };
        let (first, second) = (round(&mut shield), round(&mut shield));
        println!("check, average and slowest: {first:?} the first time, {second:?} after that");
        assert_eq!(shield.blocked_in(1), 1_000);
        assert!(second.0 < Duration::from_millis(1));

        let start = Instant::now();
        let cosmetics = shield.cosmetics("https://site7.example/", "https://site7.example/", false);
        println!("cosmetics: {:?}, {} KB of css", start.elapsed(), cosmetics.css.len() / 1024);
        assert!(cosmetics.css.contains(".promo > div:nth-child(7)"));
    }

    #[test]
    fn old_rules_are_recognised() {
        let aged = |built, incomplete| Rules { engine: Engine::default(), stamp: Stamp { built, incomplete, fingerprint: 0 } }.is_old();
        let day = 24 * 60 * 60;
        assert!(!aged(now(), false) && !aged(now() - 2 * day, false) && aged(now() - 4 * day, false));
        assert!(!aged(now() - 60, true) && aged(now() - day, true));
        assert!(aged(now() + day, false), "the clock was wrong");
    }
}
