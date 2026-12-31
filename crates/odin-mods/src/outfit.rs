use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

use crate::choices::{Backdrop, SoundPack, Wallpaper};
use crate::package::{Mod, Place};
use crate::settings::{Json, LookPatch, LookSettings, field, tolerant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outfit {
    pub look: LookPatch,
    pub sounds: Option<SoundPack>,
    pub wallpaper_of: Option<String>,
    pub backdrop_of: Option<String>,
}

impl Outfit {
    pub fn of(mods: &[&Mod]) -> Self {
        mods.iter().fold(Self::default(), |mut all, one| {
            all.look.cover(&one.look);
            all.sounds = one.sounds.or(all.sounds);
            if let Some(kind) = one.look.wallpaper {
                all.wallpaper_of = (kind == Wallpaper::Image).then(|| one.id.clone());
            }
            if let Some(kind) = one.look.backdrop {
                all.backdrop_of = (kind == Backdrop::Image).then(|| one.id.clone());
            }
            all
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    pub look: LookSettings,
    pub sounds: Option<SoundPack>,
    pub wallpaper_of: Option<String>,
    pub backdrop_of: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Appearance {
    pub own: LookSettings,
    pub touched: LookPatch,
    pub touched_sounds: Option<SoundPack>,
}

impl Appearance {
    pub fn worn(&self, mods: &[&Mod]) -> Worn {
        let outfit = Outfit::of(mods);
        let mut look = self.own.clone();
        outfit.look.apply(&mut look);
        self.touched.apply(&mut look);
        Worn {
            look,
            sounds: self.touched_sounds.or(outfit.sounds),
            wallpaper_of: outfit.wallpaper_of.filter(|_| self.touched.wallpaper.is_none()),
            backdrop_of: outfit.backdrop_of.filter(|_| self.touched.backdrop.is_none()),
        }
    }

    pub fn change(&mut self, mods: &[&Mod], next: LookSettings) {
        let now = self.worn(mods).look;
        self.touched.take_change(&Outfit::of(mods).look, &mut self.own, &now, next);
    }

    pub fn use_own_picture(&mut self, mods: &[&Mod], place: Place) {
        let covered = Outfit::of(mods).look;
        match place {
            Place::Wallpaper if covered.wallpaper.is_some() => self.touched.wallpaper = Some(Wallpaper::Image),
            Place::Wallpaper => self.own.wallpaper = Wallpaper::Image,
            Place::Backdrop if covered.backdrop.is_some() => self.touched.backdrop = Some(Backdrop::Image),
            Place::Backdrop => self.own.backdrop = Backdrop::Image,
        }
    }

    pub fn use_sounds(&mut self, mods: &[&Mod], pack: SoundPack) -> bool {
        let covered = Outfit::of(mods).sounds.is_some();
        if covered {
            self.touched_sounds = Some(pack);
        }
        covered
    }

    pub fn turn(&mut self, id: &str, on: bool) {
        self.own.mods.retain(|other| other != id);
        if on {
            self.own.mods.push(id.to_owned());
        }
        self.forget_touches();
    }

    pub fn turn_all_off(&mut self) {
        self.own.mods.clear();
        self.forget_touches();
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn forget_touches(&mut self) {
        self.touched = LookPatch::default();
        self.touched_sounds = None;
    }

    fn read(value: &Value) -> Self {
        let part = |name| field(value, name).unwrap_or(&Value::Null);
        Self { own: LookSettings::read(part("own")), touched: LookPatch::read(part("touched")), touched_sounds: SoundPack::read(part("touched_sounds")) }
    }
}

impl Json for Appearance {
    fn json(&self) -> Value {
        json!({ "own": self.own.json(), "touched": self.touched.json(), "touched_sounds": self.touched_sounds.map(SoundPack::id) })
    }
}

tolerant! { Appearance }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::choices::{Font, TabStyle, Theme};
    use crate::package::Package;
    use crate::ready;

    fn small(id: &str, look: Value) -> Mod {
        let text = json!({ "format": 1, "id": id, "look": look }).to_string();
        Package::read(text.as_bytes()).unwrap().info
    }

    fn ready_made(id: &str) -> Mod {
        ready::package(id).unwrap().info
    }

    #[test]
    fn later_mods_win_and_the_rest_stays_with_the_user() {
        let first = small("a", json!({ "corners": 1, "gap": 2, "tabStyle": "pill" }));
        let second = small("b", json!({ "corners": 9 }));
        let me = Appearance { own: LookSettings { font: Font::Mono, ..LookSettings::default() }, ..Appearance::default() };
        let look = me.worn(&[&first, &second]).look;
        assert_eq!((look.corners, look.gap, look.tab_style, look.font), (9, 2, TabStyle::Pill, Font::Mono));
        assert_eq!(me.worn(&[&second, &first]).look.corners, 1);
        assert_eq!(me.worn(&[]).look, me.own);
    }

    #[test]
    fn turning_a_mod_off_returns_the_look_from_before() {
        let skald = ready_made("skald");
        let mut me = Appearance { own: LookSettings { corners: 7, ..LookSettings::default() }, ..Appearance::default() };
        me.turn("skald", true);
        let mut look = me.worn(&[&skald]).look;
        assert_eq!((look.theme, look.corners, look.mods.as_slice()), (Theme::Custom, 12, ["skald".to_owned()].as_slice()));
        look.corners = 3;
        look.clock_24h = false;
        me.change(&[&skald], look);
        assert_eq!(me.worn(&[&skald]).look.corners, 3);
        let saved: Appearance = serde_json::from_str(&serde_json::to_string(&me).unwrap()).unwrap();
        assert_eq!(saved, me);
        me.turn("skald", false);
        let expected = LookSettings { corners: 7, clock_24h: false, ..LookSettings::default() };
        assert_eq!((me.worn(&[]).look, &me.touched), (expected, &LookPatch::default()));
    }

    #[test]
    fn pictures_come_from_the_mod_that_shows_them() {
        let (niflheim, plain) = (ready_made("niflheim"), small("plain", json!({ "backdrop": "glow" })));
        let mut me = Appearance::default();
        assert_eq!(me.worn(&[&plain, &niflheim]).backdrop_of.as_deref(), Some("niflheim"));
        assert_eq!(me.worn(&[&niflheim, &plain]).backdrop_of, None);
        me.use_own_picture(&[&niflheim], Place::Backdrop);
        let worn = me.worn(&[&niflheim]);
        assert_eq!((worn.look.backdrop, worn.backdrop_of), (Backdrop::Image, None));
        let mut look = me.worn(&[&niflheim]).look;
        look.backdrop = Backdrop::Glow;
        me.change(&[&niflheim], look.clone());
        look.backdrop = Backdrop::Image;
        me.change(&[&niflheim], look);
        assert_eq!(me.worn(&[&niflheim]).backdrop_of.as_deref(), Some("niflheim"));
        me.use_own_picture(&[], Place::Wallpaper);
        assert_eq!(me.own.wallpaper, Wallpaper::Image);
    }

    #[test]
    fn sounds_of_a_mod_last_as_long_as_it_is_on() {
        let forge = ready_made("ragnarok");
        let mut me = Appearance::default();
        assert!(!me.use_sounds(&[], SoundPack::Keys));
        assert_eq!(me.worn(&[&forge]).sounds, Some(SoundPack::Forge));
        assert!(me.use_sounds(&[&forge], SoundPack::Keys));
        assert_eq!(me.worn(&[&forge]).sounds, Some(SoundPack::Keys));
        me.turn_all_off();
        assert_eq!(me.worn(&[]).sounds, None);
    }

    #[test]
    fn reset_also_takes_the_mods_off() {
        let mut me = Appearance { own: LookSettings { gap: 1, ..LookSettings::default() }, ..Appearance::default() };
        me.turn("mimir", true);
        me.turn("skald", true);
        me.turn("mimir", true);
        assert_eq!(me.own.mods, ["skald", "mimir"]);
        me.reset();
        assert_eq!(me, Appearance::default());
    }

    #[test]
    fn broken_saves_become_the_default() {
        for text in ["null", "[]", r#"{"own":7,"touched":[1],"touched_sounds":{}}"#] {
            assert_eq!(serde_json::from_str::<Appearance>(text).unwrap(), Appearance::default());
        }
    }
}
