use std::time::Instant;

use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Align2, Area, Button, Color32, FontId, Frame, Id, Key, Label, Layout, Margin, Modal, Modifiers,
    Order, Popup, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, Slider, TextEdit, TextStyle, TextWrapMode, Ui,
    UiBuilder, Vec2, WidgetText, pos2, vec2,
};
use odin_lang::{t, tf};
use odin_profile::{Suggestion, Trouble};
use servo::{DeviceIntRect, EmbedderControl, RgbColor, SelectElementOptionOrOptgroup, SimpleDialog};

use crate::address::{self, ENGINES};
use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::fonts;
use crate::fallback::{Control, Field};
use crate::keys::Command;
use crate::route::Engine;
use crate::saved::draw_site;
use crate::start::engine_icon;
use crate::theme::Look;

pub const ADDRESS: &str = "address";
const LISTED: usize = 500;
const SUGGESTED: usize = 7;
const OPEN_TABS: usize = 2;

pub struct Offer {
    icon: &'static str,
    title: String,
    note: String,
    goal: Goal,
}

#[derive(Clone)]
enum Goal {
    Typed,
    Search,
    Tab(u64),
    Page(String),
}

pub fn ring(ui: &Ui, look: &Look, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, look.small_corners(), Stroke::new(1.5_f32, look.accent), StrokeKind::Inside);
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
}

pub fn with_keys(name: &str, keys: Option<String>) -> String {
    keys.map_or_else(|| name.to_owned(), |keys| format!("{name} ({keys})"))
}

pub fn button(ui: &mut Ui, look: &Look, area: Rect, icon: &str, enabled: bool, hint: &'static str) -> Response {
    key_button(ui, look, area, icon, enabled, hint, None)
}

pub fn key_button(ui: &mut Ui, look: &Look, area: Rect, icon: &str, enabled: bool, hint: &'static str, keys: Option<String>) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(area, ui.id().with(hint), sense);
    if enabled && response.hovered() {
        ui.painter().rect_filled(area, look.small_corners(), look.hover);
    }
    let color = if !enabled {
        look.quiet.gamma_multiply(0.45)
    } else if icon.ends_with(":full") {
        look.accent
    } else {
        look.ink
    };
    draw::icon(ui.painter(), icon, area.center(), 16.0, color);
    ring(ui, look, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, hint));
    response.on_hover_text(with_keys(hint, keys))
}

pub fn line(ui: &Ui, text: &str, size: f32, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn shown_address(ui: &Ui, look: &Look, address: &str, place: Rect) {
    let (host, rest) = address::parts(address);
    let font = FontId::proportional(14.0);
    let whole = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), look.ink);
    let mut name = whole(&host);
    let mut hidden = 0;
    let letters = host.chars().count();
    while name.size().x > place.width() && hidden < letters {
        hidden += 1;
        name = whole(&format!("…{}", host.chars().skip(hidden).collect::<String>()));
    }
    let after = place.min.x + name.size().x;
    let height = place.center().y - name.size().y / 2.0;
    ui.painter().galley(pos2(place.min.x, height), name, look.ink);
    if hidden == 0 && !rest.is_empty() {
        let color = if host.is_empty() { look.ink } else { look.quiet };
        ui.painter().galley(pos2(after, height), line(ui, &rest, 14.0, color, place.max.x - after), color);
    }
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(26.0, fonts::strong())));
    ui.add_space(12.0);
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(22.0);
    ui.label(RichText::new(text).font(FontId::new(16.0, fonts::strong())));
    ui.add_space(6.0);
}

pub fn field(look: &Look) -> Frame {
    Frame::new().fill(look.surface).stroke(Stroke::new(1.0_f32, look.line)).corner_radius(look.corners()).inner_margin(Margin::symmetric(14, 10))
}

pub fn menu_look(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = vec2(9.0, 4.0);
    style.spacing.item_spacing.y = 1.0;
}

pub fn low_menu(ui: &mut Ui, width: f32, less: f32, add: impl FnOnce(&mut Ui)) {
    let high = ui.ctx().content_rect().height() - 28.0 - less;
    ScrollArea::vertical().max_height(high.max(80.0)).min_scrolled_height(high.max(80.0)).show(ui, |ui| {
        ui.set_width(width);
        add(ui);
    });
}

pub fn menu_rule(ui: &mut Ui, look: &Look) {
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(place.x_range().shrink(6.0), place.center().y, Stroke::new(1.0_f32, look.line));
}

pub fn menu_row(ui: &mut Ui, look: &Look, icon: &str, text: &str, keys: Option<String>, enabled: bool) -> bool {
    let high = if ui.ctx().content_rect().height() < 820.0 { 27.0 } else { 30.0 };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (place, response) = ui.allocate_exact_size(vec2(ui.available_width(), high), sense);
    if enabled && response.hovered() {
        ui.painter().rect_filled(place, look.small_corners(), look.hover);
    }
    let faint = |color: Color32| if enabled { color } else { color.gamma_multiply(0.45) };
    draw::icon(ui.painter(), icon, pos2(place.min.x + 17.0, place.center().y), 15.0, faint(look.quiet));
    let mut end = place.max.x - 10.0;
    if let Some(keys) = keys {
        let keys = line(ui, &keys, 12.0, faint(look.quiet), 150.0);
        end -= keys.size().x;
        ui.painter().galley(pos2(end, place.center().y - keys.size().y / 2.0), keys, look.quiet);
    }
    let name = line(ui, text, 13.0, faint(look.ink), end - place.min.x - 44.0);
    ui.painter().galley(pos2(place.min.x + 34.0, place.center().y - name.size().y / 2.0), name, look.ink);
    ring(ui, look, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text));
    if response.clicked() {
        ui.close();
    }
    response.clicked()
}

pub fn dialog(ui: &Ui) -> Frame {
    Frame::popup(ui.style()).inner_margin(20)
}

pub fn main_button(look: &Look, text: &str) -> Button<'static> {
    Button::new(RichText::new(text).color(look.on_accent)).fill(look.accent).min_size(vec2(84.0, 32.0))
}

pub fn slide(ui: &mut Ui, slider: Slider) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 28.0;
        ui.add(slider)
    })
    .inner
}

pub fn switch(ui: &mut Ui, on: &mut bool, text: impl Into<WidgetText>) -> Response {
    const TRACK: Vec2 = vec2(28.0, 16.0);
    let text = text.into();
    let named = text.text().to_owned();
    let before = if named.is_empty() { TRACK.x } else { TRACK.x + 9.0 };
    let galley = text.into_galley(ui, Some(TextWrapMode::Wrap), (ui.available_width() - before).max(40.0), TextStyle::Body);
    let size = vec2(before + galley.size().x, galley.size().y.max(ui.spacing().interact_size.y).max(TRACK.y));
    let (place, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, &named));
    if ui.is_rect_visible(place) {
        let visuals = ui.visuals();
        let ink = visuals.text_color();
        let quiet = visuals.weak_text_color();
        let (track, knob) = if *on { (visuals.selection.stroke.color, visuals.panel_fill) } else { (visuals.widgets.inactive.bg_fill, quiet) };
        let border = if response.hovered() || response.has_focus() { Stroke::new(1.0_f32, ink) } else { Stroke::NONE };
        let bar = Rect::from_center_size(pos2(place.min.x + TRACK.x / 2.0, place.center().y), TRACK);
        ui.painter().rect(bar, TRACK.y / 2.0, track, border, StrokeKind::Inside);
        let across = if *on { bar.max.x - TRACK.y / 2.0 } else { bar.min.x + TRACK.y / 2.0 };
        ui.painter().circle_filled(pos2(across, bar.center().y), 5.0, knob);
        ui.painter().galley(pos2(place.min.x + before, place.center().y - galley.size().y / 2.0), galley, ink);
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response
}

pub fn follow_arrows(ui: &Ui, row: &Response) {
    let asked = |input: &egui::InputState| input.key_pressed(Key::ArrowDown) || input.key_pressed(Key::ArrowUp);
    if row.enabled() && ui.memory(|memory| memory.focused().is_none()) && ui.input(asked) {
        row.request_focus();
    }
    if row.gained_focus() {
        row.scroll_to_me(None);
    }
}

pub fn end_of(text: &str, most: usize) -> String {
    match text.chars().count().checked_sub(most) {
        None | Some(0) => text.to_owned(),
        Some(more) => std::iter::once('…').chain(text.chars().skip(more + 1)).collect(),
    }
}

pub fn quiet_button(ui: &mut Ui, text: &str) -> bool {
    ui.add(Button::new(text).min_size(vec2(0.0, 30.0))).clicked()
}

pub fn select_all(ui: &Ui, field: Id, text: &str) {
    let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
    let end = CCursor::new(text.chars().count());
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
    state.store(ui.ctx(), field);
}

impl Browser {
    pub fn draw_notices(&mut self, ui: &mut Ui) {
        let (look, page) = (self.look, self.page_area);
        let bar = |name: &str, place: Align2, add: &mut dyn FnMut(&mut Ui)| {
            let below = ui.ctx().content_rect().max.y - page.max.y;
            let offset = vec2(0.0, if place == Align2::CENTER_TOP { 24.0 } else { -24.0 - below.max(0.0) });
            Area::new(Id::new(name)).order(Order::Tooltip).anchor(place, offset).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                    ui.spacing_mut().button_padding = vec2(12.0, 6.0);
                    ui.horizontal(|ui| add(ui))
                });
            });
        };
        if let Some(until) = self.notice_until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.notice_until = None;
            } else {
                let text = match address::site(&self.tab().url) {
                    Some(site) => tf("{site} is in full screen. Press or hold Esc to leave.", &[("site", &site)]),
                    None => t("This page is in full screen. Press or hold Esc to leave.").to_owned(),
                };
                bar("full-notice", Align2::CENTER_TOP, &mut |ui| {
                    ui.add(Label::new(RichText::new(&text).color(look.ink)).extend());
                });
                self.wake_by(until);
            }
        }
        if let Some((text, until)) = self.toast.clone() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.toast = None;
            } else {
                bar("toast", Align2::CENTER_BOTTOM, &mut |ui| {
                    ui.add(Label::new(RichText::new(&text).color(look.ink)).extend());
                });
                self.wake_by(until);
            }
        }
        if let Some(trouble) = self.trouble {
            let text = match trouble {
                Trouble::Damaged => t("Your profile was damaged. Odin kept the damaged file and started a new profile."),
                Trouble::Unusable => t("Your profile could not be opened. Odin works, but nothing will be kept after you close it."),
            };
            let mut read = false;
            bar("trouble", Align2::CENTER_BOTTOM, &mut |ui| {
                ui.set_max_width(520.0);
                ui.add(Label::new(RichText::new(text).color(look.ink)).wrap());
                read |= quiet_button(ui, "OK");
            });
            if read {
                self.trouble = None;
            }
        }
    }

    fn run_on(&mut self, clicked: bool, command: Command) {
        if clicked {
            self.actions.push(Action::Run(command));
        }
    }

    pub fn draw_address(&mut self, ui: &mut Ui, bar: Rect) {
        let look = self.look;
        let id = Id::new(ADDRESS);
        let whole = ui.interact(bar, Id::new("address-bar"), Sense::click());
        let starts = std::mem::take(&mut self.focus_address) || whole.clicked();
        if starts {
            self.editing_address = true;
            self.suggestions.clear();
            self.chosen = 0;
            ui.memory_mut(|memory| memory.request_focus(id));
            select_all(ui, id, &self.address);
        }
        let border = if self.editing_address { look.accent } else { look.line };
        let round = look.shape.address_corners.min(bar.height() / 2.0);
        if look.shape.address_line > 0.0 {
            ui.painter().rect_filled(bar, round, look.surface);
            ui.painter().rect_filled(Rect::from_min_max(pos2(bar.min.x, bar.max.y - look.shape.address_line), bar.max), 0.0, border);
        } else {
            ui.painter().rect(bar, round, look.surface, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        }

        let web = self.tab().page == Page::Web;
        let settled = web && self.tab().going.is_none();
        let url = self.tab().url.clone();
        let mut start = bar.min.x + 14.0;
        let sign = pos2(bar.min.x + 19.0, bar.center().y);
        let mut choosing = false;
        if self.editing_address || !web {
            let place = Rect::from_center_size(sign, vec2(26.0, 26.0));
            let hint = tf("{engine}. Choose another search engine", &[("engine", &self.search_name())]);
            let response = ui.interact(place, id.with("engine"), Sense::click()).on_hover_text(&hint);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hint));
            let engines = Popup::menu(&response).gap(8.0).show(|ui| self.draw_engines(ui, id));
            if engines.as_ref().is_some_and(|engines| engines.response.should_close()) {
                self.actions.push(Action::Do(Box::new(Browser::renew_offers)));
            }
            choosing = engines.is_some() || response.contains_pointer();
            if choosing {
                ui.painter().rect_filled(place, look.small_corners(), look.hover);
            }
            draw::icon(ui.painter(), "search", sign, 14.0, if choosing { look.ink } else { look.quiet });
            start += 20.0;
        } else if url.starts_with("http") {
            start = self.draw_shield_sign(ui, bar, settled);
        } else {
            draw::icon(ui.painter(), "globe", sign, 13.0, look.quiet);
            start += 20.0;
        }
        let mut end = bar.max.x - 12.0;
        if web && self.worn.look.toolbar.bookmark {
            let star = Rect::from_center_size(pos2(bar.max.x - 19.0, bar.center().y), vec2(28.0, 28.0));
            let icon = if self.bookmarked { "star:full" } else { "star" };
            let clicked = key_button(ui, &look, star, icon, true, t("Bookmark this page"), self.settings.shortcuts.label(Command::Bookmark)).clicked();
            self.run_on(clicked, Command::Bookmark);
            end -= 28.0;
        }
        if web && self.tab().on_chromium() {
            end = self.draw_badge(ui, bar, end);
        } else if web && url.starts_with("http") {
            let media = self.tab().media;
            let place = Rect::from_center_size(pos2(end - 14.0, bar.center().y), vec2(28.0, 28.0));
            let hint = if media { t("This page has video or sound. Click to play it with Chromium.") } else { t("Open with Chromium") };
            let icon = if media { "play:full" } else { "play" };
            if button(ui, &look, place, icon, true, hint).clicked() {
                self.actions.push(Action::UseEngine(Engine::Chromium));
            }
            end -= 32.0;
        }
        let zoom = self.tab().zoom;
        if web && zoom != 1.0 {
            let text = line(ui, &format!("{:.0} %", zoom * 100.0), 12.5, look.quiet, 60.0);
            let place = Rect::from_min_max(pos2(end - text.size().x - 14.0, bar.min.y + 4.0), pos2(end, bar.max.y - 4.0));
            let reset = ui.interact(place, id.with("zoom"), Sense::click()).on_hover_text(with_keys(t("Reset zoom"), self.settings.shortcuts.label(Command::ZoomReset)));
            ui.painter().galley(place.center() - text.size() / 2.0, text, look.quiet);
            self.run_on(reset.clicked(), Command::ZoomReset);
            end = place.min.x;
        }

        let inner = Rect::from_min_max(pos2(start, bar.min.y), pos2(end.max(start), bar.max.y));
        if !self.editing_address {
            if self.address.is_empty() {
                let text = line(ui, &self.address_hint(), 14.0, look.quiet, inner.width());
                ui.painter().galley(pos2(inner.min.x, inner.center().y - text.size().y / 2.0), text, look.quiet);
            } else {
                shown_address(ui, &look, &self.address, inner);
            }
            return;
        }

        let (mut enter, mut enter_new, mut enter_com, mut leave) = (false, false, false, false);
        ui.input_mut(|input| {
            enter_new = input.consume_key(Modifiers::ALT, Key::Enter);
            enter_com = input.consume_key(Modifiers::COMMAND, Key::Enter);
            enter = enter_new || enter_com || input.consume_key(Modifiers::NONE, Key::Enter);
            leave = input.consume_key(Modifiers::NONE, Key::Escape);
            if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.chosen = (self.chosen + 1).min(self.suggestions.len().saturating_sub(1));
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.chosen = self.chosen.saturating_sub(1);
            }
        });
        self.fonts.for_text(ui.ctx(), &self.address);
        let hint = self.address_hint();
        let edit = TextEdit::singleline(&mut self.address)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(FontId::proportional(14.0))
            .vertical_align(Align::Center)
            .desired_width(inner.width())
            .hint_text(hint);
        let response = ui.put(inner, edit);
        if starts {
            response.request_focus();
        }
        if response.changed() {
            self.renew_offers();
        }
        let mut target = enter.then(|| match self.chosen {
            0 if enter_com && is_word(&self.address) => Action::Go(format!("{}.com", self.address)),
            chosen => self.offered(self.suggestions.get(chosen).map_or(&Goal::Typed, |offer| &offer.goal), enter_new),
        });
        let mut inside = choosing;
        if !self.suggestions.is_empty() && !Popup::is_any_open(ui.ctx()) {
            let (picked, hovered) = self.draw_suggestions(ui, bar);
            target = target.or(picked);
            inside |= hovered;
        }
        if let Some(action) = target.filter(|_| !leave) {
            self.editing_address = false;
            self.suggestions.clear();
            response.surrender_focus();
            self.actions.push(action);
        } else if leave || !ui.memory(|memory| memory.has_focus(id)) && !inside {
            self.editing_address = false;
            self.suggestions.clear();
            self.show_address();
            if leave {
                response.surrender_focus();
                self.actions.push(Action::ControlDone);
            }
        }
    }

    pub fn suggest(&self, text: &str, limit: usize) -> Vec<Suggestion> {
        let mut found = self.store.suggest(text, limit).unwrap_or_default();
        if let Some(kept) = self.kept.as_ref().filter(|_| !text.trim().is_empty()) {
            let marks = kept.bookmarks(text, limit).unwrap_or_default();
            found.extend(marks.into_iter().map(|mark| Suggestion { url: mark.url, title: mark.title, bookmarked: true }));
            found.truncate(limit);
        }
        found
    }

    fn renew_offers(&mut self) {
        self.chosen = 0;
        self.suggestions.clear();
        let text = self.address.trim().to_owned();
        if !self.editing_address || text.is_empty() {
            return;
        }
        let search = tf("Search with {engine}", &[("engine", &self.search_name())]);
        if address::is_address(&text) {
            self.suggestions.push(Offer { icon: "globe", title: text.clone(), note: t("Open address").to_owned(), goal: Goal::Typed });
            self.suggestions.push(Offer { icon: "search", title: text.clone(), note: search, goal: Goal::Search });
        } else {
            self.suggestions.push(Offer { icon: "search", title: text.clone(), note: search, goal: Goal::Typed });
        }
        let needle = text.to_lowercase();
        let holds = |tab: &crate::browser::Tab| tab.name().to_lowercase().contains(&needle) || tab.address().to_lowercase().contains(&needle);
        let here = self.tab().id;
        let open = self.tabs.iter().filter(|tab| tab.id != here && !tab.is_aside() && tab.page == Page::Web && holds(tab)).take(OPEN_TABS);
        let open: Vec<(u64, String, String)> = open.map(|tab| (tab.id, tab.name(), tab.address().to_owned())).collect();
        let pages = self.suggest(&text, SUGGESTED).into_iter().filter(|page| !open.iter().any(|(_, _, address)| *address == page.url));
        let pages: Vec<Suggestion> = pages.collect();
        self.suggestions.extend(open.iter().map(|(id, name, _)| Offer {
            icon: "app-window",
            title: name.clone(),
            note: t("Switch to tab").to_owned(),
            goal: Goal::Tab(*id),
        }));
        self.suggestions.extend(pages.into_iter().map(|page| {
            let short = address::short(&page.url);
            let icon = if page.bookmarked { "star:full" } else { "history" };
            let (title, note) = if page.title.is_empty() { (short, String::new()) } else { (page.title, short) };
            Offer { icon, title, note, goal: Goal::Page(page.url) }
        }));
    }

    fn offered(&self, goal: &Goal, apart: bool) -> Action {
        let open = |url: String| if apart { Action::OpenInNewTab(url) } else { Action::Open(url) };
        match goal {
            Goal::Typed if apart => Action::GoInNewTab(self.address.clone()),
            Goal::Typed => Action::Go(self.address.clone()),
            Goal::Search => match address::find(self.address.trim(), &self.search_address()) {
                Some(url) => open(url.into()),
                None => Action::ControlDone,
            },
            Goal::Page(url) => open(url.clone()),
            Goal::Tab(id) => {
                let id = *id;
                Action::Do(Box::new(move |browser| {
                    if let Some(index) = browser.place(id) {
                        browser.select(index);
                    }
                }))
            }
        }
    }

    fn draw_suggestions(&mut self, ui: &Ui, bar: Rect) -> (Option<Action>, bool) {
        let look = self.look;
        let mut picked = None;
        let mut spots = Vec::new();
        for suggestion in &self.suggestions {
            self.fonts.for_text(ui.ctx(), &suggestion.title);
        }
        let shown = Area::new(Id::new("suggestions")).order(Order::Foreground).fixed_pos(bar.left_bottom() + vec2(0.0, 6.0)).show(
            ui.ctx(),
            |ui| {
                Frame::popup(ui.style()).inner_margin(6).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (index, suggestion) in self.suggestions.iter().enumerate() {
                        let (row, response) = ui.allocate_exact_size(vec2(bar.width() - 14.0, 34.0), Sense::click());
                        if self.chosen == index || response.hovered() {
                            ui.painter().rect_filled(row, 8.0, look.tint);
                        }
                        let color = if suggestion.icon == "star:full" { look.accent } else { look.quiet };
                        draw::icon(ui.painter(), suggestion.icon, pos2(row.min.x + 16.0, row.center().y), 13.0, color);
                        let title = line(ui, &suggestion.title, 13.5, look.ink, row.width() * 0.6);
                        let after = row.min.x + 34.0 + title.size().x + 12.0;
                        ui.painter().galley(pos2(row.min.x + 34.0, row.center().y - title.size().y / 2.0), title, look.ink);
                        if !suggestion.note.is_empty() {
                            let note = line(ui, &suggestion.note, 12.5, look.quiet, row.max.x - after - 8.0);
                            ui.painter().galley(pos2(after, row.center().y - note.size().y / 2.0), note, look.quiet);
                        }
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &suggestion.title));
                        spots.push((format!("offer {index}"), row.center()));
                        if response.clicked() || response.middle_clicked() {
                            let apart = response.middle_clicked() || ui.input(|input| input.modifiers.ctrl);
                            picked = Some(self.offered(&suggestion.goal, apart));
                        }
                    }
                    let (row, _) = ui.allocate_exact_size(vec2(bar.width() - 14.0, 38.0), Sense::hover());
                    ui.painter().hline(row.x_range(), row.min.y + 3.0, Stroke::new(1.0_f32, look.line));
                    let middle = row.center().y + 2.0;
                    let title = line(ui, t("Search this once with"), 12.5, look.quiet, row.width() * 0.5);
                    let mut x = row.min.x + 12.0 + title.size().x + 18.0;
                    ui.painter().galley(pos2(row.min.x + 12.0, middle - title.size().y / 2.0), title, look.quiet);
                    for engine in ENGINES.iter().filter(|engine| engine.id != self.settings.engine) {
                        let place = Rect::from_center_size(pos2(x, middle), vec2(28.0, 28.0));
                        if place.max.x > row.max.x {
                            break;
                        }
                        let response = ui.interact(place, Id::new(("search once", engine.id)), Sense::click());
                        if response.hovered() {
                            ui.painter().rect_filled(place, look.small_corners(), look.hover);
                        }
                        engine_icon(ui, &look, engine, place.center(), if response.hovered() { look.ink } else { look.quiet });
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, engine.name));
                        spots.push((format!("once {}", engine.id), place.center()));
                        if response.clicked() {
                            picked = address::find(self.address.trim(), engine.url).map(|url| Action::Open(url.into()));
                        }
                        response.on_hover_text(engine.name);
                        x += 32.0;
                    }
                });
            },
        );
        for (name, at) in spots {
            self.spot(name, at);
        }
        let inside = ui.input(|input| input.pointer.interact_pos()).is_some_and(|at| shown.response.rect.contains(at));
        (picked, inside)
    }

    pub fn column(&mut self, ui: &mut Ui, add: impl FnOnce(&mut Self, &mut Ui)) {
        let area = ui.max_rect();
        let width = (area.width() - 48.0).min(760.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let place = Rect::from_min_size(pos2(area.center().x - width / 2.0, ui.max_rect().min.y + 32.0), vec2(width, 100.0));
            ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                ui.spacing_mut().button_padding = vec2(12.0, 6.0);
                add(self, ui);
                ui.add_space(40.0);
            });
        });
    }

    pub fn draw_list(&mut self, ui: &mut Ui, page: Page) {
        self.column(ui, |this, ui| {
            let look = this.look;
            let history = page == Page::History;
            let mut listing = this.listings.remove(&page).unwrap_or_default();
            ui.horizontal(|ui| {
                heading(ui, if history { t("History") } else { t("Bookmarks") });
                if history {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if quiet_button(ui, t("Clear history")) {
                            listing.asking = true;
                        }
                    });
                } else {
                    this.draw_import_bookmarks(ui);
                }
            });
            if history && listing.asking {
                let asked = Modal::new(Id::new("ask-clear")).frame(dialog(ui)).show(ui.ctx(), |ui| {
                    ui.set_width(300.0);
                    ui.spacing_mut().button_padding = vec2(14.0, 6.0);
                    ui.label(RichText::new(t("Clear history")).font(FontId::new(17.0, fonts::strong())));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let sure = quiet_button(ui, t("Clear"));
                        if sure {
                            this.actions.push(Action::ClearHistory);
                        }
                        sure | quiet_button(ui, t("Cancel"))
                    })
                    .inner
                });
                listing.asking = !(asked.inner || asked.should_close());
            }
            ui.add_space(10.0);
            field(&look).show(ui, |ui| {
                let hint = if history { t("Search history") } else { t("Search bookmarks") };
                this.fonts.for_text(ui.ctx(), &listing.search);
                let edit = TextEdit::singleline(&mut listing.search).frame(Frame::NONE).desired_width(f32::INFINITY).hint_text(hint);
                if ui.add(edit).changed() {
                    listing.list = None;
                }
            });
            ui.add_space(8.0);
            if listing.list.is_none() {
                let found = if history { this.store.history(&listing.search, LISTED) } else { this.marks().bookmarks(&listing.search, LISTED) };
                listing.list = Some(found.unwrap_or_default());
            }
            let list = listing.list.take().unwrap_or_default();
            if list.is_empty() {
                ui.add_space(24.0);
                let text = match (listing.search.is_empty(), history) {
                    (false, _) => t("Nothing matches your search."),
                    (true, true) => t("Pages you visit will appear here."),
                    (true, false) => t("Pages you bookmark will appear here."),
                };
                ui.label(RichText::new(text).color(look.quiet));
            }
            let (_, today, yesterday) = this.store.now().unwrap_or_default();
            let mut day = "";
            ui.spacing_mut().item_spacing.y = 2.0;
            for entry in &list {
                if history && day != entry.day {
                    day = &entry.day;
                    let title = odin_keep::day_title(day, odin_lang::language());
                    section(ui, if *day == today { t("Today") } else if *day == yesterday { t("Yesterday") } else { title.as_deref().unwrap_or(day) });
                }
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                if !ui.is_rect_visible(row) {
                    continue;
                }
                this.fonts.for_text(ui.ctx(), &entry.title);
                let hovered = response.hovered() || response.contains_pointer();
                if hovered {
                    ui.painter().rect_filled(row, 8.0, look.surface);
                }
                let mut x = row.min.x + 12.0;
                if history {
                    ui.painter().text(pos2(x, row.center().y), Align2::LEFT_CENTER, &entry.time, FontId::proportional(12.5), look.quiet);
                    x += 52.0;
                }
                let icon = this.site_icon(&entry.url);
                draw_site(ui, &look, icon.as_ref(), pos2(x + 8.0, row.center().y));
                x += 28.0;
                let site = address::site(&entry.url).unwrap_or_default();
                let title = line(ui, if entry.title.is_empty() { &entry.url } else { &entry.title }, 14.0, look.ink, row.width() * 0.58);
                let after = x + title.size().x + 12.0;
                ui.painter().galley(pos2(x, row.center().y - title.size().y / 2.0), title, look.ink);
                let site = line(ui, &site, 12.5, look.quiet, row.max.x - after - if history { 44.0 } else { 74.0 });
                ui.painter().galley(pos2(after, row.center().y - site.size().y / 2.0), site, look.quiet);
                if hovered {
                    let cross = Rect::from_center_size(pos2(row.max.x - 20.0, row.center().y), vec2(26.0, 26.0));
                    let hint = if history { t("Remove from history") } else { t("Remove") };
                    let remove = ui.interact(cross, response.id.with("remove"), Sense::click()).on_hover_text(hint);
                    if remove.hovered() {
                        ui.painter().rect_filled(cross, 6.0, look.line);
                    }
                    draw::icon(ui.painter(), "x", cross.center(), 12.0, look.quiet);
                    if remove.clicked() {
                        let url = entry.url.clone();
                        this.actions.push(if history { Action::Forget(url) } else { Action::RemoveBookmark(url) });
                    }
                    if !history {
                        this.draw_bookmark_pencil(ui, cross.translate(vec2(-30.0, 0.0)), response.id, entry);
                    }
                }
                if response.middle_clicked() || response.clicked() && ui.input(|input| input.modifiers.ctrl) {
                    let url = entry.url.clone();
                    this.actions.push(Action::Do(Box::new(move |browser| browser.open_beside(browser.active, &url))));
                } else if response.clicked() {
                    this.actions.push(Action::OpenInNewTab(entry.url.clone()));
                }
            }
            listing.list = Some(list);
            this.listings.insert(page, listing);
        });
    }

    pub fn draw_status(&mut self, ui: &mut Ui) {
        let look = self.look;
        if self.tab().page != Page::Web {
            return;
        }
        if let Some(status) = &self.status {
            let text = line(ui, &address::short(status), 12.5, look.quiet, self.page_area.width() * 0.6);
            let size = text.size() + vec2(20.0, 10.0);
            let place = Rect::from_min_size(pos2(self.page_area.min.x + 6.0, self.page_area.max.y - size.y - 6.0), size);
            ui.painter().rect(place, 7.0, look.raised, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
            ui.painter().galley(place.min + vec2(10.0, 5.0), text, look.quiet);
        }
        if let Some((_, hint)) = &self.hint {
            self.fonts.for_text(ui.ctx(), hint);
        }
        if let (Some((_, hint)), Some(at)) = (&self.hint, ui.input(|input| input.pointer.latest_pos())) {
            let text = ui.painter().layout(hint.clone(), FontId::proportional(12.5), look.ink, 360.0);
            let size = text.size() + vec2(18.0, 12.0);
            let limit = self.page_area.max - size;
            let corner = pos2((at.x + 12.0).min(limit.x), (at.y + 20.0).min(limit.y));
            let place = Rect::from_min_size(corner, size);
            ui.painter().rect(place, 7.0, look.raised, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
            ui.painter().galley(place.min + vec2(9.0, 6.0), text, look.ink);
        }
    }

    fn on_page(&self, ui: &Ui, area: DeviceIntRect) -> Rect {
        let scale = ui.ctx().pixels_per_point();
        let point = |x: i32, y: i32| self.control_area().min + vec2(x as f32, y as f32) / scale;
        Rect::from_min_max(point(area.min.x, area.min.y), point(area.max.x, area.max.y))
    }

    pub fn draw_control(&mut self, ui: &mut Ui) {
        self.wake_login();
        if draw::window_of(ui.ctx()) != self.window_of_control() {
            return;
        }
        let kept = match self.control.take() {
            None => return,
            Some(Control::Spot(spot)) => self.draw_spot(ui, spot),
            Some(Control::Dialog(dialog)) => self.draw_page_dialog(ui, dialog),
            Some(Control::Login(login)) => self.draw_login(ui, login),
            Some(Control::Downloads) => self.draw_quit_question(ui),
            Some(Control::Gungnir(control)) => self.draw_embedded(ui, control).map(Control::Gungnir),
        };
        match kept {
            Some(control) => self.control = Some(control),
            None => self.actions.push(Action::ControlDone),
        }
    }

    fn draw_embedded(&mut self, ui: &mut Ui, control: EmbedderControl) -> Option<EmbedderControl> {
        match control {
            EmbedderControl::SimpleDialog(dialog) => self.draw_dialog(ui, dialog),
            EmbedderControl::ColorPicker(mut picker) => {
                let now = picker.current_color().map_or([0; 3], |color| [color.red, color.green, color.blue]);
                let mut color = now;
                if self.frames == self.control_at {
                    self.features.asks.color = now;
                }
                let shown = Modal::new(Id::new("page-color")).frame(dialog(ui)).show(ui.ctx(), |ui| {
                    ui.spacing_mut().slider_width = 220.0;
                    let mut value = Color32::from_rgb(color[0], color[1], color[2]);
                    egui::color_picker::color_picker_color32(ui, &mut value, egui::color_picker::Alpha::Opaque);
                    color = [value.r(), value.g(), value.b()];
                    ui.add_space(8.0);
                    quiet_button(ui, t("Choose"))
                });
                let left = !shown.inner && shown.should_close();
                if left {
                    color = self.features.asks.color;
                }
                if color != now {
                    picker.select(Some(RgbColor { red: color[0], green: color[1], blue: color[2] }));
                }
                if shown.inner || left {
                    picker.submit();
                    None
                } else {
                    Some(EmbedderControl::ColorPicker(picker))
                }
            }
            EmbedderControl::SelectElement(mut select) => {
                let from = self.on_page(ui, select.position());
                let several = select.allow_select_multiple();
                let mut selected = select.selected_options();
                self.read_options(ui, select.options());
                let mut done = false;
                let opening = self.frames <= self.control_at + 1;
                let first = selected.first().copied();
                let mut spots = Vec::new();
                let closed = self.floating(ui, from.left_bottom(), from.width().max(120.0), |ui| {
                    let mut row = |ui: &mut Ui, option: &servo::SelectElementOption| {
                        let chosen = selected.contains(&option.id);
                        let button = Button::selectable(chosen, option.label.as_str());
                        let button = ui.add_enabled(!option.is_disabled, button);
                        follow_arrows(ui, &button);
                        if opening && first == Some(option.id) {
                            button.scroll_to_me(Some(Align::Center));
                            button.request_focus();
                        }
                        spots.push((option.label.clone(), button.rect.center()));
                        if button.clicked() {
                            if !several {
                                selected = vec![option.id];
                                done = true;
                            } else if chosen {
                                selected.retain(|id| *id != option.id);
                            } else {
                                selected.push(option.id);
                            }
                        }
                    };
                    for option in select.options() {
                        match option {
                            SelectElementOptionOrOptgroup::Option(option) => row(ui, option),
                            SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                ui.weak(label);
                                options.iter().for_each(|option| row(ui, option));
                            }
                        }
                    }
                });
                spots.into_iter().for_each(|(name, at)| self.spot(name, at));
                if selected != select.selected_options() {
                    select.select(selected);
                }
                if done || closed {
                    select.submit();
                    None
                } else {
                    Some(EmbedderControl::SelectElement(select))
                }
            }
            _ => None,
        }
    }

    fn read_options(&mut self, ui: &Ui, options: &[SelectElementOptionOrOptgroup]) {
        for option in options {
            match option {
                SelectElementOptionOrOptgroup::Option(option) => self.fonts.for_text(ui.ctx(), &option.label),
                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                    self.fonts.for_text(ui.ctx(), label);
                    options.iter().for_each(|option| self.fonts.for_text(ui.ctx(), &option.label));
                }
            }
        }
    }

    pub fn floating(&self, ui: &Ui, at: Pos2, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
        let high = (self.control_area().height() - 24.0).min(420.0);
        let shown = Area::new(Id::new(("page-menu", self.control_at))).order(Order::Foreground).fixed_pos(at).constrain_to(self.control_area()).show(ui.ctx(), |ui| {
            Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                ScrollArea::vertical().max_height(high).min_scrolled_height(high).show(ui, |ui| {
                    ui.with_layout(Layout::top_down_justified(Align::Min), add);
                });
            });
        });
        let place = shown.response.rect;
        let outside = ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !place.contains(at)));
        self.frames > self.control_at && outside || ui.input(|input| input.key_pressed(Key::Escape))
    }

    fn draw_dialog(&mut self, ui: &mut Ui, mut dialog: SimpleDialog) -> Option<EmbedderControl> {
        let title = match address::site(&self.tab().url) {
            Some(site) => tf("A page on {site} says:", &[("site", &end_of(&site, 36))]),
            None => t("This page says:").to_owned(),
        };
        let message = dialog.message().to_owned();
        let no = (!matches!(dialog, SimpleDialog::Alert(_))).then(|| t("Cancel"));
        let mut value = match &dialog {
            SimpleDialog::Prompt(prompt) => Some(prompt.current_value().to_owned()),
            _ => None,
        };
        let before = value.clone();
        let mut fields: Vec<Field> = value.iter_mut().map(|value| Field { name: "", value, secret: false }).collect();
        let stops = self.can_be_stopped();
        let answer = self.ask_box(ui, &title, &message, &mut fields, ("OK", no), stops);
        if let (SimpleDialog::Prompt(prompt), true, Some(value)) = (&mut dialog, value != before, &value) {
            prompt.set_current_value(value);
        }
        match answer {
            None => return Some(EmbedderControl::SimpleDialog(dialog)),
            Some(true) => dialog.confirm(),
            Some(false) => dialog.dismiss(),
        }
        None
    }
}
