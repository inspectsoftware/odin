use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align, Button, FontId, Frame, Image, Label, Layout, Rect, Response, RichText, Sense, Slider, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2};
use odin_lang::{t, tf};
use odin_link::Guarded;
use odin_shield::{Decision, Kind, Request};
use odin_sounds::{
    Button as Control, CHOOSER_PANEL, COVER_LIMIT, Command as Media, CoverJob, Fetched, OWN_PANEL, OWN_SERVICE, Page as Heard, Place, Player, SERVICES, SETTLE, Service, Task,
    TASKS, Track, clock, hook_script, media_script, place_text, set_tasks,
};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::address;
use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::fonts;
use crate::keys::Command;
use crate::panels::Aside;
use crate::settings::Panel;
use crate::theme::Look;
use crate::view::{button, field, heading, line, quiet_button, section};

const LISTEN: &str = include_str!("listen.js");
const LOWER: &str = include_str!("quality.js");
const RAISE: &str = "window[Symbol.for('odin.quality')]?.undo()";
const LOWER_AFTER: Duration = Duration::from_secs(60);
const LOWER_AFTER_IN_TESTS: Duration = Duration::from_secs(2);
const COVER_WITHIN: Duration = Duration::from_secs(10);
const COVER_SIDE: u32 = 4096;
const COVER_PIXELS: u32 = 208;
const VIDEO_SITES: [&str; 4] = ["www.youtube.com", "m.youtube.com", "music.youtube.com", "www.youtube-nocookie.com"];

#[derive(Default)]
struct Video {
    low: bool,
    at: Option<Instant>,
}

#[derive(Default)]
pub struct State {
    player: Player,
    sources: HashSet<u64>,
    looks: HashMap<u64, Instant>,
    listens: HashMap<u64, (Instant, String)>,
    covers: HashMap<u64, CoverJob>,
    cover: Option<(u64, Option<TextureHandle>)>,
    videos: HashMap<u64, Video>,
    typed: String,
    wrong: bool,
    seeking: Option<f64>,
    spots: HashMap<String, [f32; 2]>,
}

fn fetch(address: &str, proxy: Option<String>) -> Option<Fetched> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    let mut agent = ureq::Agent::config_builder().tls_config(tls).user_agent("").timeout_global(Some(COVER_WITHIN));
    if let Some(proxy) = proxy {
        agent = agent.proxy(Some(ureq::Proxy::new(&format!("http://{proxy}")).ok()?));
    }
    let mut answer = agent.build().new_agent().get(address).call().ok()?;
    let content_type = answer.headers().get("content-type")?.to_str().ok()?.to_owned();
    let mut bytes = Vec::new();
    answer.body_mut().as_reader().take(COVER_LIMIT as u64 + 1).read_to_end(&mut bytes).ok()?;
    Some(Fetched { content_type, bytes })
}

fn decode(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(COVER_SIDE);
    limits.max_image_height = Some(COVER_SIDE);
    reader.limits(limits);
    let picture = reader.decode().ok()?.resize_to_fill(COVER_PIXELS, COVER_PIXELS, image::imageops::FilterType::Triangle).into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([COVER_PIXELS as usize; 2], picture.as_raw()))
}

fn sign(control: Control, playing: bool) -> &'static str {
    match control {
        Control::Previous => "skip-back",
        Control::Toggle if playing => "pause",
        Control::Toggle => "play",
        Control::Next => "skip-forward",
    }
}

impl Browser {
    pub fn start_player(&mut self) {
        if self.test || self.private {
            return;
        }
        let Ok(program) = std::env::current_exe() else {
            return;
        };
        let handled = |argument: &str| matches!(argument, "--new-tab" | "--new-private" | "--clean");
        let tasks: Vec<Task> = TASKS
            .iter()
            .filter(|(argument, _)| handled(argument))
            .map(|(argument, title)| Task { title: t(title).to_owned(), arguments: (*argument).to_owned(), icon: program.clone() })
            .collect();
        std::thread::spawn(move || {
            let _ = set_tasks(None, &tasks);
        });
    }

    pub fn end_player(&mut self) {}

    pub fn tick_player(&mut self, now: Instant) {
        self.forget_silent();
        let state = &mut self.features.player;
        let looks: Vec<u64> = state.looks.extract_if(|_, at| *at <= now).map(|(id, _)| id).collect();
        let listens: Vec<(u64, String)> = state.listens.extract_if(|_, (at, _)| *at <= now).map(|(id, (_, known))| (id, known)).collect();
        for id in looks {
            self.tell_player(id, Media::Look);
        }
        for (id, known) in listens {
            if let Some(index) = self.place(id) {
                self.listen_to(index, &known);
            }
        }
        self.mind_videos();
        let state = &self.features.player;
        let next = state.looks.values().copied().chain(state.listens.values().map(|(at, _)| *at)).min();
        if let Some(at) = next {
            self.wake_by(at);
        }
    }

    fn forget_silent(&mut self) {
        let state = &mut self.features.player;
        let gone: Vec<u64> = state.sources.iter().copied().filter(|id| !self.tabs.iter().any(|tab| tab.id == *id && tab.on_chromium())).collect();
        for id in gone {
            state.sources.remove(&id);
            state.looks.remove(&id);
            state.listens.remove(&id);
            state.covers.remove(&id);
            state.player.closed(id);
        }
    }

    pub fn player_arrived(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        tab.audible = false;
        let id = tab.id;
        let state = &mut self.features.player;
        state.listens.remove(&id);
        if !tab.on_chromium() {
            return;
        }
        state.player.navigated(id, &tab.url);
        let low = state.videos.remove(&id).is_some_and(|video| video.low);
        if let Some(view) = tab.view.as_ref().filter(|_| low) {
            view.run(RAISE);
        }
        self.listen_to(index, "quiet");
    }

    pub fn early_script(&self, index: usize) -> String {
        hook_script(self.tabs[index].panel.as_deref() == Some(OWN_PANEL))
    }

    pub fn player_loaded(&mut self, index: usize) {
        if !self.features.player.listens.contains_key(&self.tabs[index].id) {
            self.listen_to(index, if self.tabs[index].audible { "sound" } else { "quiet" });
        }
    }

    fn listen_to(&mut self, index: usize, known: &str) {
        let id = self.tabs[index].id;
        if self.tabs[index].on_chromium() {
            let code = format!("{}({})", LISTEN.trim_end(), serde_json::json!(known));
            self.ask_page(index, &code, move |browser, answer| {
                if let (Some(index), Some(state)) = (browser.place(id), answer) {
                    browser.page_heard(index, state);
                }
            });
        }
    }

    fn page_heard(&mut self, index: usize, heard: String) {
        let sound = heard == "sound";
        let tab = &mut self.tabs[index];
        tab.audible = sound;
        let (id, soon) = (tab.id, Instant::now() + SETTLE);
        let place = Place { private: self.private, panel: tab.is_aside() };
        let state = &mut self.features.player;
        if sound && state.player.heard(id, place, &tab.url, Instant::now()) {
            state.sources.insert(id);
        }
        if state.sources.contains(&id) {
            state.looks.insert(id, soon);
        }
        let host = url::Url::parse(&tab.url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
        if heard != "quiet" && (VIDEO_SITES.contains(&host.as_str()) || self.test && host == "localhost") {
            state.videos.entry(id).or_default();
        }
        let silent = heard == "quiet";
        state.listens.insert(id, (soon, heard));
        if !silent {
            self.look_for_film(index);
        }
        self.wake_by(soon);
        self.mind_videos();
        self.window.request_redraw();
    }

    fn tell_player(&mut self, id: u64, command: Media) {
        let Some(index) = self.place(id).filter(|index| self.tabs[*index].on_chromium()) else {
            return;
        };
        self.ask_page(index, &media_script(command), move |browser, answer| browser.player_answered(id, answer));
        if command != Media::Look {
            let soon = Instant::now() + SETTLE;
            self.features.player.looks.insert(id, soon);
            self.wake_by(soon);
        }
    }

    fn player_answered(&mut self, id: u64, answer: Option<String>) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        let state = &mut self.features.player;
        let outcome = state.player.answer(id, answer.as_deref(), &Heard { title: &tab.title, audible: tab.audible });
        if let Some(job) = outcome.cover {
            state.covers.insert(id, job);
        }
    }

    fn keep_looking(&mut self, card: bool) {
        let state = &mut self.features.player;
        if let Some((id, pause)) = state.player.look_again(self.private, card, self.away.is_none())
            && !state.looks.contains_key(&id)
        {
            let at = Instant::now() + pause;
            state.looks.insert(id, at);
            self.wake_by(at);
        }
    }

    fn may_fetch(&mut self, id: u64, address: &str) -> Option<String> {
        let index = self.place(id)?;
        let page = self.tabs[index].url.clone();
        let asked = Request { url: address, page: &page, referrer: None, kind: Kind::Image, method: "GET", private: self.private };
        let decision = self.delegate.shield.borrow_mut().judge(&asked);
        match decision {
            Decision::Allow => Some(address.to_owned()),
            Decision::Redirect(better) => Some(better).filter(|better| better.starts_with("https://")),
            Decision::Block => {
                self.shielded(index, Guarded::Blocked(address.to_owned()));
                None
            }
        }
    }

    fn fetch_cover(&mut self, id: u64) {
        let Some(job) = self.features.player.covers.remove(&id) else {
            return;
        };
        let address = job.address().map(str::to_owned).and_then(|address| self.may_fetch(id, &address));
        let proxy = self.way_out();
        let later = self.later();
        std::thread::spawn(move || {
            let fetched = address.and_then(|address| fetch(&address, proxy));
            let cover = job.finish(fetched);
            later(Box::new(move |browser| {
                browser.features.player.player.dress(cover);
            }));
        });
    }

    fn hang_cover(&mut self) {
        let state = &mut self.features.player;
        let Some((number, bytes)) = state.player.current(self.private).and_then(|now| now.cover) else {
            return;
        };
        if state.cover.as_ref().is_some_and(|(hung, _)| hung == number) {
            return;
        }
        let (number, bytes) = (*number, bytes.clone());
        state.cover = Some((number, None));
        let later = self.later();
        std::thread::spawn(move || {
            if let Some(picture) = decode(&bytes) {
                later(Box::new(move |browser| {
                    if let Some(egui) = &browser.egui
                        && let Some((hung, place)) = &mut browser.features.player.cover
                        && *hung == number
                    {
                        *place = Some(egui.egui_ctx.load_texture("cover", picture, TextureOptions::LINEAR));
                    }
                }));
            }
        });
    }

    fn in_sight(&self, index: usize) -> bool {
        self.is_popped(index) || self.is_shown(index) && self.window.is_minimized() != Some(true)
    }

    pub fn mind_videos(&mut self) {
        if self.features.player.videos.is_empty() {
            return;
        }
        let now = Instant::now();
        let after = if self.test { LOWER_AFTER_IN_TESTS } else { LOWER_AFTER };
        let mut videos = std::mem::take(&mut self.features.player.videos);
        videos.retain(|id, _| self.place(*id).is_some_and(|index| self.tabs[index].on_chromium()));
        for (id, video) in &mut videos {
            let id = *id;
            let index = self.place(id).expect("only known tabs are kept");
            if !self.settings.background_quality || self.in_sight(index) {
                video.at = None;
                if std::mem::take(&mut video.low)
                    && let Some(view) = &self.tabs[index].view
                {
                    view.run(RAISE);
                }
            } else if !video.low {
                let at = *video.at.get_or_insert(now + after);
                if at > now {
                    self.wake_by(at);
                    continue;
                }
                video.at = None;
                video.low = true;
                self.ask_page(index, &format!("{}()", LOWER.trim_end()), move |browser, answer| {
                    let Some(video) = browser.features.player.videos.get_mut(&id).filter(|video| video.low) else {
                        return;
                    };
                    match answer.as_deref() {
                        Some("low") => {}
                        Some("later") => *video = Video { low: false, at: None },
                        _ => {
                            browser.features.player.videos.remove(&id);
                        }
                    }
                    browser.mind_videos();
                });
            }
        }
        self.features.player.videos.extend(videos);
    }

    pub fn run_player(&mut self, command: Command) -> bool {
        let control = match command {
            Command::PlayPause => Control::Toggle,
            Command::NextTrack => Control::Next,
            Command::PreviousTrack => Control::Previous,
            _ => return false,
        };
        self.forget_silent();
        let now = self.features.player.player.current(self.private).map(|now| (now.source, control.enabled(now.track)));
        match now {
            Some((id, true)) => self.tell_player(id, control.command()),
            Some(_) => {}
            None => self.tell_user(t("Nothing is playing.").to_owned()),
        }
        true
    }

    pub fn player_panel(&self, id: &str) -> Option<Panel> {
        let panel = self.settings.player.panel();
        let url = panel.url().filter(|_| panel.id() == id)?;
        let icon = SERVICES.iter().find(|service| service.id == id).and_then(|service| service.icon);
        Some(Panel { id: id.to_owned(), name: panel.name(), url: url.to_owned(), icon: icon.map(str::to_owned) })
    }

    pub fn panel_of(&self, id: &str) -> Option<Panel> {
        self.settings.panels.iter().find(|panel| panel.id == id).cloned().or_else(|| self.player_panel(id))
    }

    fn press_player(&mut self) {
        let chosen = self.settings.player.panel().id();
        let service = Aside::Site(chosen.to_owned());
        let own = Aside::Own(Page::Player);
        let silent = self.features.player.player.current(self.private).is_none();
        let show_service = chosen != CHOOSER_PANEL && self.aside.as_ref() != Some(&own) && (silent || self.aside.as_ref() == Some(&service));
        self.toggle_aside(if show_service { service } else { own });
    }

    fn choose_service(&mut self, service: &str) {
        let typed = self.features.player.typed.clone();
        let Some(change) = self.settings.player.choose(service, &typed) else {
            self.features.player.wrong = true;
            return;
        };
        self.features.player.wrong = false;
        let kept = |id: &str| self.settings.panels.iter().any(|panel| panel.id == id);
        let old = change.closes.filter(|id| !kept(id)).and_then(|id| self.tabs.iter().position(|tab| tab.panel.as_deref() == Some(id)));
        if let Some(index) = old {
            self.forget_aside(index);
        }
        let mut settings = self.settings.clone();
        settings.player = change.settings;
        self.act(Action::Change(settings));
        let panel = Aside::Site(self.settings.player.panel().id().to_owned());
        if self.aside.as_ref() != Some(&panel) {
            self.toggle_aside(panel);
        }
    }

    fn show_playing(&mut self, id: u64) {
        let Some(index) = self.place(id) else {
            return;
        };
        match self.tabs[index].panel.clone().map(Aside::Site) {
            Some(panel) if self.aside.as_ref() != Some(&panel) => self.toggle_aside(panel),
            Some(_) => {}
            None => self.select(index),
        }
    }

    fn player_spot(&mut self, name: &str, response: &Response) {
        if self.test {
            self.features.player.spots.insert(name.to_owned(), response.rect.center().into());
        }
    }

    pub fn draw_player(&mut self, ui: &mut Ui, narrow: bool) {
        self.forget_silent();
        if let Some(id) = self.features.player.player.current(self.private).map(|now| now.source) {
            self.fetch_cover(id);
        }
        self.hang_cover();
        self.keep_looking(true);
        self.column(ui, |this, ui| {
            let look = this.look;
            if !narrow {
                heading(ui, t("Player"));
            }
            this.draw_card(ui, &look);
            section(ui, t("Music"));
            let how = t("Pick a service. It opens in the side panel and keeps playing when the panel is closed. Next time the button opens it at once.");
            ui.add(Label::new(RichText::new(how).color(look.quiet)).wrap());
            ui.add_space(8.0);
            for service in SERVICES.iter().filter(|service| !service.locked) {
                this.draw_service(ui, &look, service);
            }
            section(ui, t("Another service"));
            this.draw_own_service(ui, &look);
            section(ui, t("Without full songs"));
            let why = t("These services lock their songs with Widevine, a closed component by Google that Odin does not contain.");
            ui.add(Label::new(RichText::new(why).color(look.quiet)).wrap());
            ui.add_space(8.0);
            for service in SERVICES.iter().filter(|service| service.locked) {
                this.draw_service(ui, &look, service);
            }
        });
    }

    fn draw_card(&mut self, ui: &mut Ui, look: &Look) {
        let state = &self.features.player;
        let Some(now) = state.player.current(self.private) else {
            field(look).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(t("Nothing is playing.")).color(look.quiet));
            });
            return;
        };
        let (id, track, site, panel) = (now.source, now.track.clone(), now.site.to_owned(), now.panel);
        let cover = state.cover.as_ref().filter(|(number, _)| now.cover.is_some_and(|(shown, _)| shown == number)).and_then(|(_, picture)| picture.as_ref()).map(TextureHandle::id);
        for text in [&track.title, &track.artist] {
            self.fonts.for_text(ui.ctx(), text);
        }
        field(look).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (place, _) = ui.allocate_exact_size(vec2(104.0, 104.0), Sense::hover());
                match cover {
                    Some(picture) => Image::from_texture((picture, place.size())).corner_radius(look.small_corners()).paint_at(ui, place),
                    None => {
                        ui.painter().rect_filled(place, look.small_corners(), look.raised);
                        draw::icon(ui.painter(), "disc-3", place.center(), 34.0, look.quiet);
                    }
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    ui.add(Label::new(RichText::new(&track.title).font(FontId::new(17.0, fonts::strong()))).truncate());
                    if !track.artist.is_empty() {
                        ui.add(Label::new(&track.artist).truncate());
                    }
                    let place = tf(place_text(panel), &[("site", &site)]);
                    ui.add(Label::new(RichText::new(place).color(look.quiet).size(12.5)).truncate());
                    ui.add_space(4.0);
                    let show = ui.button(t("Show the page"));
                    self.player_spot("show", &show);
                    if show.clicked() {
                        self.actions.push(Action::Do(Box::new(move |browser| browser.show_playing(id))));
                    }
                });
            });
            ui.add_space(8.0);
            self.draw_position(ui, look, id, &track);
            ui.horizontal(|ui| {
                for control in Control::ALL {
                    let (place, _) = ui.allocate_exact_size(vec2(36.0, 34.0), Sense::hover());
                    let response = button(ui, look, place, sign(control, track.playing), control.enabled(&track), t(control.text(track.playing)));
                    self.player_spot(&format!("{control:?}"), &response);
                    if response.clicked() {
                        self.actions.push(Action::Do(Box::new(move |browser| browser.tell_player(id, control.command()))));
                    }
                }
                if let Some(volume) = track.volume {
                    ui.add_space(10.0);
                    let (place, _) = ui.allocate_exact_size(vec2(20.0, 34.0), Sense::hover());
                    draw::icon(ui.painter(), if volume > 0.0 { "volume-2" } else { "volume-x" }, place.center(), 16.0, look.quiet);
                    ui.spacing_mut().slider_width = (ui.available_width() - 4.0).clamp(40.0, 160.0);
                    let mut loud = volume * 100.0;
                    let slider = ui.add(Slider::new(&mut loud, 0.0..=100.0).show_value(false)).on_hover_text(t("Volume"));
                    self.player_spot("volume", &slider);
                    if slider.changed() {
                        self.actions.push(Action::Do(Box::new(move |browser| browser.tell_player(id, Media::Volume(loud / 100.0)))));
                    }
                }
            });
        });
    }

    fn draw_position(&mut self, ui: &mut Ui, look: &Look, id: u64, track: &Track) {
        let Some(whole) = track.duration.filter(|whole| *whole > 0.0) else {
            return;
        };
        ui.horizontal(|ui| {
            let mut time = self.features.player.seeking.unwrap_or(track.time).min(whole);
            let small = |text: String| RichText::new(text).color(look.quiet).size(12.0);
            ui.label(small(clock(time)));
            let end = line(ui, &clock(whole), 12.0, look.quiet, 80.0);
            ui.spacing_mut().slider_width = (ui.available_width() - end.size().x - 14.0).max(40.0);
            let slider = ui.add(Slider::new(&mut time, 0.0..=whole).show_value(false)).on_hover_text(t("Position"));
            self.player_spot("position", &slider);
            ui.label(small(clock(whole)));
            self.features.player.seeking = slider.dragged().then_some(time);
            if slider.drag_stopped() || slider.changed() && !slider.dragged() {
                self.actions.push(Action::Do(Box::new(move |browser| browser.tell_player(id, Media::Seek(time)))));
            }
        });
    }

    fn draw_service(&mut self, ui: &mut Ui, look: &Look, service: &'static Service) {
        let chosen = self.settings.player.panel().id() == service.id;
        let width = ui.available_width() - 56.0;
        let note = service.note.map(|note| ui.painter().layout(t(note).to_owned(), FontId::proportional(12.5), look.quiet, width));
        let height = note.as_ref().map_or(40.0, |note| note.size().y + 33.0);
        let (place, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        if response.hovered() || chosen {
            ui.painter().rect_filled(place, look.small_corners(), if chosen { look.tint } else { look.hover });
        }
        let color = if chosen { look.accent } else { look.ink };
        let middle = pos2(place.min.x + 22.0, place.center().y);
        match service.icon.filter(|name| draw::has_brand(name)) {
            Some(name) => draw::icon(ui.painter(), &format!("brand:{name}"), middle, 20.0, color),
            None => draw::icon(ui.painter(), "disc-3", middle, 20.0, color),
        }
        let left = place.min.x + 46.0;
        let name = line(ui, service.name, 13.0, color, width);
        let tall = name.size().y + note.as_ref().map_or(0.0, |note| note.size().y);
        let top = place.center().y - tall / 2.0;
        let under = top + name.size().y;
        ui.painter().galley(pos2(left, top), name, color);
        if let Some(note) = note {
            ui.painter().galley(pos2(left, under), note, look.quiet);
        }
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, service.name));
        crate::view::ring(ui, look, &response);
        self.player_spot(service.id, &response);
        if response.clicked() {
            self.actions.push(Action::Do(Box::new(move |browser| browser.choose_service(service.id))));
        }
    }

    fn draw_own_service(&mut self, ui: &mut Ui, look: &Look) {
        let mut typed = std::mem::take(&mut self.features.player.typed);
        let mut open = false;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = ui.add(Button::new(t("Open")).min_size(vec2(0.0, 34.0)));
                self.player_spot("open", &button);
                open |= button.clicked();
                field(look).show(ui, |ui| {
                    let edit = TextEdit::singleline(&mut typed).frame(Frame::NONE).desired_width(f32::INFINITY).hint_text(t("Any address, like radio.garden"));
                    let edit = ui.add(edit);
                    self.player_spot("address", &edit);
                    if edit.changed() {
                        self.features.player.wrong = false;
                    }
                    open |= edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                });
            });
        });
        self.features.player.typed = typed;
        if self.features.player.wrong {
            ui.label(RichText::new(t("Enter an address like radio.garden")).color(look.danger));
        }
        if open {
            self.actions.push(Action::Do(Box::new(|browser| browser.choose_service(OWN_SERVICE))));
        }
        if let Some(panel) = self.player_panel(OWN_PANEL) {
            self.fonts.for_text(ui.ctx(), &panel.name);
            ui.add_space(6.0);
            if quiet_button(ui, &address::short(&panel.url)) {
                self.actions.push(Action::Do(Box::new(|browser| browser.toggle_aside(Aside::Site(OWN_PANEL.to_owned())))));
            }
        }
    }

    pub fn draw_player_button(&mut self, ui: &mut Ui, place: Rect) {
        let look = self.look;
        let now = self.features.player.player.current(self.private).map(|now| (now.track.playing, now.track.title.clone()));
        let playing = now.as_ref().is_some_and(|(playing, _)| *playing);
        let response = button(ui, &look, place, if playing { "audio-lines" } else { "music" }, true, t("Player"));
        self.player_spot("button", &response);
        if playing {
            ui.painter().circle_filled(pos2(place.max.x - 6.0, place.min.y + 7.0), 2.5, look.accent);
            self.keep_looking(false);
        }
        if response.clicked() {
            self.actions.push(Action::Do(Box::new(|browser| browser.press_player())));
        }
        if let Some((_, title)) = now {
            self.fonts.for_text(ui.ctx(), &title);
            response.on_hover_text(title);
        }
    }

    pub fn player_facts(&self) -> serde_json::Value {
        let state = &self.features.player;
        let now = state.player.current(self.private).map(|now| {
            let track = now.track;
            serde_json::json!({
                "tab": now.source, "title": track.title, "artist": track.artist, "playing": track.playing, "time": track.time, "duration": track.duration,
                "volume": track.volume, "next": track.next, "previous": track.previous, "site": now.site, "panel": now.panel,
                "cover": state.cover.as_ref().is_some_and(|(number, picture)| picture.is_some() && now.cover.is_some_and(|(shown, _)| shown == number)),
            })
        });
        let audible: Vec<u64> = self.tabs.iter().filter(|tab| tab.audible).map(|tab| tab.id).collect();
        let low: Vec<u64> = state.videos.iter().filter(|(_, video)| video.low).map(|(id, _)| *id).collect();
        serde_json::json!({
            "now": now, "audible": audible, "low": low, "looking": state.looks.len(), "service": self.settings.player.service, "wrong": state.wrong, "spots": state.spots,
        })
    }
}
