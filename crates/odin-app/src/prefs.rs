use egui::{Align, Align2, Button, ComboBox, FontId, Image, Label, Layout, Rect, RichText, ScrollArea, Sense, Slider, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use odin_lang::{LANGUAGES, t, tf};
use odin_mods::{Density, DialSize, LookSettings, Side, TabLayout, Theme, Wallpaper};

use crate::address::ENGINES;
use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::fonts;
use crate::settings::Settings;
use crate::system;
use crate::theme::Look;
use crate::view::{button, field, heading, line, quiet_button, section, slide, switch};

const HOME: &str = "https://atomalabs.org/";
const SIDE: f32 = 242.0;
const GAP: f32 = 48.0;
const TEXT: f32 = 720.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    General,
    Look,
    Sidebar,
    Privacy,
    Downloads,
    Keys,
    Sounds,
    Windows,
    Performance,
    About,
}

pub const PARTS: [(Part, &str, &str); 10] = [
    (Part::General, "Basics", "sliders-horizontal"),
    (Part::Look, "Look", "palette"),
    (Part::Sidebar, "Sidebar", "panel-left"),
    (Part::Privacy, "Privacy and security", "shield"),
    (Part::Downloads, "Downloads", "download"),
    (Part::Keys, "Keyboard shortcuts", "keyboard"),
    (Part::Sounds, "Sounds", "volume-2"),
    (Part::Windows, "Small windows", "picture-in-picture-2"),
    (Part::Performance, "Performance", "gauge"),
    (Part::About, "About", "info"),
];

fn choose<T: Copy + PartialEq>(ui: &mut Ui, look: &Look, title: &str, all: &[T], label: fn(T) -> &'static str, value: &mut T) {
    ui.label(RichText::new(title).color(look.quiet));
    ui.horizontal_wrapped(|ui| {
        for one in all {
            if ui.add(Button::new(t(label(*one))).selected(*value == *one).min_size(vec2(0.0, 32.0))).clicked() {
                *value = *one;
            }
        }
    });
}

impl Browser {
    pub fn show_settings(&mut self, part: Part) {
        self.settings_part = part;
        self.show_page(Page::Settings);
    }

    pub fn draw_settings(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let wide = area.width() > 720.0;
        let mut rest = area;
        if wide {
            let left = area.min.x + ((area.width() - SIDE - GAP - TEXT) / 2.0).max(14.0);
            rest.min.x = left + SIDE;
            let side = Rect::from_min_max(pos2(left, area.min.y + 32.0), pos2(rest.min.x, area.max.y));
            ui.scope_builder(UiBuilder::new().max_rect(side).id_salt("parts"), |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                heading(ui, t("Settings"));
                self.draw_parts(ui, side.width());
                self.draw_private_note(ui);
            });
        }
        ui.scope_builder(UiBuilder::new().max_rect(rest).id_salt(("part", format!("{:?}", self.settings_part))), |ui| {
            let before = if wide { GAP } else { 24.0 };
            let width = (rest.width() - before - 24.0).min(TEXT);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let place = Rect::from_min_size(pos2(rest.min.x + before, ui.max_rect().min.y + 32.0), vec2(width, 100.0));
                ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                    ui.spacing_mut().button_padding = vec2(13.0, 6.0);
                    ui.spacing_mut().item_spacing.y = 9.0;
                    if !wide {
                        ui.horizontal_wrapped(|ui| {
                            for (part, name, _) in PARTS {
                                if ui.add(Button::new(t(name)).selected(part == self.settings_part)).clicked() {
                                    self.settings_part = part;
                                }
                            }
                        });
                        self.draw_private_note(ui);
                        ui.add_space(10.0);
                    }
                    let mut settings = self.settings.clone();
                    self.draw_part(ui, &mut settings);
                    if settings != self.settings {
                        self.actions.push(Action::Change(settings));
                    }
                    ui.add_space(40.0);
                });
            });
        });
    }

    fn draw_parts(&mut self, ui: &mut Ui, width: f32) {
        let look = self.look;
        for (part, name, icon) in PARTS {
            let on = part == self.settings_part;
            let text = ui.painter().layout(t(name).to_owned(), FontId::proportional(13.5), if on { look.ink } else { look.quiet }, width - 44.0);
            let (row, response) = ui.allocate_exact_size(vec2(width, text.size().y.max(18.0) + 16.0), Sense::click());
            if on || response.hovered() {
                ui.painter().rect_filled(row, look.small_corners(), if on { look.tint } else { look.hover });
            }
            let color = if on { look.accent } else { look.quiet };
            draw::icon(ui.painter(), icon, pos2(row.min.x + 18.0, row.center().y), 15.0, color);
            ui.painter().galley(pos2(row.min.x + 36.0, row.center().y - text.size().y / 2.0), text, look.ink);
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, t(name)));
            if response.clicked() {
                self.settings_part = part;
            }
        }
    }

    fn draw_private_note(&self, ui: &mut Ui) {
        if self.private {
            ui.add_space(12.0);
            let text = t("Changes you make here last until you close this private window.");
            ui.add(Label::new(RichText::new(text).size(12.5).color(self.look.quiet)).wrap());
        }
    }

    fn draw_part(&mut self, ui: &mut Ui, settings: &mut Settings) {
        match self.settings_part {
            Part::General => self.draw_general(ui, settings),
            Part::Look => {
                heading(ui, t("Look"));
                self.draw_themes(ui, settings);
                if quiet_button(ui, t("Builder and mods")) {
                    self.actions.push(Action::Do(Box::new(|browser| browser.show_page(Page::Studio))));
                }
                self.draw_shape_settings(ui, settings);
                section(ui, t("Start page"));
                self.draw_start_settings(ui, settings);
            }
            Part::Sidebar => {
                heading(ui, t("Sidebar"));
                self.draw_sidebar_settings(ui, settings);
            }
            Part::Privacy => {
                heading(ui, t("Privacy and security"));
                self.draw_shield_settings(ui, settings);
                section(ui, t("Browsing history"));
                switch(ui, &mut settings.remember_history, t("Remember history"));
                self.draw_exit_settings(ui, settings);
                self.draw_asks_settings(ui, settings);
            }
            Part::Downloads => {
                heading(ui, t("Downloads"));
                self.draw_download_settings(ui, settings);
            }
            Part::Keys => {
                heading(ui, t("Keyboard shortcuts"));
                self.draw_key_settings(ui, settings);
            }
            Part::Sounds => {
                heading(ui, t("Sounds"));
                self.draw_sound_settings(ui, settings);
            }
            Part::Windows => {
                heading(ui, t("Small windows"));
                self.draw_popout_settings(ui, settings);
            }
            Part::Performance => {
                heading(ui, t("Performance"));
                if quiet_button(ui, t("Control")) {
                    self.actions.push(Action::Do(Box::new(|browser| browser.show_page(Page::Control))));
                }
                self.draw_rest(ui, settings);
                switch(ui, &mut settings.background_quality, t("Lower quality in the background"));
                ui.label(RichText::new(t("After a minute out of sight, YouTube videos load in at most 480p and use less traffic; the sound stays as it is. What has loaded that way still plays after you come back, so the picture can turn soft for about half a minute, in 4K for longer. Other sites are not changed.")).color(self.look.quiet));
                self.draw_graphics(ui, settings);
            }
            Part::About => self.draw_about(ui, settings),
        }
    }

    fn draw_general(&mut self, ui: &mut Ui, settings: &mut Settings) {
        heading(ui, t("Basics"));
        section(ui, t("Search engine"));
        ui.horizontal_wrapped(|ui| {
            for engine in &ENGINES {
                let chosen = settings.engine == engine.id;
                if ui.add(Button::new(engine.name).selected(chosen).min_size(vec2(0.0, 32.0))).clicked() {
                    settings.engine = engine.id.to_owned();
                }
            }
            if ui.add(Button::new(t("Your own search engine")).selected(settings.engine == "custom").min_size(vec2(0.0, 32.0))).clicked() {
                settings.engine = "custom".to_owned();
            }
        });
        if settings.engine == "custom" {
            field(&self.look).show(ui, |ui| {
                let edit = egui::TextEdit::singleline(&mut settings.custom_search).frame(egui::Frame::NONE).desired_width(f32::INFINITY);
                ui.add(edit.hint_text("https://example.com/search?q=%s"));
            });
            let (text, color) = if settings.custom_search.is_empty() {
                (t("Search for something on the site, copy the address and replace your words with %s."), self.look.quiet)
            } else if settings.own_search().is_none() {
                (t("Start with https:// and put %s where the words go."), self.look.danger)
            } else {
                ("", self.look.quiet)
            };
            if !text.is_empty() {
                ui.label(RichText::new(text).color(color));
            }
        }

        section(ui, t("Language"));
        let current = LANGUAGES.iter().find(|(code, _)| *code == settings.language).map_or(t("Follow Windows"), |(_, name)| name);
        ComboBox::from_id_salt("language").selected_text(current).width(240.0).height(420.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.language, "system".to_owned(), t("Follow Windows"));
            for (code, name) in LANGUAGES {
                self.fonts.for_text(ui.ctx(), name);
                ui.selectable_value(&mut settings.language, code.to_owned(), name);
            }
        });

        section(ui, t("When Odin starts"));
        ui.radio_value(&mut settings.restore, true, t("Continue where I stopped"));
        ui.radio_value(&mut settings.restore, false, t("Open the start page"));
    }

    fn draw_shape_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let before = self.worn.look.clone();
        let mut worn = before.clone();
        switch(ui, &mut worn.follow_system, t("Follow Windows"))
            .on_hover_text(tf("{dark} when Windows is dark, {light} when it is light.", &[("dark", t("Raven")), ("light", t("Bone"))]));
        section(ui, t("Shape and layout"));
        choose(ui, &self.look, t("Tabs"), TabLayout::ALL, TabLayout::label, &mut worn.tab_layout);
        choose(ui, &self.look, t("Density"), Density::ALL, Density::label, &mut worn.density);
        slide(ui, Slider::new(&mut worn.corners, 0..=18).suffix(" px").text(t("Corner rounding")));
        switch(ui, &mut worn.bookmarks_bar, t("Bookmarks bar"));
        section(ui, t("Toolbar"));
        switch(ui, &mut worn.toolbar.home, t("Start page button"));
        switch(ui, &mut worn.toolbar.reload, t("Reload button"));
        switch(ui, &mut worn.toolbar.shield, t("Number of blocked requests"));
        switch(ui, &mut worn.toolbar.bookmark, t("Bookmark star"));
        switch(ui, &mut worn.toolbar.downloads, t("Downloads button"));
        switch(ui, &mut worn.toolbar.workspace_name, t("Workspace name"));
        if worn != before {
            self.change_worn(settings, |look| *look = worn);
        }
    }

    fn draw_sidebar_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        let before = self.worn.look.clone();
        let mut worn = before.clone();
        switch(ui, &mut worn.sidebar_visible, t("Show the sidebar"));
        ui.label(RichText::new(t("The builder can move it, reorder it and take pieces out.")).color(look.quiet));
        choose(ui, &look, t("Position"), Side::ALL, Side::label, &mut worn.sidebar_side);
        if worn != before {
            self.change_worn(settings, |look| *look = worn);
        }
        section(ui, t("Sites in the sidebar"));
        for panel in self.settings.panels.clone() {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
            self.fonts.for_text(ui.ctx(), &panel.name);
            self.draw_panel_icon(ui, &panel, pos2(row.min.x + 14.0, row.center().y), look.ink);
            let name = line(ui, &panel.name, 13.5, look.ink, row.width() * 0.45);
            let address = line(ui, &crate::address::short(&panel.url), 12.5, look.quiet, row.width() * 0.4);
            let after = row.min.x + 36.0 + name.size().x + 12.0;
            ui.painter().galley(pos2(row.min.x + 36.0, row.center().y - name.size().y / 2.0), name, look.ink);
            ui.painter().galley(pos2(after, row.center().y - address.size().y / 2.0), address, look.quiet);
            let cross = Rect::from_center_size(pos2(row.max.x - 16.0, row.center().y), vec2(28.0, 28.0));
            ui.push_id(&panel.id, |ui| {
                if button(ui, &look, cross, "x", true, t("Remove from sidebar")).clicked() {
                    let id = panel.id.clone();
                    self.actions.push(Action::Do(Box::new(move |browser| browser.change_panels(|panels| panels.retain(|panel| panel.id != id)))));
                }
            });
        }
        ui.add_space(8.0);
        self.draw_panel_choice(ui);
    }

    pub fn change_worn(&self, settings: &mut Settings, change: impl FnOnce(&mut LookSettings)) {
        let mods = self.shelf.switched_on(&settings.appearance.own.mods);
        let mut look = settings.appearance.worn(&mods).look;
        change(&mut look);
        settings.appearance.change(&mods, look);
    }

    pub fn draw_themes(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        let current = self.worn.look.clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            for theme in Theme::ALL.iter().copied() {
                let own = Look::new(&LookSettings { theme, follow_system: false, ..current.clone() }, false);
                let (card, response) = ui.allocate_exact_size(vec2(172.0, 62.0), Sense::click());
                let chosen = current.theme == theme && !current.follow_system;
                let border = if chosen { Stroke::new(2.0_f32, look.accent) } else { Stroke::new(1.0_f32, look.line) };
                ui.painter().rect(card, 12.0, own.base, border, StrokeKind::Inside);
                ui.painter().circle_filled(pos2(card.min.x + 26.0, card.center().y), 9.0, own.accent);
                ui.painter().text(pos2(card.min.x + 46.0, card.center().y), Align2::LEFT_CENTER, t(theme.label()), FontId::proportional(13.5), own.ink);
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, t(theme.label())));
                if response.clicked() {
                    self.change_worn(settings, |look| {
                        look.theme = theme;
                        look.follow_system = false;
                    });
                }
            }
        });
    }

    pub fn draw_start_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        let before = self.worn.look.clone();
        let mut worn = before.clone();
        ui.label(RichText::new(t("Background")).color(look.quiet));
        ui.horizontal_wrapped(|ui| {
            for value in Wallpaper::ALL.iter().copied() {
                if ui.add(Button::new(t(value.label())).selected(worn.wallpaper == value).min_size(vec2(0.0, 32.0))).clicked() {
                    if value == Wallpaper::Image && settings.wallpaper_stamp == 0 && self.worn.wallpaper_of.is_none() {
                        self.actions.push(Action::ChoosePicture);
                    } else {
                        worn.wallpaper = value;
                    }
                }
            }
        });
        match worn.wallpaper {
            Wallpaper::Eye => {
                switch(ui, &mut worn.wallpaper_motion, t("Move the eye"))
                    .on_hover_text(t("Two ravens made of sparks circle the pupil. Stays still if animations are off in Windows."));
                ui.add_enabled_ui(worn.wallpaper_motion, |ui| {
                    switch(ui, &mut settings.intro, t("Opening animation"))
                        .on_hover_text(t("Stars come together on the start page when Odin starts. Nothing waits for them."));
                });
            }
            Wallpaper::Image => {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.label(t("Your picture"));
                    if quiet_button(ui, t("Choose")) {
                        self.actions.push(Action::ChoosePicture);
                    }
                });
                slide(ui, Slider::new(&mut worn.wallpaper_dim, 0..=90).suffix(" %").text(t("Picture dimming")));
            }
            Wallpaper::Ridges | Wallpaper::Plain => {}
        }
        ui.add_space(6.0);
        switch(ui, &mut worn.show_clock, t("Clock"));
        switch(ui, &mut worn.clock_24h, t("24-hour time"));
        switch(ui, &mut worn.show_search, t("Search field"));
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::left_to_right(Align::Center), |ui| {
            ui.label(t("Site tiles"));
            for value in DialSize::ALL.iter().copied() {
                if ui.add(Button::new(t(value.label())).selected(worn.dial_size == value).min_size(vec2(0.0, 32.0))).clicked() {
                    worn.dial_size = value;
                }
            }
        });
        if worn != before {
            self.change_worn(settings, |look| *look = worn);
        }
    }

    fn draw_about(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        heading(ui, t("About"));
        ui.horizontal(|ui| {
            if let Some((small, _)) = &self.marks {
                ui.add(Image::from_texture((small.id(), vec2(36.0, 36.0))).tint(look.accent));
            }
            ui.vertical(|ui| {
                ui.label(RichText::new("Odin").font(FontId::new(16.0, fonts::strong())));
                ui.label(RichText::new(tf("Version {version}", &[("version", env!("CARGO_PKG_VERSION"))])).color(look.quiet));
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(t("Made by"));
            if ui.link("Atoma Labs").clicked() {
                self.actions.push(Action::OpenInNewTab(HOME.to_owned()));
            }
        });
        if let Some(licences) = system::beside("licences.html")
            && ui.link(t("Licences of the software in Odin")).clicked()
        {
            self.actions.push(Action::OpenInNewTab(licences));
        }
        self.draw_update_settings(ui, settings);
    }
}
