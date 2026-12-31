use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use data_url::DataUrl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

pub const CHOOSER_PANEL: &str = "player";
pub const OWN_PANEL: &str = "player-own";
pub const OWN_SERVICE: &str = "own";
pub const SETTLE: Duration = Duration::from_millis(200);
pub const ANSWER_WAIT: Duration = Duration::from_secs(2);
pub const COVER_LIMIT: usize = 1_000_000;

const ANSWER_LIMIT: usize = COVER_LIMIT + 50_000;
const ADDRESS_LIMIT: usize = 2000;
const LONGEST: f64 = 1e6;
const COVER_TYPES: [&str; 5] = ["image/png", "image/jpeg", "image/webp", "image/gif", "image/avif"];

pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub icon: Option<&'static str>,
    pub locked: bool,
    pub note: Option<&'static str>,
}

const fn service(id: &'static str, name: &'static str, url: &'static str) -> Service {
    Service { id, name, url, icon: Some(id), locked: false, note: None }
}

const NOT_TRIED: Option<&str> = Some("Not tried with Odin yet.");

pub const SERVICES: &[Service] = &[
    service("youtubemusic", "YouTube Music", "https://music.youtube.com/"),
    Service {
        note: Some("Asks you to sign in before it plays."),
        ..service("soundcloud", "SoundCloud", "https://soundcloud.com/")
    },
    service("bandcamp", "Bandcamp", "https://bandcamp.com/"),
    Service {
        note: Some("Short previews until you sign in. If a page stays empty, turn off protection for the site."),
        ..service("deezer", "Deezer", "https://www.deezer.com/")
    },
    Service { icon: None, note: NOT_TRIED, ..service("yandexmusic", "Yandex Music", "https://music.yandex.ru/") },
    Service { icon: Some("vk"), note: NOT_TRIED, ..service("vkmusic", "VK Music", "https://vk.com/audio") },
    Service {
        locked: true,
        note: Some("You can look around, but songs do not play."),
        ..service("spotify", "Spotify", "https://open.spotify.com/")
    },
    Service {
        locked: true,
        note: Some("Previews of songs only."),
        ..service("applemusic", "Apple Music", "https://music.apple.com/")
    },
    Service { locked: true, note: Some("Full songs do not play."), ..service("tidal", "Tidal", "https://tidal.com/") },
];

fn web(address: &str) -> Option<Url> {
    Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https"))
}

fn site(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

fn typed_address(text: &str) -> Option<Url> {
    let text = text.trim();
    if !text.contains('.') || text.len() > ADDRESS_LIMIT {
        return None;
    }
    let url = match web(text) {
        Some(url) => url,
        None => web(&format!("https://{text}")).filter(|url| url.host_str().is_some_and(|host| host.contains('.')))?,
    };
    (url.as_str().len() <= ADDRESS_LIMIT).then_some(url)
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PlayerSettings {
    pub service: String,
    pub address: String,
}

#[derive(Clone, Copy)]
pub enum Panel<'a> {
    Chooser,
    Service(&'static Service),
    Own(&'a str),
}

impl Panel<'_> {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Chooser => CHOOSER_PANEL,
            Self::Service(service) => service.id,
            Self::Own(_) => OWN_PANEL,
        }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Chooser => None,
            Self::Service(service) => Some(service.url),
            Self::Own(url) => Some(url),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Self::Chooser => String::new(),
            Self::Service(service) => service.name.into(),
            Self::Own(url) => web(url).as_ref().map(site).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelChange {
    pub settings: PlayerSettings,
    pub closes: Option<&'static str>,
}

impl PlayerSettings {
    pub fn panel(&self) -> Panel<'_> {
        if self.service == OWN_SERVICE && web(&self.address).is_some() {
            return Panel::Own(&self.address);
        }
        SERVICES.iter().find(|service| service.id == self.service).map_or(Panel::Chooser, Panel::Service)
    }

    pub fn choose(&self, service: &str, address: &str) -> Option<PanelChange> {
        let address = if service == OWN_SERVICE {
            typed_address(address)?.into()
        } else {
            SERVICES.iter().find(|known| known.id == service)?;
            self.address.clone()
        };
        let settings = Self { service: service.into(), address };
        let (before, next) = (self.panel(), settings.panel());
        let closes = !matches!(before, Panel::Chooser) && before.url() != next.url();
        Some(PanelChange { closes: closes.then_some(before.id()), settings })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Look,
    Toggle,
    Next,
    Previous,
    Seek(f64),
    Volume(f64),
}

pub fn media_script(command: Command) -> String {
    let (name, value) = match command {
        Command::Toggle => ("toggle", None),
        Command::Next => ("nexttrack", None),
        Command::Previous => ("previoustrack", None),
        Command::Seek(time) if time.is_finite() => ("seek", Some(time.clamp(0.0, LONGEST))),
        Command::Volume(volume) if volume.is_finite() => ("volume", Some(volume.clamp(0.0, 1.0))),
        Command::Look | Command::Seek(_) | Command::Volume(_) => ("", None),
    };
    let media = include_str!("media.js").trim_end();
    let value = json!(value);
    format!("(() => {{ try {{ return JSON.stringify({media}('{name}', {value})); }} catch {{ return 'null'; }} }})()")
}

pub fn hook_script(own_service: bool) -> String {
    format!("{}({own_service});", include_str!("hook.js").trim_end())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub time: f64,
    pub duration: Option<f64>,
    pub volume: Option<f64>,
    pub next: bool,
    pub previous: bool,
    pub toggle: bool,
}

impl Track {
    fn looks_like(&self, other: &Self) -> bool {
        *self == Self { time: self.time, volume: self.volume, ..other.clone() }
    }
}

fn tidy(text: &str, max: usize) -> String {
    text.trim().chars().take(max).map(|sign| if sign.is_control() { ' ' } else { sign }).collect()
}

fn page_title(title: &str) -> String {
    let is_mark = |sign: char| sign.is_whitespace() || matches!(sign, '▶' | '►' | '⏵' | '\u{fe0e}' | '\u{fe0f}');
    tidy(title.trim_start_matches(is_mark), 200)
}

fn read_answer(answer: &str, page: &Page) -> Option<(Track, String)> {
    if answer.len() > ANSWER_LIMIT {
        return None;
    }
    let found: Value = serde_json::from_str(answer).ok()?;
    found.as_object()?;
    let text = |key: &str| found[key].as_str().unwrap_or_default();
    let yes = |key: &str| found[key].as_bool().unwrap_or(false);
    let number = |key: &str, max: f64| found[key].as_f64().map(|value| value.clamp(0.0, max));
    let title = tidy(text("title"), 200);
    let toggle = yes("toggle");
    let track = Track {
        title: if title.is_empty() { page_title(page.title) } else { title },
        artist: tidy(text("artist"), 120),
        playing: yes("playing") || (!toggle && page.audible),
        time: number("time", LONGEST).unwrap_or_default(),
        duration: number("duration", LONGEST),
        volume: number("volume", 1.0),
        next: yes("next"),
        previous: yes("previous"),
        toggle,
    };
    Some((track, text("art").into()))
}

#[derive(Clone, Copy, Debug)]
pub struct Page<'a> {
    pub title: &'a str,
    pub audible: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Place {
    pub private: bool,
    pub panel: bool,
}

struct Source {
    place: Place,
    site: String,
    heard: Instant,
    track: Option<Track>,
    art: String,
    cover: Option<(u64, Arc<[u8]>)>,
}

#[derive(Clone, Copy, Debug)]
pub struct NowPlaying<'a> {
    pub source: u64,
    pub track: &'a Track,
    pub site: &'a str,
    pub panel: bool,
    pub cover: Option<&'a (u64, Arc<[u8]>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub changed: bool,
    pub cover: Option<CoverJob>,
}

#[derive(Default)]
pub struct Player {
    sources: HashMap<u64, Source>,
    covers: u64,
}

impl Player {
    pub fn heard(&mut self, source: u64, place: Place, address: &str, now: Instant) -> bool {
        let Some(url) = Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https" | "file")) else {
            return false;
        };
        let known = self.sources.entry(source).or_insert_with(|| Source {
            place,
            site: String::new(),
            heard: now,
            track: None,
            art: String::new(),
            cover: None,
        });
        known.place = place;
        known.site = site(&url);
        known.heard = now;
        true
    }

    pub fn navigated(&mut self, source: u64, address: &str) {
        if let Some(known) = self.sources.get_mut(&source) {
            known.track = None;
            known.site = Url::parse(address).as_ref().map(site).unwrap_or_default();
        }
    }

    pub fn closed(&mut self, source: u64) {
        self.sources.remove(&source);
    }

    pub fn answer(&mut self, source: u64, answer: Option<&str>, page: &Page) -> Outcome {
        let Some(known) = self.sources.get_mut(&source) else {
            return Outcome::default();
        };
        let (track, art) = answer.and_then(|answer| read_answer(answer, page)).unzip();
        let mut changed = match (&known.track, &track) {
            (Some(before), Some(now)) => !before.looks_like(now),
            (before, now) => before.is_some() != now.is_some(),
        };
        known.track = track;
        let art = art.unwrap_or_default();
        if art == known.art {
            return Outcome { changed, cover: None };
        }
        if art.is_empty() {
            changed |= known.cover.take().is_some();
        }
        known.art.clone_from(&art);
        Outcome { changed, cover: (!art.is_empty()).then_some(CoverJob { source, art }) }
    }

    pub fn dress(&mut self, cover: Cover) -> bool {
        let Some(known) = self.sources.get_mut(&cover.source).filter(|known| known.art == cover.art) else {
            return false;
        };
        self.covers += 1;
        known.cover = cover.image.map(|image| (self.covers, image));
        true
    }

    pub fn current(&self, private: bool) -> Option<NowPlaying<'_>> {
        self.sources
            .iter()
            .filter(|(_, source)| source.place.private == private)
            .filter_map(|(id, source)| Some((*id, source, source.track.as_ref()?)))
            .max_by_key(|(id, source, track)| (track.playing, source.heard, *id))
            .map(|(id, source, track)| NowPlaying {
                source: id,
                track,
                site: &source.site,
                panel: source.place.panel,
                cover: source.cover.as_ref(),
            })
    }

    pub fn playing_sources(&self) -> impl Iterator<Item = u64> {
        let is_playing = |source: &Source| source.track.as_ref().is_some_and(|track| track.playing);
        self.sources.iter().filter(move |(_, source)| is_playing(source)).map(|(id, _)| *id)
    }

    pub fn look_again(&self, private: bool, card_open: bool, toolbar_seen: bool) -> Option<(u64, Duration)> {
        let now = self.current(private).filter(|now| now.track.playing)?;
        let pause = match (card_open, toolbar_seen) {
            (true, _) => 1,
            (false, true) => 2,
            (false, false) => return None,
        };
        Some((now.source, Duration::from_secs(pause)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CoverJob {
    source: u64,
    art: String,
}

pub struct Fetched {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    source: u64,
    art: String,
    image: Option<Arc<[u8]>>,
}

impl CoverJob {
    pub fn source(&self) -> u64 {
        self.source
    }

    pub fn address(&self) -> Option<&str> {
        web(&self.art).map(|_| self.art.as_str())
    }

    pub fn finish(self, fetched: Option<Fetched>) -> Cover {
        let is_cover = |kind: &str| COVER_TYPES.iter().any(|known| known.eq_ignore_ascii_case(kind.trim()));
        let bytes = if self.address().is_some() {
            fetched.filter(|got| is_cover(got.content_type.split(';').next().unwrap_or_default())).map(|got| got.bytes)
        } else {
            DataUrl::process(&self.art)
                .ok()
                .filter(|data| is_cover(&format!("{}/{}", data.mime_type().type_, data.mime_type().subtype)))
                .and_then(|data| data.decode_to_vec().ok())
                .map(|(bytes, _)| bytes)
        };
        let image = bytes.filter(|bytes| !bytes.is_empty() && bytes.len() <= COVER_LIMIT).map(Into::into);
        Cover { source: self.source, art: self.art, image }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Button {
    Previous,
    Toggle,
    Next,
}

impl Button {
    pub const ALL: [Self; 3] = [Self::Previous, Self::Toggle, Self::Next];

    pub fn text(self, playing: bool) -> &'static str {
        match self {
            Self::Previous => "Previous track",
            Self::Toggle if playing => "Pause",
            Self::Toggle => "Play",
            Self::Next => "Next track",
        }
    }

    pub fn command(self) -> Command {
        match self {
            Self::Previous => Command::Previous,
            Self::Toggle => Command::Toggle,
            Self::Next => Command::Next,
        }
    }

    pub fn enabled(self, track: &Track) -> bool {
        match self {
            Self::Previous => track.previous,
            Self::Toggle => track.toggle,
            Self::Next => track.next,
        }
    }
}

pub fn place_text(panel: bool) -> &'static str {
    if panel { "{site}, side panel" } else { "{site}, tab" }
}

pub fn clock(seconds: f64) -> String {
    let all = seconds.clamp(0.0, LONGEST) as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAB: Place = Place { private: false, panel: false };
    const PAGE: Page = Page { title: "▶\u{fe0e} Plain page", audible: true };

    fn song(title: &str, playing: bool, art: &str) -> String {
        json!({"title": title, "artist": "Skald", "art": art, "playing": playing, "time": 1.5, "duration": 60, "volume": 1,
            "next": true, "previous": true, "toggle": true})
        .to_string()
    }

    fn player(sources: &[u64]) -> (Player, Instant) {
        let (mut player, start) = (Player::default(), Instant::now());
        for source in sources {
            assert!(player.heard(*source, TAB, "https://www.a.example/x", start + Duration::from_secs(*source)));
        }
        (player, start)
    }

    #[test]
    fn a_song_is_described() {
        let (mut player, _) = player(&[1]);
        assert!(player.current(false).is_none());
        assert!(player.answer(1, Some(&song("One", true, "")), &PAGE).changed);
        let now = player.current(false).unwrap();
        assert_eq!((now.track.title.as_str(), now.track.artist.as_str(), now.site), ("One", "Skald", "a.example"));
        assert_eq!((now.track.duration, now.track.volume), (Some(60.0), Some(1.0)));
        assert!(player.current(true).is_none());
        let later = song("One", true, "").replace("1.5", "9.5");
        assert_eq!(player.answer(1, Some(&later), &PAGE), Outcome::default());
        assert_eq!(player.current(false).unwrap().track.time, 9.5);
        player.navigated(1, "https://b.example/");
        assert!(player.current(false).is_none());
        player.closed(1);
        assert_eq!(player.answer(1, Some(&later), &PAGE), Outcome::default());
    }

    #[test]
    fn hostile_answers_do_no_harm() {
        let (mut player, _) = player(&[1]);
        let huge = format!("\"{}\"", "x".repeat(ANSWER_LIMIT));
        for answer in ["", "null", "[]", "7", "\"text\"", "{", &"[".repeat(100_000), &huge] {
            assert_eq!(player.answer(1, Some(answer), &PAGE), Outcome::default());
            assert!(player.current(false).is_none());
        }
        let odd = json!({"title": ["x"], "artist": "я".repeat(5000) + "\n", "art": 5, "playing": "yes", "time": -4, "duration": 1e300,
            "volume": 7, "next": 1, "toggle": null});
        player.answer(1, Some(&odd.to_string()), &PAGE);
        let track = player.current(false).unwrap().track;
        assert_eq!(track.title, "Plain page");
        assert_eq!(track.artist.chars().count(), 120);
        assert_eq!((track.time, track.duration, track.volume), (0.0, Some(1e6), Some(1.0)));
        assert!(track.playing && !track.next && !track.toggle);
        player.answer(1, Some(r#"{"title":"a\nb\u0000c"}"#), &PAGE);
        assert_eq!(player.current(false).unwrap().track.title, "a b c");
    }

    #[test]
    fn what_plays_comes_before_what_was_heard_last() {
        let (mut player, start) = player(&[1, 2]);
        player.answer(1, Some(&song("One", true, "")), &PAGE);
        player.answer(2, Some(&song("Two", false, "")), &PAGE);
        assert_eq!(player.current(false).unwrap().source, 1);
        assert_eq!(player.playing_sources().collect::<Vec<_>>(), [1]);
        player.answer(1, Some(&song("One", false, "")), &PAGE);
        assert_eq!(player.current(false).unwrap().source, 2);
        assert!(player.look_again(false, true, true).is_none());
        player.heard(1, TAB, "https://a.example/", start + Duration::from_secs(9));
        player.answer(1, Some(&song("One", true, "")), &PAGE);
        assert_eq!(player.look_again(false, true, false), Some((1, Duration::from_secs(1))));
        assert_eq!(player.look_again(false, false, true), Some((1, Duration::from_secs(2))));
        assert_eq!(player.look_again(false, false, false), None);
        assert!(!player.heard(3, TAB, "odin://settings/", start));
    }

    #[test]
    fn covers_are_checked_and_late_ones_dropped() {
        let (mut player, _) = player(&[1]);
        let image = |kind: &str, length| Some(Fetched { content_type: kind.into(), bytes: vec![1; length] });
        let first = player.answer(1, Some(&song("One", true, "https://a.example/1.png")), &PAGE).cover.unwrap();
        assert_eq!(first.address(), Some("https://a.example/1.png"));
        assert!(player.answer(1, Some(&song("One", true, "https://a.example/1.png")), &PAGE).cover.is_none());
        let second = player.answer(1, Some(&song("Two", true, "https://a.example/2.png")), &PAGE).cover.unwrap();
        assert!(!player.dress(first.finish(image("image/png", 9))));
        assert!(player.current(false).unwrap().cover.is_none());
        assert!(player.dress(second.clone().finish(image("Image/PNG; x=1", 9))));
        assert_eq!(player.current(false).unwrap().cover.unwrap().1.len(), 9);
        for bad in
            [None, image("text/html", 9), image("image/svg+xml", 9), image("image/png", COVER_LIMIT + 1), image("image/png", 0)]
        {
            assert!(second.clone().finish(bad).image.is_none());
        }
        assert!(player.answer(1, Some(&song("Two", true, "")), &PAGE).changed);
        assert!(player.current(false).unwrap().cover.is_none());
    }

    #[test]
    fn covers_inside_an_address_need_no_network() {
        let finish = |art: &str| {
            let job = CoverJob { source: 1, art: art.into() };
            assert_eq!(job.address(), None);
            job.finish(None).image
        };
        assert_eq!(finish("data:image/png;base64,AQID").as_deref(), Some(&[1, 2, 3][..]));
        for bad in [
            "data:text/html,<b>",
            "data:image/svg+xml,<svg/>",
            "data:image/png;base64,***",
            "file:///C:/a.png",
            "javascript:1",
            "x",
        ] {
            assert!(finish(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn scripts_carry_only_checked_values() {
        assert!(media_script(Command::Toggle).ends_with("('toggle', null)); } catch { return 'null'; } })()"));
        assert!(media_script(Command::Seek(40.0)).contains("('seek', 40.0)"));
        assert!(media_script(Command::Seek(-1.0)).contains("('seek', 0.0)"));
        assert!(media_script(Command::Volume(9.0)).contains("('volume', 1.0)"));
        assert_eq!(media_script(Command::Volume(f64::NAN)), media_script(Command::Look));
        assert!(hook_script(true).ends_with("})(true);") && hook_script(false).ends_with("})(false);"));
    }

    #[test]
    fn a_service_is_chosen() {
        let none = PlayerSettings::default();
        assert_eq!((none.panel().id(), none.panel().url()), (CHOOSER_PANEL, None));
        assert!(none.choose("nothing", "").is_none());
        let first = none.choose("bandcamp", "").unwrap();
        assert_eq!((first.settings.panel().url(), first.closes), (Some("https://bandcamp.com/"), None));
        assert_eq!(first.settings.choose("bandcamp", "").unwrap().closes, None);
        let own = first.settings.choose(OWN_SERVICE, " radio.garden ").unwrap();
        assert_eq!((own.settings.address.as_str(), own.closes), ("https://radio.garden/", Some("bandcamp")));
        assert_eq!((own.settings.panel().id(), own.settings.panel().name()), (OWN_PANEL, "radio.garden".into()));
        assert_eq!(own.settings.choose(OWN_SERVICE, "https://radio.garden").unwrap().closes, None);
        assert_eq!(own.settings.choose(OWN_SERVICE, "www.b.example").unwrap().closes, Some(OWN_PANEL));
        let back = own.settings.choose("tidal", "").unwrap();
        assert_eq!((back.settings.address.as_str(), back.closes), ("https://radio.garden/", Some(OWN_PANEL)));
    }

    #[test]
    fn wrong_addresses_are_refused() {
        let long = format!("https://a.example/{}", "x".repeat(ADDRESS_LIMIT));
        for bad in ["", "radio", "odin://settings/", "javascript:alert(1.0)", "file:///C:/a.txt", "https://", "a b.c", &long] {
            assert!(PlayerSettings::default().choose(OWN_SERVICE, bad).is_none(), "{bad}");
        }
        for saved in ["", "odin://settings/", "file:///C:/"] {
            let damaged = PlayerSettings { service: OWN_SERVICE.into(), address: saved.into() };
            assert_eq!(damaged.panel().id(), CHOOSER_PANEL);
        }
    }

    #[test]
    fn services_have_web_addresses_and_their_own_ids() {
        for (index, service) in SERVICES.iter().enumerate() {
            assert!(web(service.url).is_some());
            assert!(SERVICES[..index].iter().all(|other| other.id != service.id));
        }
    }

    #[test]
    fn time_is_written_like_a_clock() {
        let written = [0.0, 65.9, 3600.0, -3.0, f64::NAN].map(clock);
        assert_eq!(written, ["0:00", "1:05", "1:00:00", "0:00", "0:00"]);
    }
}
