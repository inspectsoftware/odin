use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align2, Color32, FontId, Frame, Galley, Id, Key, Mesh, Modal, Popup, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use odin_lang::{t, tf};

use crate::address::{self, ENGINES, Engine};
use crate::browser::{Action, Browser, LINGER, Page};
use crate::draw;
use crate::fonts;
use crate::ravens::{Arrival, Corner, View, spot_for};
use odin_mods::{DialSize, Wallpaper};

use crate::settings::Dial;
use crate::system;
use crate::theme::{Look, blend};

const WIDTH: f32 = 820.0;
const GAP: f32 = 26.0;
const TILES: f32 = 10.0;
const SEARCH: f32 = 48.0;

pub struct DialEditor {
    index: Option<usize>,
    url: String,
    name: String,
    fresh: bool,
}

struct Plan {
    left: f32,
    width: f32,
    time: Option<(Arc<Galley>, f32)>,
    date: Option<Arc<Galley>>,
    secret: Option<Arc<Galley>>,
    columns: usize,
    tile: Vec2,
    height: f32,
}

fn text(ui: &Ui, text: String, font: FontId, spacing: f32, color: Color32) -> Arc<Galley> {
    let format = TextFormat { font_id: font, extra_letter_spacing: spacing, color, ..Default::default() };
    ui.painter().layout_job(LayoutJob::single_section(text, format))
}

fn short(ui: &Ui, name: &str, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(name.to_owned(), FontId::proportional(12.0), color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

fn site_icon(ui: &Ui, look: &Look, icon: Option<&str>, name: &str, center: Pos2, size: f32, color: Color32) {
    if let Some(icon) = icon.filter(|icon| draw::has_brand(icon)) {
        draw::icon(ui.painter(), &format!("brand:{icon}"), center, size, color);
        return;
    }
    let letter = name.chars().next().map_or_else(|| "?".to_owned(), |letter| letter.to_uppercase().collect());
    ui.painter().rect_filled(Rect::from_center_size(center, vec2(size, size)), size * 0.28, look.tint);
    ui.painter().text(center, Align2::CENTER_CENTER, letter, FontId::new(size * 0.62, fonts::strong()), look.accent);
}

pub fn engine_icon(ui: &Ui, look: &Look, engine: &Engine, center: Pos2, color: Color32) {
    site_icon(ui, look, Some(engine.id), engine.name, center, 16.0, color);
}

fn dial_from(url: &str, name: &str, old: Option<&Dial>) -> Option<Dial> {
    let url = url.trim();
    let full = if url.starts_with("http://") || url.starts_with("https://") { url.to_owned() } else { format!("https://{url}") };
    let full = url::Url::parse(&full).ok().filter(|_| !url.is_empty())?;
    let host = full.host_str()?.trim_start_matches("www.").to_owned();
    let name = if name.trim().is_empty() { host } else { name.trim().to_owned() };
    let icon = old.filter(|old| old.url == full.as_str()).and_then(|old| old.icon.clone());
    Some(Dial { name, url: full.into(), icon })
}

fn moved<T>(mut list: Vec<T>, from: usize, to: usize) -> Vec<T> {
    let item = list.remove(from);
    list.insert(if from < to { to - 1 } else { to }, item);
    list
}

impl Browser {
    pub fn draw_start(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let plan = self.plan_start(ui, area);
        let top = ((area.height() - plan.height) / 2.0).max(48.0);
        let offset = Id::new(("start scroll", self.tab().id));
        let scrolled: f32 = ui.data(|data| data.get_temp(offset)).unwrap_or(0.0);
        self.draw_wall(ui, area, &plan, area.min.y + top - scrolled);
        let output = ScrollArea::vertical().auto_shrink(false).id_salt("start").show(ui, |ui| {
            let corner = ui.max_rect().min;
            ui.allocate_space(vec2(1.0, plan.height + top * 2.0 - 1.0));
            self.draw_column(ui, &plan, corner.y + top);
        });
        ui.data_mut(|data| data.insert_temp(offset, output.state.offset.y));
        if output.state.offset.y != scrolled {
            ui.ctx().request_repaint();
        }
        self.draw_dial_editor(ui);
    }

    fn quiet_on_wallpaper(&self) -> Color32 {
        match self.worn.look.wallpaper {
            Wallpaper::Ridges | Wallpaper::Image => blend(self.look.quiet, self.look.ink, 0.6),
            Wallpaper::Eye | Wallpaper::Plain => self.look.quiet,
        }
    }

    fn plan_start(&mut self, ui: &mut Ui, area: Rect) -> Plan {
        let look = self.look;
        let pad = (area.width() * 0.07).clamp(20.0, 104.0);
        let width = area.width().min(WIDTH) - pad * 2.0;
        let mut plan =
            Plan { left: area.min.x + pad, width, time: None, date: None, secret: None, columns: 1, tile: Vec2::ZERO, height: 0.0 };
        if self.worn.look.show_clock {
            let size = (area.width() * 0.1).clamp(60.0, 112.0);
            let (hour, minute, second) = system::clock();
            let time = if self.worn.look.clock_24h { format!("{hour:02}:{minute:02}") } else { format!("{}:{minute:02}", (hour + 11) % 12 + 1) };
            let date = system::day(odin_lang::language());
            self.fonts.for_text(ui.ctx(), &date);
            plan.time = Some((text(ui, time, FontId::new(size, fonts::display()), size * -0.045, look.ink), size));
            plan.date = Some(text(ui, date, FontId::proportional(16.0), 0.0, self.quiet_on_wallpaper()));
            plan.height += size * 0.95 + 12.0 + 23.0 + GAP;
            self.wake_by(Instant::now() + Duration::from_secs(60 - u64::from(second.min(59))));
        }
        if self.worn.look.show_search {
            plan.height += SEARCH + GAP;
        }
        let base = dial_width(self.worn.look.dial_size);
        plan.columns = (((width + TILES) / (base + TILES)).floor() as usize).max(1);
        plan.tile = vec2((width - TILES * (plan.columns - 1) as f32) / plan.columns as f32, base * 0.82);
        let rows = (self.settings.dials.len() + 1).div_ceil(plan.columns) as f32;
        plan.height += rows * (plan.tile.y + TILES) - TILES;
        if self.private {
            let words = t("Private window. History, cookies and site data disappear when you close this window. Your internet provider and the sites you visit can still see you.");
            let words = ui.painter().layout(words.to_owned(), FontId::proportional(14.0), self.quiet_on_wallpaper(), width.min(460.0));
            plan.height += GAP + words.size().y;
            plan.secret = Some(words);
        }
        plan
    }

    fn draw_wall(&mut self, ui: &mut Ui, area: Rect, plan: &Plan, top: f32) {
        let look = self.look;
        match self.worn.look.wallpaper {
            Wallpaper::Eye => self.draw_eye(ui, area, plan, top),
            Wallpaper::Ridges => draw_ridges(ui, area, &look),
            Wallpaper::Plain => {}
            Wallpaper::Image => {
                if let Some(picture) = self.picture_of(odin_mods::Place::Wallpaper) {
                    let size = picture.size_vec2();
                    let shown = area.size() / (area.width() / size.x).max(area.height() / size.y) / size;
                    let part = Rect::from_center_size(pos2(0.5, 0.5), shown);
                    ui.painter().image(picture.id(), area, part, Color32::WHITE);
                    let dim = f32::from(self.worn.look.wallpaper_dim.min(100)) / 100.0;
                    ui.painter().rect_filled(area, 0.0, look.base.gamma_multiply(dim));
                }
            }
        }
    }

    fn draw_eye(&mut self, ui: &mut Ui, area: Rect, plan: &Plan, top: f32) {
        let look = self.look;
        let origin = area.min.to_vec2();
        let mut words = Vec::new();
        let mut from = top;
        let mut clock_end = 0.0;
        if let (Some((time, size)), Some(date)) = (&plan.time, &plan.date) {
            let place = |galley: &Galley, y: f32| Rect::from_min_size(pos2(plan.left, y) - origin, galley.size());
            let clock = place(time, from + (size * 0.95 - time.size().y) / 2.0).union(place(date, from + size * 0.95 + 12.0));
            clock_end = clock.max.x;
            words.push(clock);
            from += size * 0.95 + 12.0 + 23.0 + GAP;
        }
        let corner = Corner { left: clock_end, right: plan.left + plan.width - area.min.x, bottom: from - area.min.y };
        if self.worn.look.show_search {
            from += SEARCH + GAP;
        }
        let last = self.settings.dials.len();
        words.push(Rect::from_min_size(plan.tile_at(last, from) - origin, plan.tile));
        if let Some(secret) = &plan.secret {
            let rows = (last / plan.columns + 1) as f32;
            let place = pos2(plan.left, from + rows * (plan.tile.y + TILES) - TILES + GAP) - origin;
            let last = words.pop().expect("the last tile was added");
            words.push(last.union(Rect::from_min_size(place, secret.size())));
        }
        let spot = spot_for(area.size(), Some(corner));

        let awake = self.away.is_none_or(|away| away.elapsed() < LINGER) && self.is_in_sight(Page::Start);
        let moves = self.worn.look.wallpaper_motion && system::animations();
        if !self.tab().arrived {
            let arrival = match (moves && self.settings.intro, self.opened) {
                (false, _) => Arrival::None,
                (true, false) => Arrival::Full,
                (true, true) => Arrival::Short,
            };
            self.opened = true;
            self.tab_mut().arrived = true;
            self.ravens.lock().expect("the mark is whole").arrive(arrival);
        }
        let pointer = ui.input(|input| input.pointer.latest_pos()).filter(|at| area.contains(*at)).map(|at| at - origin);
        let view = View { look, scale: ui.ctx().pixels_per_point(), spot, words, pointer, moves: moves && awake, still: !moves, rate: self.screen_rate() };
        let mut ravens = self.ravens.lock().expect("the mark is whole");
        let next = ravens.show(view, self.hold);
        if ravens.failed() {
            if let Some((_, large)) = &self.marks {
                let place = Rect::from_center_size(spot.center + origin, Vec2::splat(spot.radius * 2.0));
                draw::mark(ui, large, place, look.accent.gamma_multiply(0.3 * spot.dim));
            }
            return;
        }
        drop(ravens);
        let ravens = self.ravens.clone();
        ui.painter().add(egui::PaintCallback {
            rect: area,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                ravens.lock().expect("the mark is whole").paint(painter.gl(), info.viewport_in_pixels());
            })),
        });
        match next {
            Some(Duration::ZERO) => ui.ctx().request_repaint(),
            Some(wait) => self.wake_by(Instant::now() + wait),
            None => {}
        }
    }

    fn draw_column(&mut self, ui: &mut Ui, plan: &Plan, mut top: f32) {
        let look = self.look;
        if let (Some((time, size)), Some(date)) = (&plan.time, &plan.date) {
            ui.painter().galley(pos2(plan.left - size * 0.05, top + (size * 0.95 - time.size().y) / 2.0), time.clone(), look.ink);
            ui.painter().galley(pos2(plan.left, top + size * 0.95 + 12.0), date.clone(), look.quiet);
            top += size * 0.95 + 12.0 + 23.0 + GAP;
        }
        if self.worn.look.show_search {
            self.draw_search(ui, Rect::from_min_size(pos2(plan.left, top), vec2(plan.width, SEARCH)));
            top += SEARCH + GAP;
        }
        self.draw_dials(ui, plan, top);
        if let Some(secret) = &plan.secret {
            let rows = (self.settings.dials.len() / plan.columns + 1) as f32;
            ui.painter().galley(pos2(plan.left, top + rows * (plan.tile.y + TILES) - TILES + GAP), secret.clone(), look.quiet);
        }
    }

    fn draw_search(&mut self, ui: &mut Ui, place: Rect) {
        let look = self.look;
        let id = Id::new("start search");
        let focused = ui.memory(|memory| memory.has_focus(id));
        let border = if focused { Stroke::new(2.0_f32, look.accent) } else { Stroke::new(1.0_f32, look.line) };
        ui.painter().rect(place, 10.0, look.surface, border, StrokeKind::Inside);
        let engine = address::engine_by_id(&self.settings.engine);

        let button = Rect::from_min_size(place.min + vec2(7.0, 7.0), vec2(49.0, 34.0));
        let response = ui.interact(button, id.with("engine"), Sense::click());
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
        let color = if response.hovered() || open { look.ink } else { look.quiet };
        if response.hovered() || open {
            ui.painter().rect_filled(button, 7.0, look.hover);
        }
        let (own, name) = (self.settings.engine == "custom", self.search_name());
        if own {
            draw::icon(ui.painter(), "search", pos2(button.min.x + 16.0, button.center().y), 15.0, color);
        } else {
            engine_icon(ui, &look, engine, pos2(button.min.x + 16.0, button.center().y), color);
        }
        draw::icon(ui.painter(), "chevron-down", pos2(button.min.x + 35.0, button.center().y), 12.0, color);
        let response = response.on_hover_text(tf("{engine}. Choose another search engine", &[("engine", &name)]));
        Popup::menu(&response).gap(8.0).show(|ui| self.draw_engines(ui, id));

        let inner = Rect::from_min_max(pos2(place.min.x + 64.0, place.min.y), pos2(place.max.x - 18.0, place.max.y));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            let edit = TextEdit::singleline(&mut self.search)
                .id(id)
                .frame(Frame::NONE)
                .font(FontId::proportional(15.0))
                .vertical_align(egui::Align::Center)
                .hint_text(RichText::new(tf("Search with {engine}", &[("engine", &name)])).color(look.quiet));
            let response = ui.add_sized(inner.size(), edit);
            self.fonts.for_text(ui.ctx(), &self.search);
            if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) && !self.search.trim().is_empty() {
                self.actions.push(Action::Go(self.search.clone()));
            }
        });
    }

    pub fn draw_engines(&mut self, ui: &mut Ui, field: Id) {
        let look = self.look;
        ui.set_width(210.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for engine in ENGINES.iter().map(Some).chain([None]) {
            let (id, name) = engine.map_or(("custom", t("Your own search engine")), |engine| (engine.id, engine.name));
            let (row, response) = ui.allocate_exact_size(vec2(210.0, 33.0), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(row, 7.0, look.hover);
            }
            let color = if self.settings.engine == id { look.accent } else { look.ink };
            let middle = pos2(row.min.x + 18.0, row.center().y);
            match engine {
                Some(engine) => engine_icon(ui, &look, engine, middle, color),
                None => draw::icon(ui.painter(), "search", middle, 15.0, color),
            }
            let name = crate::view::line(ui, name, 13.0, color, row.width() - 45.0);
            ui.painter().galley(pos2(row.min.x + 37.0, row.center().y - name.size().y / 2.0), name.clone(), color);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name.text()));
            if response.clicked() {
                let mut settings = self.settings.clone();
                settings.engine = id.to_owned();
                self.actions.push(Action::Change(settings));
                if engine.is_some() {
                    ui.memory_mut(|memory| memory.request_focus(field));
                } else {
                    self.actions.push(Action::Do(Box::new(|browser| browser.show_settings(crate::prefs::Part::General))));
                }
            }
        }
    }

    fn draw_dials(&mut self, ui: &mut Ui, plan: &Plan, top: f32) {
        let look = self.look;
        let base = dial_width(self.worn.look.dial_size);
        let dials = self.settings.dials.clone();
        self.tiles = (0..=dials.len()).map(|index| Rect::from_min_size(plan.tile_at(index, top), plan.tile).center()).collect();
        for (index, dial) in dials.iter().enumerate() {
            let place = Rect::from_min_size(plan.tile_at(index, top), plan.tile);
            let id = Id::new(("dial", index, &dial.url));
            let response = ui.interact(place, id, Sense::click_and_drag());
            let pencil = Rect::from_min_size(pos2(place.max.x - 27.0, place.min.y + 3.0), vec2(24.0, 24.0));
            let over = response.hovered() || response.contains_pointer();
            ui.painter().rect_filled(place, 10.0, if over { look.raised } else { look.surface });
            let height = base * 0.25 + 9.0 + 17.0;
            let icon = pos2(place.center().x, place.center().y - height / 2.0 + base * 0.125);
            self.fonts.for_text(ui.ctx(), &dial.name);
            site_icon(ui, &look, dial.icon.as_deref(), &dial.name, icon, base * 0.25, look.ink);
            let name = short(ui, &dial.name, look.ink, plan.tile.x - 12.0);
            ui.painter().galley(pos2(place.center().x - name.size().x / 2.0, icon.y + base * 0.125 + 9.0), name, look.ink);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, &dial.name));

            response.dnd_set_drag_payload(index);
            if let Some(from) = response.dnd_hover_payload::<usize>().filter(|from| **from != index) {
                ui.painter().rect_filled(Rect::from_min_size(place.min - vec2(5.0, 0.0), vec2(3.0, place.height())), 1.0, look.accent);
                if response.dnd_release_payload::<usize>().is_some() {
                    self.keep_dials(moved(dials.clone(), *from, index));
                }
            }
            let hint = Response::on_hover_text(response.clone(), &dial.url);
            if over || ui.memory(|memory| memory.has_focus(id.with("edit"))) {
                let edit = ui.interact(pencil, id.with("edit"), Sense::click()).on_hover_text(t("Edit"));
                if edit.hovered() {
                    ui.painter().rect_filled(pencil, 7.0, look.hover);
                }
                draw::icon(ui.painter(), "pencil", pencil.center(), 13.0, if edit.hovered() { look.ink } else { look.quiet });
                edit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tf("Edit {name}", &[("name", &dial.name)])));
                if edit.clicked() {
                    self.dial_editor = Some(DialEditor { index: Some(index), url: dial.url.clone(), name: dial.name.clone(), fresh: true });
                    continue;
                }
            }
            if hint.middle_clicked() || hint.clicked() && ui.input(|input| input.modifiers.ctrl) {
                self.actions.push(Action::OpenInNewTab(dial.url.clone()));
            } else if hint.clicked() {
                self.actions.push(Action::Open(dial.url.clone()));
            }
        }

        let place = Rect::from_min_size(plan.tile_at(dials.len(), top), plan.tile);
        let response = ui.interact(place, Id::new("add dial"), Sense::click());
        let fill = if response.hovered() { look.raised } else { Color32::TRANSPARENT };
        ui.painter().rect(place, 10.0, fill, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
        let icon = pos2(place.center().x, place.center().y - 13.0);
        let quiet = if response.hovered() { look.quiet } else { self.quiet_on_wallpaper() };
        draw::icon(ui.painter(), "plus", icon, base * 0.25, quiet);
        let name = short(ui, t("Add"), quiet, plan.tile.x - 12.0);
        ui.painter().galley(pos2(place.center().x - name.size().x / 2.0, icon.y + base * 0.125 + 9.0), name, quiet);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Add a site")));
        if response.clicked() {
            self.dial_editor = Some(DialEditor { index: None, url: String::new(), name: String::new(), fresh: true });
        }
    }

    fn keep_dials(&mut self, dials: Vec<Dial>) {
        let mut settings = self.settings.clone();
        settings.dials = dials;
        self.actions.push(Action::Change(settings));
    }

    fn draw_dial_editor(&mut self, ui: &mut Ui) {
        let Some(mut editor) = self.dial_editor.take() else {
            return;
        };
        let look = self.look;
        let old = editor.index.and_then(|index| self.settings.dials.get(index)).cloned();
        let (mut save, mut remove, mut cancel) = (false, false, false);
        let frame = Frame::popup(&ui.ctx().global_style()).inner_margin(20.0);
        let shown = Modal::new(Id::new("edit dial")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.spacing_mut().button_padding = vec2(14.0, 6.0);
            let title = if old.is_some() { t("Edit site") } else { t("Add a site") };
            ui.label(RichText::new(title).font(FontId::new(17.0, fonts::strong())));
            for (value, hint, first) in [(&mut editor.url, t("Address, like bbc.com"), true), (&mut editor.name, t("Name"), false)] {
                let edit = TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(11, 8));
                let response = ui.add(edit);
                self.fonts.for_text(ui.ctx(), value);
                if first && editor.fresh {
                    response.request_focus();
                }
                save |= response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            }
            editor.fresh = false;
            ui.horizontal(|ui| {
                let size = vec2(0.0, 32.0);
                if old.is_some() {
                    remove = ui.add(egui::Button::new(RichText::new(t("Remove")).color(look.danger)).min_size(size)).clicked();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = egui::Button::new(RichText::new(t("Save")).color(look.on_accent)).fill(look.accent);
                    save |= ui.add(button.min_size(size)).clicked();
                    cancel = ui.add(egui::Button::new(t("Cancel")).min_size(size)).clicked();
                });
            });
        });
        let mut dials = self.settings.dials.clone();
        let index = editor.index.unwrap_or(dials.len());
        if remove && index < dials.len() {
            dials.remove(index);
            self.keep_dials(dials);
        } else if let Some(dial) = save.then(|| dial_from(&editor.url, &editor.name, old.as_ref())).flatten() {
            match dials.get_mut(index) {
                Some(place) => *place = dial,
                None => dials.push(dial),
            }
            self.keep_dials(dials);
        } else if !cancel && !shown.should_close() {
            editor.fresh = save;
            self.dial_editor = Some(editor);
        }
    }
}

impl Plan {
    fn tile_at(&self, index: usize, top: f32) -> Pos2 {
        let (row, column) = (index / self.columns, index % self.columns);
        pos2(self.left + column as f32 * (self.tile.x + TILES), top + row as f32 * (self.tile.y + TILES))
    }
}

fn dial_width(size: DialSize) -> f32 {
    match size {
        DialSize::Small => 74.0,
        DialSize::Medium => 92.0,
        DialSize::Large => 122.0,
    }
}

pub fn draw_ridges(ui: &Ui, area: Rect, look: &Look) {
    let scale = (area.width() / 1600.0).max(area.height() / 900.0);
    let corner = pos2(area.center().x - 800.0 * scale, area.max.y - 900.0 * scale);
    let painter = ui.painter().with_clip_rect(area);
    for layer in 0..6 {
        let k = layer as f32;
        let color = blend(look.base, look.accent, 0.3 - k * 0.05);
        let mut mesh = Mesh::default();
        let mut edge = Vec::new();
        for step in 0..=160 {
            let x = step as f32 * 10.0;
            let height = 360.0 + k * 88.0
                - (x / (210.0 - k * 17.0) + k * 1.9).sin().abs() * (150.0 - k * 13.0)
                - (x / 47.0 + k * 3.0).sin() * 9.0
                - (x / 19.0 + k).sin() * 4.0;
            let at = corner + vec2(x, height) * scale;
            edge.push(at);
            mesh.colored_vertex(at, color);
            mesh.colored_vertex(pos2(at.x, area.max.y), color);
            if step > 0 {
                let last = mesh.vertices.len() as u32;
                mesh.add_triangle(last - 4, last - 3, last - 2);
                mesh.add_triangle(last - 3, last - 2, last - 1);
            }
        }
        painter.add(Shape::mesh(mesh));
        painter.line(edge, Stroke::new(1.0_f32, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_tiles_are_completed() {
        let dial = dial_from(" bbc.com ", "", None).unwrap();
        assert_eq!((dial.url.as_str(), dial.name.as_str()), ("https://bbc.com/", "bbc.com"));
        assert!(dial_from("  ", "Nothing", None).is_none());
        let old = Dial { name: "GitHub".into(), url: "https://github.com/".into(), icon: Some("github".into()) };
        assert_eq!(dial_from("github.com", "Code", Some(&old)).unwrap().icon.as_deref(), Some("github"));
        assert_eq!(dial_from("gitlab.com", "Code", Some(&old)).unwrap().icon, None);
    }

    #[test]
    fn a_tile_is_put_before_the_one_it_was_dropped_on() {
        assert_eq!(moved(vec![0, 1, 2, 3], 0, 2), [1, 0, 2, 3]);
        assert_eq!(moved(vec![0, 1, 2, 3], 3, 1), [0, 3, 1, 2]);
    }
}
