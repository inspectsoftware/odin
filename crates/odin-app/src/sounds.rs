use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use egui::{Align, Button, Label, Layout, RichText, Slider, Ui, vec2};
use odin_lang::{t, tf};
use odin_mods::SoundPack;
use odin_sounds::{FIELD_SCRIPT, Field, KeyPress, Kind, Pack, SoundPlayer, SoundRules, Switch, read_wav};
use servo::{KeyboardEvent, Modifiers};

use crate::browser::{Action, Browser};
use crate::settings::Settings;
use crate::studio::icon_button;
use crate::view::{section, slide, switch};

const LARGEST_SOUND: u64 = 20_000_000;

#[derive(Default)]
pub struct State {
    were_on: bool,
    rules: SoundRules,
    player: SoundPlayer,
    own: HashMap<Switch, Option<Arc<[f32]>>>,
    tabs: Option<(Vec<u64>, u64)>,
    would_play: BTreeMap<String, u32>,
}

fn name_of(switch: Switch) -> String {
    format!("{switch:?}")
}

fn read_sound(path: &Path) -> Option<(Vec<u8>, Vec<f32>)> {
    if std::fs::metadata(path).ok()?.len() > LARGEST_SOUND {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let sound = read_wav(&bytes)?;
    Some((bytes, sound))
}

pub fn pack_of(pack: SoundPack) -> Pack {
    match pack {
        SoundPack::Raven => Pack::Raven,
        SoundPack::Forge => Pack::Forge,
        SoundPack::Keys => Pack::Keys,
        SoundPack::Quiet => Pack::Quiet,
    }
}

pub fn pack_for_mods(pack: Pack) -> SoundPack {
    match pack {
        Pack::Raven => SoundPack::Raven,
        Pack::Forge => SoundPack::Forge,
        Pack::Keys => SoundPack::Keys,
        Pack::Quiet => SoundPack::Quiet,
    }
}

impl Browser {
    pub fn start_sounds(&mut self) {
        let settings = self.settings.sounds;
        let kind = self.features.sounds.rules.start(&settings, Instant::now());
        self.features.sounds.were_on = settings.on;
        self.make_sound(kind);
        self.hear_tabs();
    }

    pub fn sounds_changed(&mut self) {
        let on = self.settings.sounds.on;
        let state = &mut self.features.sounds;
        if std::mem::replace(&mut state.were_on, on) && !on {
            state.own.clear();
            state.tabs = None;
            state.player = SoundPlayer::default();
        }
    }

    pub fn pack(&self) -> Pack {
        self.worn.sounds.map_or(self.settings.sounds.pack, pack_of)
    }

    pub fn use_pack(&self, settings: &mut Settings, pack: Pack) {
        let mods = self.shelf.switched_on(&settings.appearance.own.mods);
        if !settings.appearance.use_sounds(&mods, pack_for_mods(pack)) {
            settings.sounds.pack = pack;
        }
    }

    pub fn sound(&mut self, kind: Kind) {
        let settings = self.settings.sounds;
        let kind = self.features.sounds.rules.play(&settings, kind, Instant::now());
        self.make_sound(kind);
    }

    fn make_sound(&mut self, kind: Option<Kind>) {
        let Some(kind) = kind else {
            return;
        };
        let volume = self.settings.sounds.volume;
        let switch = kind.switch();
        let own = self.settings.own_sounds.contains_key(&name_of(switch));
        if self.test {
            let name = if own { format!("own {kind:?}") } else { format!("{kind:?}") };
            *self.features.sounds.would_play.entry(name).or_default() += 1;
            return;
        }
        match self.features.sounds.own.get(&switch) {
            Some(Some(sound)) if own => self.features.sounds.player.play_own(sound.clone(), volume),
            None if own => {
                self.features.sounds.own.insert(switch, None);
                let (path, later) = (self.own_sound(switch), self.later());
                std::thread::spawn(move || {
                    let sound = read_sound(&path).map(|(_, sound)| Arc::from(sound));
                    later(Box::new(move |browser| {
                        if browser.settings.sounds.on {
                            let missing = sound.is_none();
                            browser.features.sounds.own.insert(switch, sound);
                            if !missing {
                                browser.make_sound(Some(kind));
                            }
                        }
                    }));
                });
            }
            _ => self.features.sounds.player.play(self.pack(), kind, volume),
        }
    }

    fn try_out(&mut self, switch: Switch) {
        if self.test {
            *self.features.sounds.would_play.entry(format!("tried {switch:?}")).or_default() += 1;
            return;
        }
        let volume = self.settings.sounds.volume;
        if !self.settings.own_sounds.contains_key(&name_of(switch)) {
            self.features.sounds.player.play(self.pack(), switch.example(), volume);
            return;
        }
        let (path, later) = (self.own_sound(switch), self.later());
        std::thread::spawn(move || {
            if let Some((_, sound)) = read_sound(&path) {
                later(Box::new(move |browser| browser.features.sounds.player.play_own(sound.into(), volume)));
            }
        });
    }

    pub fn try_pack(&mut self, pack: Pack) {
        if self.test {
            *self.features.sounds.would_play.entry(format!("tried {}", pack.name())).or_default() += 1;
        } else {
            self.features.sounds.player.play_sample(pack, self.settings.sounds.volume);
        }
    }

    fn own_sound(&self, switch: Switch) -> std::path::PathBuf {
        self.folder("sounds").join(format!("{switch:?}.wav"))
    }

    fn choose_sound(&mut self, switch: Switch) {
        let target = self.own_sound(switch);
        self.pick_path(t("Choose a sound"), (t("Sounds"), &["wav"]), None, move |browser, path| {
            let later = browser.later();
            std::thread::spawn(move || {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let sound = read_sound(&path).ok_or("Odin can only play sounds from WAV files, and this file is not one.");
                let kept = sound.and_then(|(bytes, _)| odin_keep::file::write(&target, &bytes).map_err(|_| odin_keep::Trouble::NotWritten.text()));
                later(Box::new(move |browser| {
                    if let Err(trouble) = kept {
                        browser.tell_user(t(trouble).to_owned());
                        return;
                    }
                    browser.features.sounds.own.remove(&switch);
                    let mut settings = browser.settings.clone();
                    settings.own_sounds.insert(name_of(switch), name);
                    browser.act(Action::Change(settings));
                    browser.try_out(switch);
                }));
            });
        });
    }

    pub fn hear_pointer(&mut self, page: Option<usize>, left: bool) {
        let settings = self.settings.sounds;
        if !settings.on {
            return;
        }
        let page = page.map(|index| self.tabs[index].id);
        let kind = self.features.sounds.rules.pointer(&settings, page, left, Instant::now());
        self.make_sound(kind);
    }

    pub fn hear_key(&mut self, event: &KeyboardEvent, in_page: bool) {
        let settings = self.settings.sounds;
        if !settings.on || !settings.typing {
            return;
        }
        let (key, held) = (event.event.key.to_string(), self.held);
        let press = KeyPress {
            key: &key,
            control: held.contains(Modifiers::CONTROL),
            alt: held.contains(Modifiers::ALT),
            meta: held.contains(Modifiers::META),
            repeat: event.event.repeat,
        };
        let now = Instant::now();
        if !in_page {
            let field = match &self.egui {
                Some(egui) if egui.egui_ctx.text_edit_focused() && self.control.is_some() => Field::Secret,
                Some(egui) if egui.egui_ctx.text_edit_focused() => Field::Text,
                _ => Field::None,
            };
            let kind = self.features.sounds.rules.key_in_interface(&settings, field, &press, now);
            self.make_sound(kind);
            return;
        }
        let front = self.front();
        let heard = self.features.sounds.rules.key_in_page(&settings, self.tabs[front].id, &press, now);
        self.make_sound(heard.play);
        if let Some(question) = heard.ask {
            self.ask_page(front, FIELD_SCRIPT, move |browser, answer| {
                let settings = browser.settings.sounds;
                let field = Field::read(&answer.unwrap_or_default());
                let kind = browser.features.sounds.rules.answer(&settings, question, field, Instant::now());
                browser.make_sound(kind);
            });
        }
    }

    pub fn hear_tabs(&mut self) {
        let settings = self.settings.sounds;
        if !settings.on {
            return;
        }
        let active = self.tab().id;
        let same = |(ids, _): &(Vec<u64>, u64)| ids.iter().copied().eq(self.tabs.iter().filter(|tab| !tab.is_aside()).map(|tab| tab.id));
        if self.features.sounds.tabs.as_ref().is_some_and(same) {
            self.features.sounds.tabs.as_mut().expect("the tabs are known").1 = active;
            return;
        }
        let ids: Vec<u64> = self.tabs.iter().filter(|tab| !tab.is_aside()).map(|tab| tab.id).collect();
        let Some((before, was_active)) = self.features.sounds.tabs.replace((ids.clone(), active)) else {
            return;
        };
        let gone = before.iter().any(|id| !ids.contains(id));
        let opened = ids.iter().any(|id| !before.contains(id));
        let rules = &mut self.features.sounds.rules;
        let kind = if gone {
            rules.tab_closed(&settings, !ids.contains(&was_active), false, Instant::now())
        } else if opened {
            rules.tab_opened(&settings, !before.contains(&active), Instant::now())
        } else {
            None
        };
        self.make_sound(kind);
    }

    pub fn hear_change(&mut self, before: &Settings) {
        if !self.settings.sounds.on || !self.settings.sounds.toggle {
            return;
        }
        let (Ok(old), Ok(new)) = (serde_json::to_value(before), serde_json::to_value(&self.settings)) else {
            return;
        };
        if let Some(on) = odin_sounds::flipped(&old, &new) {
            self.sound(if on { Kind::On } else { Kind::Off });
        }
    }

    pub fn draw_packs(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        let current = self.pack();
        for pack in Pack::ALL {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 28.0;
                let chosen = ui.radio(pack == current, t(pack.name()));
                self.mark_spot(&format!("pack {}", pack.name()), &chosen);
                if chosen.clicked() {
                    self.use_pack(settings, pack);
                    self.try_pack(pack);
                }
                ui.label(RichText::new(t(pack.note())).color(look.quiet));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let listen = icon_button(ui, &look, "play", &tf("Listen to {name}", &[("name", t(pack.name()))]), true);
                    self.mark_spot(&format!("listen {}", pack.name()), &listen);
                    if listen.clicked() {
                        self.try_pack(pack);
                    }
                });
            });
        }
    }

    pub fn draw_sound_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        let on = switch(ui, &mut settings.sounds.on, t("Play sounds"));
        self.mark_spot("sound on", &on);
        ui.add(Label::new(RichText::new(t("Short, quiet sounds for what you do in Odin. Nothing runs while this is off.")).color(look.quiet)).wrap());
        let volume = slide(ui, Slider::new(&mut settings.sounds.volume, 0..=100).suffix(" %").text(t("Volume")));
        if volume.drag_stopped() || volume.changed() && !volume.dragged() {
            let volume = settings.sounds.volume;
            if !self.test {
                self.features.sounds.player.play(self.pack(), Kind::On, volume);
            }
        }

        section(ui, t("Character"));
        self.draw_packs(ui, settings);

        section(ui, t("When to play"));
        for switch in Switch::ALL {
            let name = name_of(switch);
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 28.0;
                let row = crate::view::switch(ui, settings.sounds.switch(switch), t(switch.title()));
                self.mark_spot(&format!("sound {name}"), &row);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let listen = icon_button(ui, &look, "play", &tf("Listen to {name}", &[("name", t(switch.title()))]), true);
                    self.mark_spot(&format!("listen {name}"), &listen);
                    if listen.clicked() {
                        self.try_out(switch);
                    }
                    if self.private {
                        return;
                    }
                    if let Some(file) = settings.own_sounds.get(&name).cloned() {
                        let back = icon_button(ui, &look, "x", t("Back to the sound of Odin"), true);
                        self.mark_spot(&format!("forget {name}"), &back);
                        if back.clicked() {
                            settings.own_sounds.remove(&name);
                            self.features.sounds.own.remove(&switch);
                            let path = self.own_sound(switch);
                            std::thread::spawn(move || std::fs::remove_file(path));
                        }
                        self.fonts.for_text(ui.ctx(), &file);
                        ui.add_sized(vec2(130.0, 20.0), Label::new(RichText::new(file).color(look.quiet)).truncate());
                    } else {
                        let own = icon_button(ui, &look, "upload", t("Your own sound"), true);
                        self.mark_spot(&format!("own {name}"), &own);
                        if own.clicked() {
                            self.actions.push(Action::Do(Box::new(move |browser| browser.choose_sound(switch))));
                        }
                    }
                });
            });
            if let Some(note) = switch.note() {
                ui.add(Label::new(RichText::new(t(note)).color(look.quiet)).wrap());
            }
        }
        if !self.private {
            ui.add(Label::new(RichText::new(t("Your own sounds can be WAV files. Odin plays the first three seconds.")).color(look.quiet)).wrap());
        }
    }

    pub fn draw_short_sound_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        switch(ui, &mut settings.sounds.on, t("Play sounds"));
        slide(ui, Slider::new(&mut settings.sounds.volume, 0..=100).suffix(" %").text(t("Volume")));
        section(ui, t("Character of sounds"));
        self.draw_packs(ui, settings);
        ui.add_space(10.0);
        let more = ui.add(Button::new(t("More sound settings")).min_size(vec2(0.0, 30.0)));
        self.mark_spot("more sounds", &more);
        if more.clicked() {
            self.actions.push(Action::Do(Box::new(|browser| browser.show_settings(crate::prefs::Part::Sounds))));
        }
    }

    pub fn sounds_facts(&self) -> serde_json::Value {
        let state = &self.features.sounds;
        serde_json::json!({
            "on": self.settings.sounds.on, "pack": self.pack().name(), "volume": self.settings.sounds.volume,
            "played": state.would_play, "own": self.settings.own_sounds,
        })
    }
}
