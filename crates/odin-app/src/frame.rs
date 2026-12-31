use std::time::{Duration, Instant};

use egui::{
    Button, FontId, Id, Image, PointerButton, Popup, PopupCloseBehavior, Rect, Response, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};
use odin_lang::t;
use odin_mods::{Edge, LookSettings, Side, TabLayout, TabMark, TabState, Theme, Tool};

use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::find;
use crate::fonts;
use crate::keys::Command;
use crate::panels::Aside;
use crate::sidebar;
use crate::theme::{Look, color};
use crate::view::{button, key_button, line, low_menu, menu_look, menu_row, menu_rule, ring};

const PINNED: f32 = 40.0;
const NARROW: f32 = 38.0;
const NARROW_ACTIVE: f32 = 90.0;
const MARKS: f32 = 34.0;
const MOST_MARKS: usize = 40;
const MENU: f32 = 316.0;

fn page_icon(page: Page) -> Option<&'static str> {
    Some(match page {
        Page::Start => return None,
        Page::Web => "globe",
        Page::History => "history",
        Page::Bookmarks => "bookmark",
        Page::Downloads => "download",
        Page::SavedTabs => "archive-restore",
        Page::Crashes => "heart-pulse",
        Page::Control => "gauge",
        Page::Cleaner => "brush-cleaning",
        Page::Player => "music",
        Page::Extensions => "puzzle",
        Page::Studio => "layout-template",
        Page::Settings => "settings",
    })
}

impl Browser {
    pub fn draw(&mut self, ui: &mut Ui) {
        let look = self.look;
        let area = ui.max_rect();
        self.covered.clear();
        ui.painter().rect_filled(area, 0.0, look.base);
        self.draw_backdrop(ui, area);
        self.aside_area = Rect::NOTHING;
        let whole = self.full();
        let mut rest = area;
        if !whole {
            rest = self.draw_surroundings(ui, area);
        } else {
            rest.min.y += self.draw_asks(ui, rest);
        }
        let scale = ui.ctx().pixels_per_point();
        self.page_area = Rect::from_min_max((rest.min * scale).round() / scale, (rest.max * scale).round() / scale);
        self.fit_page();
        let (content, page) = (self.page_area, self.tab().page);
        let round = if whole { 0.0 } else { look.shape.corners };
        ui.scope_builder(UiBuilder::new().max_rect(content).id_salt(self.tab().id), |ui| {
            ui.set_clip_rect(content.intersect(ui.clip_rect()));
            match page {
                Page::Web => self.draw_site(ui, self.active),
                Page::Start => self.draw_start(ui),
                page => {
                    ui.painter().rect_filled(content, look.corners(), look.page());
                    self.draw_own_page(ui, page, false);
                }
            }
        });
        if round > 0.0 && matches!(page, Page::Web | Page::Start) {
            self.round_off(ui, content, round);
        }
        self.draw_status(ui);
        self.draw_control(ui);
        self.draw_space_editor(ui);
        self.draw_close_question(ui);
        self.draw_panel_editor(ui);
        self.draw_notices(ui);
        self.draw_over(ui);
    }

    fn draw_surroundings(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        let look = self.look;
        let worn = self.worn.look.clone();
        let gap = look.shape.gap;
        let left = worn.sidebar_side == Side::Left;
        let mut rest = area;
        if worn.sidebar_visible {
            let side = if left { take_left(&mut rest, sidebar::WIDTH) } else { take_right(&mut rest, sidebar::WIDTH) };
            self.draw_sidebar(ui, side);
        }
        let tabs_high = look.shape.tab_height + 8.0;
        let tool_high = look.shape.toolbar_height;
        if worn.tab_layout == TabLayout::Top {
            let row = take_top(&mut rest, tabs_high);
            self.draw_tab_row(ui, row);
        }
        if worn.toolbar_place == Edge::Top {
            let row = take_top(&mut rest, tool_high);
            self.draw_toolbar(ui, row);
        }
        if worn.bookmarks_bar && worn.marks_place == Edge::Top {
            let row = take_top(&mut rest, MARKS);
            self.draw_marks(ui, row);
        }
        if worn.tab_layout == TabLayout::Bottom {
            let row = take_bottom(&mut rest, tabs_high);
            self.draw_tab_row(ui, row);
        }
        if worn.toolbar_place == Edge::Bottom {
            let row = take_bottom(&mut rest, tool_high);
            self.draw_toolbar(ui, row);
        }
        if worn.bookmarks_bar && worn.marks_place == Edge::Bottom {
            let row = take_bottom(&mut rest, MARKS);
            self.draw_marks(ui, row);
        }
        let bars = self.draw_asks(ui, rest);
        rest.min.y += bars;
        if self.find.open && self.view().is_some() {
            let row = take_top(&mut rest, find::HEIGHT);
            self.draw_find(ui, row);
        }
        let column = look.shape.tab_width + 14.0;
        let (mut free_left, mut free_right) = (!worn.sidebar_visible || !left, !worn.sidebar_visible || left);
        match worn.tab_layout {
            TabLayout::Left => {
                let side = take_left(&mut rest, column);
                self.draw_tab_column(ui, side);
                free_left = false;
            }
            TabLayout::Right => {
                let side = take_right(&mut rest, column);
                self.draw_tab_column(ui, side);
                free_right = false;
            }
            TabLayout::Top | TabLayout::Bottom => {}
        }
        if free_left {
            rest.min.x += gap;
        }
        if free_right {
            rest.max.x -= gap;
        }
        rest.max.y -= gap;
        if worn.tab_layout != TabLayout::Top && worn.toolbar_place == Edge::Bottom {
            rest.min.y += gap;
        }
        if self.aside.is_some() {
            let width = self.aside_width().min(rest.width() - 160.0).max(120.0);
            let side = if left { take_left(&mut rest, width) } else { take_right(&mut rest, width) };
            let between = gap.max(8.0);
            if left {
                rest.min.x += between;
            } else {
                rest.max.x -= between;
            }
            self.draw_aside(ui, side, left);
        }
        rest
    }

    fn draw_tab_row(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        let shape = look.shape;
        self.draw_empty_strip(ui, area);
        let own = self.own_tabs();
        let start = area.min.x + 6.0;
        let room = area.width() - 6.0 - 40.0;
        let pinned = own.iter().filter(|index| self.tabs[**index].pinned).count();
        let loose = (own.len() - pinned).max(1) as f32;
        let free = room - pinned as f32 * (PINNED + shape.tab_gap);
        let mut width = (free / loose - shape.tab_gap).min(shape.tab_width);
        let active_width = width.max(NARROW_ACTIVE.min(shape.tab_width));
        if width < active_width && loose > 1.0 {
            width = ((free - active_width - shape.tab_gap) / (loose - 1.0) - shape.tab_gap).min(shape.tab_width);
        }
        let width = width.max(NARROW);
        let mut at = 0.0;
        let mut places: Vec<(usize, Rect)> = Vec::new();
        let top = area.center().y - shape.tab_height / 2.0;
        for index in own {
            let tab = &self.tabs[index];
            let wide = if tab.pinned { PINNED } else if index == self.active { active_width } else { width };
            places.push((index, Rect::from_min_size(pos2(start + at, top), vec2(wide, shape.tab_height))));
            at += wide + shape.tab_gap;
        }
        let shown = Rect::from_min_max(pos2(start, area.min.y), pos2(start + room, area.max.y));
        let active = self.tab().id;
        let most = (at - room).max(0.0);
        if let Some((_, place)) = places.iter().find(|(index, _)| *index == self.active)
            && self.spaces.strip_shown != Some((active, false))
        {
            self.spaces.strip_shown = Some((active, false));
            let from = place.min.x - start;
            self.spaces.strip = self.spaces.strip.min(from).max(from + place.width() - room);
        }
        if ui.rect_contains_pointer(shown) {
            let by = ui.input(|input| input.smooth_scroll_delta.x + input.smooth_scroll_delta.y);
            self.spaces.strip -= by;
        }
        let held = ui.ctx().dragged_id().is_some_and(|id| places.iter().any(|(index, _)| Id::new(("tab", self.tabs[*index].id)) == id));
        if let Some(at) = ui.input(|input| input.pointer.interact_pos()).filter(|_| held) {
            let by = (at.x - shown.max.x + 24.0).max(0.0) - (shown.min.x + 24.0 - at.x).max(0.0);
            let next = (self.spaces.strip + by.clamp(-12.0, 12.0)).clamp(0.0, most);
            if next != self.spaces.strip {
                self.spaces.strip = next;
                ui.ctx().request_repaint();
            }
        }
        self.spaces.strip = self.spaces.strip.clamp(0.0, most);
        let offset = vec2(self.spaces.strip, 0.0);
        places.iter_mut().for_each(|(_, place)| *place = place.translate(-offset));
        ui.scope_builder(UiBuilder::new().max_rect(shown).id_salt("tab row"), |ui| {
            ui.set_clip_rect(shown);
            for slot in 0..places.len() {
                self.draw_tab(ui, &places, slot, false);
            }
        });
        let plus = Rect::from_center_size(pos2((start + at - offset.x).min(shown.max.x) + 17.0, area.center().y), vec2(30.0, 30.0));
        if key_button(ui, &look, plus, "plus", true, t("New tab"), self.settings.shortcuts.label(Command::NewTab)).clicked() {
            self.actions.push(Action::Run(Command::NewTab));
        }
    }

    fn draw_empty_strip(&mut self, ui: &Ui, area: Rect) {
        if ui.interact(area, Id::new("empty strip"), Sense::click()).double_clicked() {
            self.actions.push(Action::Run(Command::NewTab));
        }
    }

    fn draw_tab_column(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        let shape = look.shape;
        self.draw_empty_strip(ui, area);
        let step = shape.tab_height + shape.tab_gap.max(1.0);
        ui.scope_builder(UiBuilder::new().max_rect(area.shrink2(vec2(7.0, 4.0))).id_salt("tab column"), |ui| {
            egui::ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                let own = self.own_tabs();
                let (all, _) = ui.allocate_exact_size(vec2(area.width() - 14.0, step * (own.len() + 1) as f32), Sense::hover());
                let row = |slot: usize| Rect::from_min_size(pos2(all.min.x, all.min.y + step * slot as f32), vec2(all.width(), shape.tab_height));
                let places: Vec<(usize, Rect)> = own.into_iter().enumerate().map(|(slot, index)| (index, row(slot))).collect();
                for slot in 0..places.len() {
                    self.draw_tab(ui, &places, slot, true);
                }
                let place = row(places.len());
                if self.spaces.strip_shown != Some((self.tab().id, true)) {
                    self.spaces.strip_shown = Some((self.tab().id, true));
                    if let Some((_, place)) = places.iter().find(|(index, _)| *index == self.active) {
                        ui.scroll_to_rect(*place, None);
                    }
                }
                let plus = ui.interact(place, Id::new("new tab row"), Sense::click());
                if plus.hovered() {
                    ui.painter().rect_filled(place, look.small_corners(), look.hover);
                }
                draw::icon(ui.painter(), "plus", pos2(place.min.x + 17.0, place.center().y), 15.0, look.quiet);
                let text = line(ui, t("New tab"), 13.0, look.quiet, place.width() - 40.0);
                ui.painter().galley(pos2(place.min.x + 32.0, place.center().y - text.size().y / 2.0), text, look.quiet);
                plus.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("New tab")));
                ring(ui, &look, &plus);
                if plus.clicked() {
                    self.actions.push(Action::Run(Command::NewTab));
                }
            });
        });
    }

    fn draw_tab(&mut self, ui: &mut Ui, places: &[(usize, Rect)], slot: usize, column: bool) {
        let look = self.look;
        let shape = look.shape;
        let (index, place) = places[slot];
        let name = self.tabs[index].name();
        self.fonts.for_text(ui.ctx(), &name);
        let tab = &self.tabs[index];
        let id = tab.id;
        let active = index == self.active;
        let response = ui.interact(place, Id::new(("tab", id)), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, &name));
        let close_id = Id::new(("close", id));
        let reached = response.has_focus() || ui.memory(|memory| memory.has_focus(close_id));
        let hovered = response.hovered() || response.contains_pointer() || reached;
        let state = match (active, hovered) {
            (true, _) => TabState::Active,
            (_, true) => TabState::Hovered,
            _ => TabState::Idle,
        };
        let asleep = tab.page == Page::Web && tab.view.is_none() && tab.broken.is_none();
        let paint = look.whole.tab(state, asleep);
        let corners = shape.tab_corners.min(place.height() / 2.0);
        if let Some(fill) = paint.fill {
            ui.painter().rect_filled(place, corners, color(fill.color).gamma_multiply(fill.opacity));
        }
        match paint.mark {
            TabMark::None => {}
            TabMark::Beside => {
                let mark = Rect::from_center_size(pos2(place.min.x + 1.5, place.center().y), vec2(3.0, 14.0));
                ui.painter().rect_filled(mark, 1.5, look.accent);
            }
            TabMark::Below => {
                let mark = Rect::from_min_max(pos2(place.min.x + 6.0, place.max.y - 2.0), pos2(place.max.x - 6.0, place.max.y));
                ui.painter().rect_filled(mark, 1.0, look.accent);
            }
        }
        let ink = color(paint.ink).gamma_multiply(paint.opacity);
        let on_accent = paint.fill.is_some_and(|fill| fill.color == look.whole.colors.accent);
        let (accent, quiet) = if on_accent { (ink, ink) } else { (look.accent, look.quiet) };
        let small = tab.pinned && !column;
        let center = if small || place.width() < 56.0 && !active { place.center() } else { pos2(place.min.x + 18.0, place.center().y) };
        if tab.loading {
            let time = ui.input(|input| input.time);
            draw::spinner(ui.painter(), center, 15.0, time, accent);
        } else if let Some(icon) = &tab.icon {
            let area = Rect::from_center_size(center, vec2(16.0, 16.0));
            Image::from_texture((icon.id(), area.size())).tint(egui::Color32::WHITE.gamma_multiply(paint.opacity)).paint_at(ui, area);
        } else if let Some(icon) = page_icon(tab.page) {
            let shade = if active && tab.page != Page::Web { accent } else { quiet };
            draw::icon(ui.painter(), icon, center, 15.0, shade.gamma_multiply(paint.opacity));
        } else if let Some((small, _)) = &self.marks {
            let area = Rect::from_center_size(center, vec2(16.0, 16.0));
            Image::from_texture((small.id(), area.size())).tint(accent).paint_at(ui, area);
        }
        if tab.loading {
            self.wake_by(Instant::now() + Duration::from_millis(40));
        }
        let tab = &self.tabs[index];
        let closable = !small && (active || hovered) && place.width() > 64.0;
        let mut end = place.max.x - if closable { 28.0 } else { 8.0 };
        let mut on_part = false;
        if (tab.muted || tab.audible) && small {
            let badge = place.right_bottom() - vec2(10.0, 9.0);
            ui.painter().circle_filled(badge, 7.5, look.raised);
            draw::icon(ui.painter(), if tab.muted { "volume-x" } else { "volume-2" }, badge, 10.0, look.ink);
        }
        if (tab.muted || tab.audible) && !small && place.width() > 80.0 {
            let area = Rect::from_center_size(pos2(end - 8.0, place.center().y), vec2(20.0, 20.0));
            let sound = ui.interact(area, Id::new(("sound", id)), Sense::click());
            let muted = tab.muted;
            draw::icon(ui.painter(), if muted { "volume-x" } else { "volume-2" }, area.center(), 13.0, if sound.hovered() && !on_accent { look.ink } else { quiet });
            on_part |= sound.hovered();
            if sound.on_hover_text(if muted { t("Unmute") } else { t("Mute") }).clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| {
                    if let Some(index) = browser.place(id) {
                        browser.mute(index, !muted);
                    }
                })));
            }
            end -= 22.0;
        }
        if !small && place.width() > 64.0 {
            let font = FontId::new(13.0, if paint.bold { fonts::strong() } else { egui::FontFamily::Proportional });
            let mut job = egui::text::LayoutJob::single_section(name.clone(), egui::TextFormat { font_id: font, color: ink, extra_letter_spacing: shape.tab_letter_spacing, ..Default::default() });
            job.wrap = egui::text::TextWrapping::truncate_at_width((end - place.min.x - 32.0).max(0.0));
            let text = ui.painter().layout_job(job);
            ui.painter().galley(pos2(place.min.x + 32.0, place.center().y - text.size().y / 2.0), text, ink);
        }
        if closable {
            let cross = Rect::from_center_size(pos2(place.max.x - 16.0, place.center().y), vec2(20.0, 20.0));
            let close = ui.interact(cross, close_id, Sense::click());
            close.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Close tab")));
            if close.hovered() {
                on_part = true;
                ui.painter().rect_filled(cross, 6.0, look.line);
            }
            draw::icon(ui.painter(), "x", cross.center(), 12.0, if close.hovered() { look.ink } else { quiet });
            ring(ui, &look, &close);
            if close.clicked() {
                self.actions.push(Action::Close(index));
            }
        }
        ring(ui, &look, &response);
        if response.gained_focus() && !column {
            let shown = ui.clip_rect();
            self.spaces.strip += (place.max.x - shown.max.x).max(0.0) - (shown.min.x - place.min.x).max(0.0);
        }
        if response.middle_clicked() {
            self.actions.push(Action::Close(index));
        } else if response.drag_started_by(PointerButton::Primary) || response.clicked() {
            if !active && !on_part {
                self.actions.push(Action::Select(index));
            }
        } else if response.dragged_by(PointerButton::Primary)
            && let Some(at) = response.interact_pointer_pos()
        {
            let along = |place: &Rect| if column { place.y_range() } else { place.x_range() };
            let spot = if column { at.y } else { at.x };
            let pinned = self.tabs[index].pinned;
            let away = |slot: &usize| {
                let place = along(&places[*slot].1);
                (place.min - spot).max(spot - place.max).max(0.0)
            };
            let alike = (0..places.len()).filter(|slot| self.tabs[places[*slot].0].pinned == pinned);
            let target = alike.min_by(|one, other| away(one).total_cmp(&away(other)));
            if column {
                ui.scroll_to_rect(Rect::from_center_size(pos2(place.center().x, at.y), vec2(1.0, shape.tab_height * 2.0)), None);
            }
            if let Some(target) = target.filter(|target| *target != slot) {
                let before = if target > slot { places.get(target + 1) } else { places.get(target) };
                self.actions.push(Action::MoveBefore(id, before.map(|(index, _)| self.tabs[*index].id)));
            }
        }
        if !response.dragged() && !on_part {
            let tab = &self.tabs[index];
            let address = crate::address::short(&tab.url);
            let whole = tab.page == Page::Web && !address.is_empty() && address != name;
            response.clone().on_hover_text(if whole { format!("{name}\n{address}") } else { name });
        }
        self.tab_menu(&response, index);
    }

    fn draw_toolbar(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        let middle = area.center().y;
        let order: Vec<Tool> = self.worn.look.toolbar_order.iter().copied().filter(|tool| self.worn.look.shows_tool(*tool)).collect();
        let split = order.iter().position(|tool| *tool == Tool::Address).unwrap_or(order.len());
        let mut left = area.min.x + 6.0;
        let mut right = area.max.x - 6.0;
        for tool in &order[..split] {
            let width = self.tool_width(ui, *tool);
            let place = Rect::from_min_size(pos2(left, middle - 16.0), vec2(width, 32.0));
            self.draw_tool(ui, *tool, place);
            left += width + 2.0;
        }
        for tool in order.get(split + 1..).unwrap_or_default().iter().rev() {
            let width = self.tool_width(ui, *tool);
            let place = Rect::from_min_size(pos2(right - width, middle - 16.0), vec2(width, 32.0));
            self.draw_tool(ui, *tool, place);
            right -= width + 2.0;
        }
        if self.private {
            let text = line(ui, t("Private"), 13.0, look.accent, 160.0);
            let place = Rect::from_min_max(pos2(right - text.size().x - 36.0, middle - 13.0), pos2(right - 4.0, middle + 13.0));
            ui.painter().rect_filled(place, look.small_corners(), look.tint);
            draw::icon(ui.painter(), "hat-glasses", pos2(place.min.x + 15.0, middle), 15.0, look.accent);
            ui.painter().galley(pos2(place.min.x + 26.0, middle - text.size().y / 2.0), text, look.accent);
            right = place.min.x - 4.0;
        }
        let half = look.shape.address_height / 2.0;
        self.draw_address(ui, Rect::from_min_max(pos2(left + 2.0, middle - half), pos2(right - 2.0, middle + half)));
    }

    fn workspace_name(&self) -> String {
        let current = self.workspaces.current();
        self.workspaces.list().iter().find(|space| space.id == current).map_or_else(String::new, |space| space.shown(t).to_owned())
    }

    fn tool_width(&self, ui: &Ui, tool: Tool) -> f32 {
        match tool {
            Tool::Workspace => line(ui, &self.workspace_name(), 13.0, self.look.quiet, 160.0).size().x + 16.0,
            _ => 32.0,
        }
    }

    fn draw_tool(&mut self, ui: &mut Ui, tool: Tool, place: Rect) {
        let look = self.look;
        let (icon, on, hint, command) = match tool {
            Tool::Back => ("arrow-left", self.can_step().0, t("Back"), Command::Back),
            Tool::Forward => ("arrow-right", self.can_step().1, t("Forward"), Command::Forward),
            Tool::Reload if self.tab().loading => {
                if button(ui, &look, place, "x", true, t("Stop")).clicked() {
                    self.actions.push(Action::Stop);
                }
                return;
            }
            Tool::Reload => ("rotate-cw", self.tab().page == Page::Web, t("Reload"), Command::Reload),
            Tool::Home => ("house", true, t("Start page"), Command::Home),
            Tool::Cleaner => ("brush-cleaning", true, t("Cleaner"), Command::Cleaner),
            Tool::Player => {
                self.draw_player_button(ui, place);
                return;
            }
            Tool::Extensions => ("puzzle", true, t("Extensions"), Command::Extensions),
            Tool::Downloads => {
                self.draw_downloads_button(ui, place);
                return;
            }
            Tool::Menu => {
                let menu = button(ui, &look, place, "menu", true, t("Menu"));
                self.draw_menu(&menu);
                return;
            }
            Tool::Workspace => {
                let name = self.workspace_name();
                self.fonts.for_text(ui.ctx(), &name);
                let text = line(ui, &name, 13.0, look.quiet, 160.0);
                let response = ui.interact(place, Id::new("workspace name"), Sense::click());
                ui.painter().galley(pos2(place.min.x + 8.0, place.center().y - text.size().y / 2.0), text, look.quiet);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
                ring(ui, &look, &response);
                self.draw_workspace_list(&response);
                return;
            }
            Tool::Address => return,
        };
        if key_button(ui, &look, place, icon, on, hint, self.settings.shortcuts.label(command)).clicked() {
            self.actions.push(Action::Run(command));
        }
    }

    fn draw_workspace_list(&mut self, response: &Response) {
        let list: Vec<(u32, String)> = self.workspaces.list().iter().map(|space| (space.id, space.shown(t).to_owned())).collect();
        let current = self.workspaces.current();
        Popup::menu(response).width(200.0).style(menu_look).show(|ui| {
            for (id, name) in list {
                if ui.add(Button::selectable(id == current, name)).clicked() {
                    self.actions.push(Action::Do(Box::new(move |browser| browser.go_to_workspace(id))));
                }
            }
        });
    }

    fn draw_marks(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        let marks = self.marks().bookmarks("", MOST_MARKS).unwrap_or_default();
        let mut at = area.min.x + 8.0;
        let middle = area.center().y;
        if marks.is_empty() {
            let hint = if self.worn.look.toolbar.bookmark { t("Press the star in the address bar to keep a page here.") } else { t("Pages you bookmark will appear here.") };
            let text = line(ui, hint, 12.5, look.quiet, area.width() - 20.0);
            ui.painter().galley(pos2(at + 4.0, middle - text.size().y / 2.0), text, look.quiet);
            return;
        }
        for mark in marks {
            let name = if mark.title.is_empty() { crate::address::short(&mark.url) } else { mark.title.clone() };
            self.fonts.for_text(ui.ctx(), &name);
            let text = line(ui, &name, 12.5, look.ink, 134.0);
            let place = Rect::from_min_size(pos2(at, middle - 13.0), vec2(text.size().x + 34.0, 26.0));
            if place.max.x > area.max.x - 6.0 {
                break;
            }
            let response = ui.interact(place, Id::new(("mark", &mark.url)), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(place, look.small_corners(), look.hover);
            }
            self.draw_mark_icon(ui, &mark.url, pos2(place.min.x + 14.0, middle));
            ui.painter().galley(pos2(place.min.x + 25.0, middle - text.size().y / 2.0), text, look.ink);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            ring(ui, &look, &response);
            let url = mark.url.clone();
            if response.middle_clicked() || response.clicked() && ui.input(|input| input.modifiers.ctrl) {
                self.actions.push(Action::OpenInNewTab(url.clone()));
            } else if response.clicked() {
                self.actions.push(Action::Open(url.clone()));
            }
            Popup::context_menu(&response).style(menu_look).show(|ui| {
                if ui.button(t("Open link in new tab")).clicked() {
                    self.actions.push(Action::OpenInNewTab(url.clone()));
                }
                if ui.button(t("Remove")).clicked() {
                    self.actions.push(Action::RemoveBookmark(url.clone()));
                }
            });
            response.on_hover_text(format!("{name}\n{}", mark.url));
            at = place.max.x + 2.0;
        }
    }

    fn draw_mark_icon(&self, ui: &Ui, url: &str, center: egui::Pos2) {
        let site = crate::address::site(url).unwrap_or_default();
        let name = format!("brand:{}", site.split('.').rev().nth(1).unwrap_or_default());
        let shown = self.tabs.iter().filter(|tab| tab.page == Page::Web && crate::address::site(&tab.url).as_ref() == Some(&site));
        if let Some(icon) = shown.filter_map(|tab| tab.icon.as_ref()).next() {
            let area = Rect::from_center_size(center, vec2(14.0, 14.0));
            Image::from_texture((icon.id(), area.size())).paint_at(ui, area);
        } else {
            let icon = if draw::has_brand(&name["brand:".len()..]) { &name } else { "globe" };
            draw::icon(ui.painter(), icon, center, 13.0, self.look.quiet);
        }
    }

    pub fn draw_menu(&mut self, menu: &Response) {
        let look = self.look;
        Popup::menu(menu).close_behavior(PopupCloseBehavior::CloseOnClickOutside).style(menu_look).show(|ui| {
            ui.set_width(MENU);
            low_menu(ui, MENU, 72.0, |ui| self.draw_menu_rows(ui));
            menu_rule(ui, &look);
            self.menu_item(ui, "settings", Command::Settings);
            self.menu_item(ui, "x", Command::Quit);
        });
    }

    fn draw_menu_rows(&mut self, ui: &mut Ui) {
        let look = self.look;
        self.menu_item(ui, "plus", Command::NewTab);
        self.menu_item(ui, "hat-glasses", Command::PrivateWindow);
        menu_rule(ui, &look);
        self.menu_item(ui, "star", Command::Bookmarks);
        self.menu_item(ui, "history", Command::History);
        self.menu_item(ui, "download", Command::Downloads);
        self.menu_item(ui, "archive-restore", Command::SavedTabs);
        self.menu_item(ui, "brush-cleaning", Command::CleanNow);
        self.menu_item(ui, "rotate-cw", Command::ReopenTab);
        menu_rule(ui, &look);
        self.draw_menu_zoom(ui);
        if !self.private {
            self.draw_menu_themes(ui);
        }
        menu_rule(ui, &look);
        self.menu_item(ui, "music", Command::Player);
        self.menu_item(ui, "picture-in-picture-2", Command::PopVideo);
        menu_rule(ui, &look);
        self.menu_item(ui, "layout-template", Command::Studio);
        self.menu_item(ui, "puzzle", Command::Extensions);
        self.menu_item(ui, "gauge", Command::Control);
        self.menu_item(ui, "brush-cleaning", Command::Cleaner);
        self.menu_item(ui, "bug", Command::Crashes);
        self.menu_item(ui, "command", Command::Commands);
        menu_rule(ui, &look);
        self.menu_item(ui, "search", Command::Find);
        self.menu_item(ui, "printer", Command::Print);
    }

    fn menu_item(&mut self, ui: &mut Ui, icon: &str, command: Command) {
        let enabled = match command {
            Command::ReopenTab => !self.closed.is_empty(),
            Command::Print | Command::PopVideo | Command::Find => self.tab().page == Page::Web,
            _ => true,
        };
        let name = if command == Command::Studio { "Builder and mods" } else { command.name() };
        if menu_row(ui, &self.look, icon, t(name), self.settings.shortcuts.label(command), enabled) {
            self.actions.push(Action::Run(command));
        }
    }

    fn draw_menu_zoom(&mut self, ui: &mut Ui) {
        let look = self.look;
        let web = self.tab().page == Page::Web;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let place = |back: f32| Rect::from_center_size(pos2(row.max.x - back, row.center().y), vec2(30.0, 28.0));
        let text = line(ui, t("Zoom"), 13.0, look.ink, row.width() - 200.0);
        ui.painter().galley(pos2(row.min.x + 34.0, row.center().y - text.size().y / 2.0), text, look.ink);
        let percent = line(ui, &format!("{:.0} %", self.tab().zoom * 100.0), 12.5, look.quiet, 60.0);
        ui.painter().galley(place(94.0).center() - percent.size() / 2.0, percent, look.quiet);
        for (back, icon, command, on) in [
            (136.0, "minus", Command::ZoomOut, web),
            (52.0, "plus", Command::ZoomIn, web),
            (18.0, "maximize", Command::Fullscreen, true),
        ] {
            if key_button(ui, &look, place(back), icon, on, t(command.name()), self.settings.shortcuts.label(command)).clicked() {
                self.actions.push(Action::Run(command));
                if command == Command::Fullscreen {
                    ui.close();
                }
            }
        }
    }

    fn draw_menu_themes(&mut self, ui: &mut Ui) {
        let look = self.look;
        let worn = self.worn.look.clone();
        let themes = Theme::ALL.iter().copied().filter(|theme| *theme != Theme::Custom);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        let step = (row.width() - 22.0) / themes.clone().count() as f32;
        for (at, theme) in themes.enumerate() {
            let center = pos2(row.min.x + 11.0 + step * (at as f32 + 0.5), row.center().y);
            let response = ui.interact(Rect::from_center_size(center, vec2(30.0, 30.0)), Id::new(("swatch", theme)), Sense::click());
            let own = Look::new(&LookSettings { theme, follow_system: false, ..worn.clone() }, false);
            let on = worn.theme == theme && !worn.follow_system;
            let half = (0..=16).map(|step| center + egui::Vec2::angled(std::f32::consts::PI * (step as f32 / 16.0 - 0.25)) * 11.0).collect();
            ui.painter().circle_filled(center, 12.0, own.base);
            ui.painter().add(Shape::convex_polygon(half, own.accent, Stroke::NONE));
            ui.painter().circle_stroke(center, 12.0, Stroke::new(1.0_f32, look.line));
            if on || response.hovered() {
                ui.painter().circle_stroke(center, 14.5, Stroke::new(2.0_f32, if on { look.accent } else { look.line }));
            }
            ring(ui, &look, &response);
            let name = t(theme.label());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, name));
            if response.on_hover_text(name).clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| {
                    browser.change_look(|look| {
                        look.theme = theme;
                        look.follow_system = false;
                    });
                })));
            }
        }
    }

    pub fn toggle_own(&mut self, page: Page) {
        self.actions.push(Action::Toggle(Aside::Own(page)));
    }
}

impl Browser {
    pub fn round_off(&mut self, ui: &Ui, area: Rect, radius: f32) {
        let whole = ui.ctx().content_rect();
        if self.round_off_picture(ui.painter(), whole, area, radius) {
            return;
        }
        let ground = |at: egui::Pos2| color(self.look.whole.ground([at.x - whole.min.x, at.y - whole.min.y], [whole.width(), whole.height()]));
        draw::round_off(ui.painter(), area, radius, ground);
    }
}

pub fn take_top(rest: &mut Rect, height: f32) -> Rect {
    let taken = Rect::from_min_size(rest.min, vec2(rest.width(), height));
    rest.min.y += height;
    taken
}

pub fn take_bottom(rest: &mut Rect, height: f32) -> Rect {
    rest.max.y -= height;
    Rect::from_min_size(pos2(rest.min.x, rest.max.y), vec2(rest.width(), height))
}

pub fn take_left(rest: &mut Rect, width: f32) -> Rect {
    let taken = Rect::from_min_size(rest.min, vec2(width, rest.height()));
    rest.min.x += width;
    taken
}

pub fn take_right(rest: &mut Rect, width: f32) -> Rect {
    rest.max.x -= width;
    Rect::from_min_size(pos2(rest.max.x, rest.min.y), vec2(width, rest.height()))
}
