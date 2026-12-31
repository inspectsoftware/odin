use egui::{Button, CursorIcon, FontId, Id, Popup, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use odin_lang::t;

use crate::address;
use crate::browser::{Action, Browser, Page, Tab};
use crate::draw;
use crate::fonts;
use crate::settings::{PANELS, Panel};
use crate::view::{button, dialog, field, line, main_button, menu_look, menu_row, menu_rule, ring};

const HEAD: f32 = 34.0;
const NARROWEST: f32 = 280.0;
const WIDEST: f32 = 0.6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aside {
    Own(Page),
    Site(String),
}

#[derive(Clone, Default)]
pub struct PanelEditor {
    pub id: String,
    pub name: String,
    pub url: String,
}

impl Tab {
    pub fn is_aside(&self) -> bool {
        self.panel.is_some()
    }
}

impl Browser {
    pub fn aside_tab(&self) -> Option<usize> {
        match &self.aside {
            Some(Aside::Site(id)) if !self.full() => self.tabs.iter().position(|tab| tab.panel.as_ref() == Some(id)),
            _ => None,
        }
    }

    pub fn toggle_aside(&mut self, aside: Aside) {
        if self.aside.as_ref() == Some(&aside) {
            self.close_aside();
            return;
        }
        self.close_aside();
        self.listings.clear();
        if let Aside::Site(id) = &aside {
            let Some(panel) = self.panel_of(id) else {
                return;
            };
            self.aside = Some(aside);
            let index = self.aside_tab().unwrap_or_else(|| {
                let mut tab = self.blank(Page::Web);
                tab.url = panel.url;
                tab.title = panel.name;
                tab.workspace = u32::MAX;
                tab.panel = Some(panel.id);
                self.tabs.push(tab);
                self.tabs.len() - 1
            });
            self.wake(index);
            let (size, scale) = (self.size_of(index), self.scale_of(index));
            if let Some(view) = self.view_of(index) {
                view.resize(size, scale);
                view.show();
            }
            self.in_aside = true;
            self.focus_page(true);
        } else {
            self.aside = Some(aside);
        }
        self.window.request_redraw();
    }

    pub fn close_aside(&mut self) {
        if let Some(index) = self.aside_tab() {
            self.release_buttons();
            self.control = None;
            self.hide(index);
        }
        let had_focus = std::mem::take(&mut self.in_aside);
        self.aside = None;
        if had_focus {
            self.focus_page(true);
        }
        self.window.request_redraw();
    }

    pub fn forget_aside(&mut self, index: usize) {
        if self.aside_tab() == Some(index) {
            self.close_aside();
        }
        let active = self.tab().id;
        self.forget_view(index);
        self.tabs.remove(index);
        self.active = self.place(active).unwrap_or(0);
    }

    pub fn change_panels(&mut self, change: impl FnOnce(&mut Vec<Panel>)) {
        let mut settings = self.settings.clone();
        change(&mut settings.panels);
        let gone: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.panel.as_ref().is_some_and(|id| !settings.panels.iter().any(|panel| panel.id == *id) && self.player_panel(id).is_none()))
            .map(|tab| tab.id)
            .collect();
        for id in gone {
            if let Some(index) = self.place(id) {
                self.forget_aside(index);
            }
        }
        self.act(Action::Change(settings));
    }

    pub fn draw_aside(&mut self, ui: &mut Ui, area: Rect, on_left: bool) {
        let look = self.look;
        let Some(aside) = self.aside.clone() else {
            return;
        };
        let head = Rect::from_min_size(area.min, vec2(area.width(), HEAD));
        let body = Rect::from_min_max(pos2(area.min.x, area.min.y + HEAD), area.max);
        let (title, site) = match &aside {
            Aside::Own(page) => (t(page.name()).to_owned(), None),
            Aside::Site(id) => (
                self.panel_of(id).map_or_else(String::new, |panel| panel.name),
                self.aside_tab(),
            ),
        };
        self.fonts.for_text(ui.ctx(), &title);
        let mut end = head.max.x - 4.0;
        let mut place = || {
            let area = Rect::from_center_size(pos2(end - 14.0, head.center().y), vec2(28.0, 28.0));
            end -= 30.0;
            area
        };
        let hint = if site.is_some() { t("Close panel") } else { t("Close") };
        if button(ui, &look, place(), "x", true, hint).clicked() {
            self.actions.push(Action::CloseAside);
        }
        if button(ui, &look, place(), "external-link", true, t("Open in a tab")).clicked() {
            match (&aside, site) {
                (Aside::Own(page), _) => {
                    let page = *page;
                    self.actions.push(Action::Do(Box::new(move |browser| browser.show_page(page))));
                }
                (_, Some(index)) => self.actions.push(Action::OpenInNewTab(self.tabs[index].saved().url)),
                _ => {}
            }
            self.actions.push(Action::CloseAside);
        }
        if let Some(index) = site {
            let id = self.tabs[index].id;
            let back = self.tabs[index].view.as_ref().is_some_and(|view| view.can_go_back());
            if button(ui, &look, place(), "rotate-cw", true, t("Reload")).clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| {
                    if let Some(index) = browser.place(id) {
                        match browser.view_of(index) {
                            Some(view) => view.reload(false),
                            None => browser.repair(index),
                        }
                    }
                })));
            }
            if button(ui, &look, place(), "arrow-left", back, t("Back")).clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| {
                    if let Some(view) = browser.place(id).and_then(|index| browser.view_of(index)) {
                        view.go_back();
                    }
                })));
            }
        }
        let mut job = egui::text::LayoutJob::simple_singleline(title, FontId::new(13.0, fonts::strong()), look.ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width((end - head.min.x - 14.0).max(0.0));
        let text = ui.painter().layout_job(job);
        ui.painter().galley(pos2(head.min.x + 10.0, head.center().y - text.size().y / 2.0), text, look.ink);

        let scale = ui.ctx().pixels_per_point();
        let body = Rect::from_min_max((body.min * scale).round() / scale, (body.max * scale).round() / scale);
        self.aside_area = body;
        ui.painter().rect_filled(body, look.corners(), look.surface);
        let id = Id::new(("aside", title_id(&aside)));
        ui.scope_builder(UiBuilder::new().max_rect(body).id_salt(id), |ui| {
            ui.set_clip_rect(body);
            match (&aside, site) {
                (Aside::Own(page), _) => self.draw_own_page(ui, *page, true),
                (Aside::Site(_), Some(index)) => self.draw_site(ui, index),
                _ => {}
            }
        });
        if let Some(index) = site {
            self.round_off(ui, body, look.shape.corners);
            if self.tabs[index].loading {
                let time = ui.input(|input| input.time);
                draw::spinner(ui.painter(), pos2(end - 8.0, head.center().y), 14.0, time, look.accent);
                self.wake_by(std::time::Instant::now() + std::time::Duration::from_millis(40));
            }
        }

        let edge = if on_left { area.max.x } else { area.min.x };
        let grip = Rect::from_center_size(pos2(edge + if on_left { 4.0 } else { -4.0 }, area.center().y), vec2(8.0, area.height()));
        let drag = ui.interact(grip, Id::new("aside-grip"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        self.covered.push(grip);
        if drag.hovered() || drag.dragged() {
            ui.painter().rect_filled(Rect::from_center_size(grip.center(), vec2(2.0, 48.0)), 1.0, look.line);
        }
        if drag.dragged() {
            let by = drag.drag_delta().x * if on_left { 1.0 } else { -1.0 };
            self.settings.panel_width = (self.settings.panel_width + by).clamp(NARROWEST, self.widest_aside());
        }
        if drag.drag_stopped() {
            self.actions.push(Action::Change(self.settings.clone()));
        }
    }

    fn widest_aside(&self) -> f32 {
        (self.window.inner_size().width as f32 / self.scale() * WIDEST).max(NARROWEST)
    }

    pub fn aside_width(&self) -> f32 {
        self.settings.panel_width.clamp(NARROWEST, self.widest_aside())
    }

    pub fn draw_site(&mut self, ui: &mut Ui, index: usize) {
        if self.is_popped(index) {
            self.draw_popped(ui, index);
            return;
        }
        if self.tabs[index].broken.is_some() {
            self.draw_broken(ui, index);
            return;
        }
        if let Some(callback) = self.page_painter(index) {
            ui.painter().add(callback);
        }
        self.draw_picture(ui, index);
    }

    pub fn draw_panel_icon(&self, ui: &Ui, panel: &Panel, center: egui::Pos2, color: egui::Color32) {
        let icon = self.tabs.iter().find(|tab| tab.panel.as_ref() == Some(&panel.id)).and_then(|tab| tab.icon.as_ref());
        if let Some(name) = panel.icon.as_deref().filter(|name| draw::has_brand(name)) {
            draw::icon(ui.painter(), &format!("brand:{name}"), center, 18.0, color);
        } else if let Some(icon) = icon {
            let area = Rect::from_center_size(center, vec2(18.0, 18.0));
            egui::Image::from_texture((icon.id(), area.size())).paint_at(ui, area);
        } else {
            let letter: String = panel.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            let text = ui.painter().layout_no_wrap(letter, FontId::new(15.0, fonts::strong()), color);
            ui.painter().galley(center - text.size() / 2.0, text, color);
        }
    }

    pub fn draw_panel_buttons(&mut self, ui: &mut Ui) {
        let look = self.look;
        let panels = self.settings.panels.clone();
        for panel in &panels {
            self.fonts.for_text(ui.ctx(), &panel.name);
            let open = self.aside == Some(Aside::Site(panel.id.clone()));
            let (place, response) = ui.allocate_exact_size(vec2(36.0, look.shape.side_button_height), Sense::click());
            let hot = open || response.hovered();
            if hot {
                ui.painter().rect_filled(place, look.small_corners(), if open { look.tint } else { look.hover });
            }
            let color = if open { look.accent } else { look.quiet };
            let own = self.tabs.iter().find(|tab| tab.panel.as_ref() == Some(&panel.id));
            self.draw_panel_icon(ui, panel, place.center(), color);
            if own.is_some() && !open {
                ui.painter().circle_filled(pos2(place.max.x - 5.0, place.min.y + 6.0), 2.5, look.accent);
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &panel.name));
            if response.clicked() {
                self.actions.push(Action::Toggle(Aside::Site(panel.id.clone())));
            }
            let id = panel.id.clone();
            let url = panel.url.clone();
            let editor = PanelEditor { id: panel.id.clone(), name: panel.name.clone(), url: panel.url.clone() };
            Popup::context_menu(&response).style(menu_look).show(|ui| {
                if ui.button(t("Open in a tab")).clicked() {
                    self.actions.push(Action::OpenInNewTab(url));
                }
                if own.is_some() && ui.button(t("Close panel")).clicked() {
                    let id = id.clone();
                    self.actions.push(Action::Do(Box::new(move |browser| {
                        if let Some(index) = browser.tabs.iter().position(|tab| tab.panel.as_ref() == Some(&id)) {
                            browser.forget_aside(index);
                        }
                    })));
                }
                if ui.button(t("Edit")).clicked() {
                    self.spaces.panel = Some(editor);
                }
                for (name, by) in [(t("Move up"), -1_isize), (t("Move down"), 1)] {
                    if ui.button(name).clicked() {
                        let id = id.clone();
                        self.actions.push(Action::Do(Box::new(move |browser| {
                            browser.change_panels(|panels| {
                                if let Some(from) = panels.iter().position(|panel| panel.id == id) {
                                    let to = from.saturating_add_signed(by).min(panels.len() - 1);
                                    let panel = panels.remove(from);
                                    panels.insert(to, panel);
                                }
                            });
                        })));
                    }
                }
                menu_rule(ui, &look);
                if ui.button(t("Remove from sidebar")).clicked() {
                    self.actions.push(Action::Do(Box::new(move |browser| browser.change_panels(|panels| panels.retain(|panel| panel.id != id)))));
                }
            });
            ring(ui, &look, &response);
            response.on_hover_text(&panel.name);
        }
        let (place, response) = ui.allocate_exact_size(vec2(36.0, look.shape.side_button_height), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(place, look.small_corners(), look.hover);
        }
        let hint = t("Add a site to the sidebar");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
        draw::icon(ui.painter(), "plus", place.center(), 16.0, look.quiet.gamma_multiply(0.7));
        Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).style(menu_look).show(|ui| {
            ui.set_width(286.0);
            ui.add_space(4.0);
            if self.draw_panel_choice(ui) {
                ui.close();
            }
        });
        ring(ui, &look, &response);
        response.on_hover_text(hint);
    }

    pub fn draw_panel_choice(&mut self, ui: &mut Ui) -> bool {
        let look = self.look;
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (id, name, _, icon) in PANELS {
                if self.settings.panels.iter().any(|panel| panel.id == id) {
                    continue;
                }
                let (place, response) = ui.allocate_exact_size(vec2(40.0, 36.0), Sense::click());
                let fill = if response.hovered() { look.hover } else { look.surface };
                ui.painter().rect(place, look.small_corners(), fill, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
                if icon.is_empty() {
                    let text = line(ui, &name[..1], 15.0, look.ink, 20.0);
                    ui.painter().galley(place.center() - text.size() / 2.0, text, look.ink);
                } else {
                    draw::icon(ui.painter(), &format!("brand:{icon}"), place.center(), 18.0, look.ink);
                }
                if response.on_hover_text(name).clicked() {
                    add = Panel::ready(id);
                }
            }
        });
        ui.add_space(8.0);
        let mut text = std::mem::take(&mut self.spaces.typed);
        self.fonts.for_text(ui.ctx(), &text);
        let url = address::resolve(&text, "").filter(|url| matches!(url.scheme(), "http" | "https"));
        ui.horizontal(|ui| {
            let add_text = main_button(&look, t("Add"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pressed = ui.add_enabled(url.is_some(), add_text).clicked();
                let edit = field(&look).inner_margin(egui::Margin::symmetric(11, 7)).show(ui, |ui| {
                    let edit = egui::TextEdit::singleline(&mut text).id(Id::new("panel-address")).frame(egui::Frame::NONE);
                    ui.add(edit.desired_width(f32::INFINITY).hint_text(t("Or any address, like notion.so")))
                });
                let entered = edit.inner.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if let Some(url) = url.filter(|_| pressed || entered) {
                    let name = address::site(url.as_str()).unwrap_or_default();
                    add = Some(Panel { id: new_id(), name, url: url.into(), icon: None });
                }
            });
        });
        let tab = self.tab();
        if tab.page == Page::Web && tab.url.starts_with("http") && !self.settings.panels.iter().any(|panel| panel.url == tab.url) {
            let (name, url) = (tab.name(), tab.url.clone());
            ui.add_space(4.0);
            if menu_row(ui, &look, "plus", &name, None, true) {
                add = Some(Panel { id: new_id(), name, url, icon: None });
            }
        }
        let added = add.is_some();
        match add {
            Some(panel) => self.actions.push(Action::Do(Box::new(move |browser| browser.change_panels(|panels| panels.push(panel))))),
            None => self.spaces.typed = text,
        }
        added
    }

    pub fn draw_panel_editor(&mut self, ui: &mut Ui) {
        let Some(mut editor) = self.spaces.panel.take() else {
            return;
        };
        let look = self.look;
        let url = address::resolve(&editor.url, "").filter(|url| matches!(url.scheme(), "http" | "https"));
        let (mut save, mut leave) = (false, false);
        self.fonts.for_text(ui.ctx(), &editor.name);
        let shown = egui::Modal::new(Id::new("panel-editor")).frame(dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().button_padding = vec2(14.0, 6.0);
            ui.label(egui::RichText::new(t("Edit site")).font(FontId::new(18.0, fonts::strong())));
            ui.add_space(8.0);
            for (name, value) in [(t("Name"), &mut editor.name), (t("Address"), &mut editor.url)] {
                ui.label(name);
                field(&look).show(ui, |ui| ui.add(egui::TextEdit::singleline(value).frame(egui::Frame::NONE).desired_width(f32::INFINITY)));
                ui.add_space(6.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                save = ui.add_enabled(url.is_some(), main_button(&look, t("Save"))).clicked()
                    || url.is_some() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                leave = ui.add(Button::new(t("Cancel")).min_size(vec2(84.0, 32.0))).clicked();
            });
        });
        match url.filter(|_| save) {
            Some(url) => {
                let site = address::site(url.as_str()).unwrap_or_default();
                let name = if editor.name.trim().is_empty() { site } else { editor.name.trim().to_owned() };
                self.actions.push(Action::Do(Box::new(move |browser| {
                    browser.change_panels(|panels| {
                        if let Some(panel) = panels.iter_mut().find(|panel| panel.id == editor.id) {
                            if panel.url != url.as_str() {
                                panel.icon = None;
                            }
                            panel.name = name;
                            panel.url = url.into();
                        }
                    });
                })));
            }
            None if leave || shown.should_close() => {}
            None => self.spaces.panel = Some(editor),
        }
    }
}

fn new_id() -> String {
    format!("own-{}", std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_millis()))
}

fn title_id(aside: &Aside) -> String {
    match aside {
        Aside::Own(page) => page.name().to_owned(),
        Aside::Site(id) => id.clone(),
    }
}
