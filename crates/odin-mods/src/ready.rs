use crate::package::{Mod, Package, ReadyWords};

struct Ready {
    id: &'static str,
    words: ReadyWords,
    file: &'static str,
}

const fn ready(id: &'static str, name: &'static str, description: &'static str, file: &'static str) -> Ready {
    Ready { id, words: ReadyWords { name, description }, file }
}

const READY: [Ready; 10] = [
    ready(
        "ragnarok",
        "Ragnarok",
        "The last evening. Hard corners, glowing coal, mountains on fire.",
        include_str!("../assets/ragnarok.json"),
    ),
    ready(
        "niflheim",
        "Niflheim",
        "Cold grey mist. Round shapes, a lot of air, the toolbar below and the sidebar on the right.",
        include_str!("../assets/niflheim.json"),
    ),
    ready(
        "valhalla",
        "Valhalla",
        "A hall of bone and gold in daylight. Light, soft and golden, with bookmarks at hand.",
        include_str!("../assets/valhalla.json"),
    ),
    ready(
        "yggdrasil",
        "Yggdrasil",
        "Moss on old wood. The tabs grow down the left side.",
        include_str!("../assets/yggdrasil.json"),
    ),
    ready(
        "mimir",
        "Mimir",
        "For reading. Old paper, a serif face and larger letters, nothing beside the page.",
        include_str!("../assets/mimir.json"),
    ),
    ready(
        "berserk",
        "Berserk",
        "Dense and fast. Blood red on soot, all bars at the bottom, every button on deck.",
        include_str!("../assets/berserk.json"),
    ),
    ready(
        "mjolnir",
        "Mjolnir",
        "Forged iron with brass fittings. Tabs and sidebar on the right, everything else stays clear.",
        include_str!("../assets/mjolnir.json"),
    ),
    ready(
        "skald",
        "Skald",
        "A leather binding by the hearth. Serif letters, the address first, tabs under the page.",
        include_str!("../assets/skald.json"),
    ),
    ready(
        "midgard",
        "Midgard",
        "A clear morning over the fields. Light green-grey, narrow tabs on the left, no sidebar.",
        include_str!("../assets/midgard.json"),
    ),
    ready(
        "helheim",
        "Helheim",
        "Ash and silence. No sidebar, no colour, no more buttons than needed.",
        include_str!("../assets/helheim.json"),
    ),
];

pub(crate) fn package(id: &str) -> Option<Package> {
    let ready = READY.iter().find(|ready| ready.id == id)?;
    let mut package = Package::read(ready.file.as_bytes()).ok()?;
    package.info.about.description = ready.words.description.into();
    package.info.ready = Some(ready.words);
    Some(package)
}

pub(crate) fn mods() -> Vec<Mod> {
    READY.iter().filter_map(|ready| package(ready.id)).map(|package| package.info).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::choices::{Backdrop, SoundPack, Theme};
    use crate::settings::{Json, camel_keys};

    #[test]
    fn nothing_is_lost_in_the_ready_mods() {
        assert_eq!(mods().len(), READY.len());
        for ready in &READY {
            let raw: Value = serde_json::from_str(ready.file).unwrap();
            let package = package(ready.id).unwrap();
            let info = package.info();
            assert_eq!(camel_keys(info.look.json()), raw["look"], "{}", ready.id);
            assert_eq!(info.sounds.map(SoundPack::id), raw["sounds"].as_str());
            assert_eq!((info.id.as_str(), info.about.name.as_str()), (ready.id, ready.words.name));
            assert_eq!(info.look.theme, Some(Theme::Custom));
            assert_eq!(info.backdrop_size > 0, info.look.backdrop == Some(Backdrop::Image));
            assert!(info.is_ready_made() && !info.ignores_css());
        }
    }
}
