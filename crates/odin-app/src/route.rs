use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Gungnir,
    Chromium,
}

pub type Choices = BTreeMap<String, Engine>;

const LISTED: [&str; 33] = [
    "bandcamp.com",
    "bilibili.com",
    "dailymotion.com",
    "deezer.com",
    "discord.com",
    "disneyplus.com",
    "hbomax.com",
    "kick.com",
    "meet.google.com",
    "mixcloud.com",
    "music.apple.com",
    "music.yandex.com",
    "music.yandex.ru",
    "netflix.com",
    "nicovideo.jp",
    "ok.ru",
    "primevideo.com",
    "radio.garden",
    "rutube.ru",
    "soundcloud.com",
    "spotify.com",
    "ted.com",
    "tidal.com",
    "tiktok.com",
    "tv.apple.com",
    "twitch.tv",
    "vimeo.com",
    "vk.com",
    "vkvideo.ru",
    "web.telegram.org",
    "web.whatsapp.com",
    "youtu.be",
    "youtube.com",
];

pub fn site(url: &Url) -> Option<&str> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.');
    Some(host.strip_prefix("www.").filter(|rest| rest.contains('.')).unwrap_or(host))
}

fn upwards(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host), |host| host.split_once('.').map(|(_, rest)| rest))
}

pub fn engine(url: &Url, choices: &Choices) -> Engine {
    let Some(host) = site(url) else {
        return Engine::Gungnir;
    };
    upwards(host)
        .find_map(|name| choices.get(name).copied().or_else(|| LISTED.binary_search(&name).is_ok().then_some(Engine::Chromium)))
        .unwrap_or(Engine::Gungnir)
}

pub fn signs_in(url: &Url) -> bool {
    url.query_pairs().any(|(name, _)| matches!(&*name, "redirect_uri" | "redirect_url" | "SAMLRequest" | "client_id"))
}

pub fn choose(url: &Url, engine: Engine, choices: &mut Choices) {
    let Some(host) = site(url) else {
        return;
    };
    let host = host.to_owned();
    choices.remove(&host);
    if self::engine(url, choices) != engine {
        choices.insert(host, engine);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str, choices: &Choices) -> Engine {
        engine(&Url::parse(url).unwrap(), choices)
    }

    #[test]
    fn sites_with_sound_go_to_chromium() {
        assert!(LISTED.is_sorted());
        let none = Choices::new();
        for url in ["https://www.youtube.com/watch?v=1", "https://music.youtube.com/", "https://open.spotify.com/", "http://YOUTUBE.com./"] {
            assert_eq!(at(url, &none), Engine::Chromium, "{url}");
        }
        for url in ["https://example.com/", "https://notyoutube.com/", "https://youtube.com.evil.example/", "file:///C:/youtube.com", "https://google.com/", "http://127.0.0.1/"] {
            assert_eq!(at(url, &none), Engine::Gungnir, "{url}");
        }
    }

    #[test]
    fn a_choice_wins_and_is_forgotten_when_it_says_nothing_new() {
        let mut choices = Choices::new();
        let music = Url::parse("https://music.youtube.com/a").unwrap();
        choose(&music, Engine::Gungnir, &mut choices);
        assert_eq!(engine(&music, &choices), Engine::Gungnir);
        assert_eq!(at("https://www.youtube.com/", &choices), Engine::Chromium);
        choose(&music, Engine::Chromium, &mut choices);
        assert!(choices.is_empty());
        let news = Url::parse("https://www.news.example/x").unwrap();
        choose(&news, Engine::Chromium, &mut choices);
        assert_eq!(at("https://video.news.example/", &choices), Engine::Chromium);
        assert_eq!(serde_json::to_string(&choices).unwrap(), r#"{"news.example":"chromium"}"#);
    }

    #[test]
    fn signing_in_stays_where_it_began() {
        assert!(signs_in(&Url::parse("https://discord.com/oauth2/authorize?client_id=1&redirect_uri=x").unwrap()));
        assert!(!signs_in(&Url::parse("https://www.youtube.com/watch?v=1").unwrap()));
    }

    #[test]
    fn choosing_an_engine_takes_no_time() {
        let url = Url::parse("https://a.very.deep.name.of.a.site.example/").unwrap();
        let choices: Choices = (0..2000).map(|n| (format!("site{n}.example"), Engine::Chromium)).collect();
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(engine(&url, &choices));
        }
        assert!(start.elapsed().as_millis() < 1000);
    }
}
