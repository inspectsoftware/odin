use egui::{Image, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2};
use odin_lang::t;
use odin_mods::SideItem;

use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::keys::Command;
use crate::panels::Aside;
use crate::view::{ring, with_keys};

pub const WIDTH: f32 = 50.0;
const GAP: f32 = 3.0;

impl Browser {
    pub fn draw_sidebar(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        let mark = Rect::from_min_size(pos2(area.min.x + 7.0, area.min.y + 6.0), vec2(36.0, 36.0));
        let menu = ui.interact(mark, ui.id().with("odin menu"), Sense::click());
        if menu.hovered() {
            ui.painter().rect_filled(mark, look.small_corners(), look.hover);
        }
        if let Some((small, _)) = &self.marks {
            let place = Rect::from_center_size(mark.center(), vec2(22.0, 22.0));
            Image::from_texture((small.id(), place.size())).tint(look.accent).paint_at(ui, place);
        }
        menu.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Menu")));
        ring(ui, &look, &menu);
        self.draw_menu(&menu);

        let order: Vec<SideItem> = self.worn.look.sidebar_order.iter().copied().filter(|item| self.worn.look.shows_side_item(*item)).collect();
        let split = order.iter().position(|item| *item == SideItem::Space).unwrap_or(order.len());
        let (upper, lower) = order.split_at(split);
        let lower = lower.strip_prefix(&[SideItem::Space]).unwrap_or(lower);
        let step = look.shape.side_button_height + GAP;
        let height = |item: &SideItem| match item {
            SideItem::Workspaces => (self.workspaces.list().len() + 1) as f32 * step + 10.0,
            SideItem::Panels => (self.settings.panels.len() + 1) as f32 * step,
            SideItem::Space => 0.0,
            _ => step,
        };
        let below: f32 = lower.iter().map(height).sum();
        let bottom = area.max.y - 8.0;
        let border = (bottom - below).max(mark.max.y + 6.0);
        let above: f32 = upper.iter().map(height).sum();
        let gap = if mark.max.y + 6.0 + above > border { 11.0 } else { 4.0 };
        if gap > 4.0 && !lower.is_empty() {
            ui.painter().hline(area.min.x + 15.0..=area.min.x + 35.0, border - 5.0, egui::Stroke::new(1.0_f32, look.line));
        }
        for (part, items) in [
            (Rect::from_min_max(pos2(area.min.x, mark.max.y + 6.0), pos2(area.max.x, border - gap)), upper),
            (Rect::from_min_max(pos2(area.min.x, border), pos2(area.max.x, bottom + 2.0)), lower),
        ] {
            if part.height() < 10.0 || items.is_empty() {
                continue;
            }
            ui.scope_builder(UiBuilder::new().max_rect(part).id_salt(("side", part.min.y > mark.max.y + 10.0)), |ui| {
                ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, GAP);
                    ui.set_width(part.width());
                    ui.horizontal_top(|ui| {
                        ui.add_space(7.0);
                        ui.vertical(|ui| {
                            for item in items {
                                self.draw_side_item(ui, *item);
                            }
                        });
                    });
                });
            });
        }
    }

    fn draw_side_item(&mut self, ui: &mut Ui, item: SideItem) {
        let look = self.look;
        let (icon, page) = match item {
            SideItem::Space => return,
            SideItem::Workspaces => {
                self.draw_workspace_buttons(ui);
                let (rule, _) = ui.allocate_exact_size(vec2(36.0, 7.0), Sense::hover());
                ui.painter().hline(rule.center().x - 10.0..=rule.center().x + 10.0, rule.center().y, egui::Stroke::new(1.0_f32, look.line));
                return;
            }
            SideItem::Panels => {
                self.draw_panel_buttons(ui);
                return;
            }
            SideItem::Player => ("music", Page::Player),
            SideItem::Bookmarks => ("bookmark", Page::Bookmarks),
            SideItem::History => ("history", Page::History),
            SideItem::Downloads => ("download", Page::Downloads),
            SideItem::Control => ("gauge", Page::Control),
            SideItem::Cleaner => ("brush-cleaning", Page::Cleaner),
            SideItem::Settings => ("settings", Page::Settings),
        };
        let open = self.aside == Some(Aside::Own(page)) || page == Page::Settings && self.tab().page == page;
        let (place, response) = ui.allocate_exact_size(vec2(36.0, look.shape.side_button_height), Sense::click());
        if open || response.hovered() {
            ui.painter().rect_filled(place, look.small_corners(), if open { look.tint } else { look.hover });
        }
        draw::icon(ui.painter(), icon, place.center(), 17.0, if open { look.accent } else { look.quiet });
        let name = t(page.name());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        if response.clicked() {
            self.actions.push(if page == Page::Settings { Action::Run(Command::Settings) } else { Action::Toggle(Aside::Own(page)) });
        }
        ring(ui, &look, &response);
        let keys = if page == Page::Settings { self.settings.shortcuts.label(Command::Settings) } else { None };
        response.on_hover_text(with_keys(name, keys));
    }
}
