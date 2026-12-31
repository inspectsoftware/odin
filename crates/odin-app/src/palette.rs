use egui::{
    Area, Button, FontId, Frame, Id, Key, Label, Margin, Modifiers as EguiModifiers, Order, Popup, Pos2, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, TextureHandle, Ui, UiBuilder, pos2, vec2,
};
use odin_keys::{Check, Combo, FIXED_KEYS, Group};
use odin_lang::{t, tf};
use servo::{Code, KeyboardEvent, Modifiers};

use crate::address;
use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::keys::{self, Command};
use crate::prefs::{PARTS, Part};
use crate::settings::Settings;
use crate::theme::Look;
use crate::view::{field, line, ring};

const FIELD: &str = "quick command";
const TOP: f32 = 70.0;
const WIDEST: f32 = 560.0;
const ROW: f32 = 33.0;
const PAGES: usize = 20;
const SETTING: f32 = 46.0;

#[derive(Default)]
pub struct State {
    open: Option<Palette>,
    recording: Option<Recording>,
    back_to: Option<Command>,
    search: String,
    sure: bool,
    spots: serde_json::Map<String, serde_json::Value>,
}

struct Palette {
    text: String,
    items: Vec<Item>,
    lasting: usize,
    found: Vec<usize>,
    at: usize,
    moved: bool,
    area: Rect,
    first_row: Pos2,
}

struct Item {
    text: String,
    also: String,
    note: String,
    sign: Sign,
    goal: Goal,
}

enum Sign {
    Icon(String),
    Picture(TextureHandle),
}

#[derive(Clone)]
enum Goal {
    Run(Command),
    Tab(u64),
    Workspace(u32),
    Part(Part),
    Open(String),
}

struct Recording {
    command: Command,
    held: String,
    why: Option<&'static str>,
    found: Option<(Combo, Command)>,
    row: Rect,
}

fn small_button(ui: &mut Ui, look: &Look, area: Rect, icon: &str, size: f32, name: &str, hint: &str) -> Response {
    let response = ui.interact(area, ui.id().with(name), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(area, look.small_corners(), look.hover);
    }
    draw::icon(ui.painter(), icon, area.center(), size, if response.hovered() { look.ink } else { look.quiet });
    ring(ui, look, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    response.on_hover_text(hint)
}

fn button_at(ui: &mut Ui, area: Rect, button: Button) -> Response {
    let layout = egui::Layout::centered_and_justified(egui::Direction::TopDown);
    ui.new_child(UiBuilder::new().max_rect(area).layout(layout)).add(button)
}

impl Browser {
    pub fn run_palette(&mut self, command: Command) -> bool {
        if command != Command::Commands {
            return false;
        }
        if self.features.palette.open.is_some() {
            self.close_palette();
        } else if self.control.is_none() {
            self.open_palette();
        }
        true
    }

    fn open_palette(&mut self) {
        self.features.palette.recording = None;
        if let Some(egui) = &self.egui {
            Popup::close_all(&egui.egui_ctx);
        }
        let icon = |name: &str| Sign::Icon(name.to_owned());
        let shortcuts = &self.settings.shortcuts;
        let mut items: Vec<Item> = Command::ALL
            .iter()
            .filter(|command| !matches!(command, Command::Commands | Command::NewWindow))
            .map(|command| Item {
                text: t(command.name()).to_owned(),
                also: command.name().to_owned(),
                note: shortcuts.label(*command).unwrap_or_default(),
                sign: icon("command"),
                goal: Goal::Run(*command),
            })
            .collect();
        let here = self.workspaces.current();
        let mut tabs: Vec<_> = self.tabs.iter().filter(|tab| !tab.is_aside()).collect();
        tabs.sort_by_key(|tab| tab.workspace != here);
        items.extend(tabs.into_iter().map(|tab| {
            let elsewhere = self.workspaces.list().iter().find(|space| space.id == tab.workspace && space.id != here);
            Item {
                text: tab.name(),
                also: tab.address().to_owned(),
                note: elsewhere.map_or(t("Switch to tab"), |space| space.shown(t)).to_owned(),
                sign: tab.icon.clone().map_or_else(|| icon("app-window"), Sign::Picture),
                goal: Goal::Tab(tab.id),
            }
        }));
        items.extend(self.workspaces.list().iter().filter(|space| space.id != here).map(|space| Item {
            text: space.shown(t).to_owned(),
            also: format!("Workspace {}", t("Workspace")),
            note: t("Workspace").to_owned(),
            sign: icon(&space.icon),
            goal: Goal::Workspace(space.id),
        }));
        items.extend(PARTS.iter().map(|(part, name, sign)| Item {
            text: t(name).to_owned(),
            also: format!("{name} Settings {}", t("Settings")),
            note: t("Settings").to_owned(),
            sign: icon(sign),
            goal: Goal::Part(*part),
        }));
        self.features.palette.open = Some(Palette {
            text: String::new(),
            lasting: items.len(),
            found: (0..items.len()).collect(),
            items,
            at: 0,
            moved: true,
            area: Rect::NOTHING,
            first_row: Pos2::ZERO,
        });
        self.type_into(Id::new(FIELD));
    }

    fn close_palette(&mut self) {
        if self.features.palette.open.take().is_some() {
            self.return_to_page();
            self.window.request_redraw();
        }
    }

    fn look_up(&self, palette: &mut Palette) {
        palette.items.truncate(palette.lasting);
        let pages = self.suggest(&palette.text, PAGES);
        palette.items.extend(pages.into_iter().filter(|page| !self.tabs.iter().any(|tab| !tab.is_aside() && tab.address() == page.url)).map(|page| {
            let short = address::short(&page.url);
            Item {
                text: if page.title.is_empty() { short.clone() } else { page.title },
                also: page.url.clone(),
                note: short,
                sign: Sign::Icon(if page.bookmarked { "star:full" } else { "history" }.to_owned()),
                goal: Goal::Open(page.url),
            }
        }));
        palette.found = odin_keys::search(&palette.text, &palette.items, |item| (&item.text, &item.also));
        let missed: Vec<usize> = (palette.lasting..palette.items.len()).filter(|index| !palette.found.contains(index)).collect();
        palette.found.extend(missed);
        palette.at = 0;
        palette.moved = true;
    }

    fn reach(&mut self, goal: Goal, apart: bool) {
        self.close_palette();
        match goal {
            Goal::Run(command) => self.run(command),
            Goal::Tab(id) => {
                if let Some(index) = self.place(id) {
                    self.select(index);
                }
            }
            Goal::Workspace(id) => self.go_to_workspace(id),
            Goal::Part(part) => self.show_settings(part),
            Goal::Open(url) => self.act(if apart { Action::OpenInNewTab(url) } else { Action::Open(url) }),
        }
    }

    fn records(&self) -> bool {
        self.features.palette.recording.is_some() && self.tab().page == Page::Settings && self.settings_part == Part::Keys
    }

    pub fn palette_shown(&self) -> bool {
        self.features.palette.open.is_some()
    }

    pub fn palette_takes_keys(&self) -> bool {
        self.palette_shown() || self.records()
    }

    pub fn palette_key(&mut self, code: Code, event: &KeyboardEvent, pressed: bool) -> bool {
        if self.records() {
            return if pressed { self.record_key(code, event) } else { self.release_key(code) };
        }
        if self.features.palette.open.is_none() || !pressed {
            return false;
        }
        if code == Code::Escape {
            self.close_palette();
            return true;
        }
        let Some(action) = keys::action(&self.settings.shortcuts, keys::meaning(code, &event.event.key), self.held) else {
            return false;
        };
        if !event.event.repeat {
            self.close_palette();
            if action != keys::Action::Run(Command::Commands) {
                self.run_key(action);
            }
        }
        true
    }

    fn record_key(&mut self, code: Code, event: &KeyboardEvent) -> bool {
        let Some(recording) = &mut self.features.palette.recording else {
            return false;
        };
        if recording.found.is_some() && code != Code::Escape || code == Code::F4 && self.held == Modifiers::ALT {
            return false;
        }
        if event.event.repeat {
            return true;
        }
        self.window.request_redraw();
        let command = recording.command;
        let name = keys::name(keys::meaning(code, &event.event.key));
        match self.settings.shortcuts.check(command, &keys::press(&name, self.held)) {
            Check::Cancelled => self.stop_recording(true),
            Check::Waiting(held) => {
                recording.held = held;
                recording.why = None;
            }
            Check::Refused { combo, why } => {
                recording.held = combo.map(Combo::pretty).unwrap_or_default();
                recording.why = Some(why);
            }
            Check::Taken { combo, owner } => {
                recording.why = None;
                recording.found = Some((combo, owner));
            }
            Check::Free(combo) => {
                let mut settings = self.settings.clone();
                settings.shortcuts.add(command, combo);
                self.stop_recording(true);
                self.act(Action::Change(settings));
            }
        }
        true
    }

    fn release_key(&mut self, code: Code) -> bool {
        let released = match code {
            Code::ControlLeft | Code::ControlRight => Modifiers::CONTROL,
            Code::AltLeft | Code::AltRight => Modifiers::ALT,
            Code::ShiftLeft | Code::ShiftRight => Modifiers::SHIFT,
            _ => return false,
        };
        if let Some(recording) = &mut self.features.palette.recording
            && recording.found.is_none()
            && recording.why.is_none()
            && (self.held - released).is_empty()
        {
            recording.held.clear();
            self.window.request_redraw();
        }
        false
    }

    pub fn stop_recording(&mut self, stay: bool) {
        if let Some(recording) = self.features.palette.recording.take() {
            self.features.palette.back_to = stay.then_some(recording.command);
            self.window.request_redraw();
        }
    }

    pub fn draw_palette(&mut self, ui: &mut Ui) {
        if let Some(recording) = &self.features.palette.recording {
            let row = recording.row;
            let elsewhere = ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !row.contains(at)));
            if elsewhere || !self.records() {
                self.stop_recording(false);
            }
        }
        let Some(mut palette) = self.features.palette.open.take() else {
            return;
        };
        let field = Id::new(FIELD);
        if !ui.memory(|memory| memory.has_focus(field)) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        let look = self.look;
        let whole = ui.ctx().content_rect();
        let width = WIDEST.min(whole.width() - 32.0);
        let (mut enter, mut apart) = (false, false);
        ui.input_mut(|input| {
            apart = input.consume_key(EguiModifiers::ALT, Key::Enter);
            enter = apart || input.consume_key(EguiModifiers::NONE, Key::Enter);
            let count = palette.found.len();
            for (key, by) in [(Key::ArrowDown, 1), (Key::ArrowUp, count.saturating_sub(1))] {
                if input.consume_key(EguiModifiers::NONE, key) && count > 0 {
                    palette.at = (palette.at + by) % count;
                    palette.moved = true;
                }
            }
        });
        self.fonts.for_text(ui.ctx(), &palette.text);
        let mut chosen = None;
        let id = Id::new("quick commands");
        let place = pos2(whole.center().x - width / 2.0, whole.min.y + TOP);
        let shown = Area::new(id).order(Order::Foreground).fixed_pos(place).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).fill(look.surface).inner_margin(10).show(ui, |ui| {
                ui.set_width(width - 22.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let frame = Frame::new()
                    .fill(look.raised)
                    .stroke(Stroke::new(2.0_f32, look.accent))
                    .corner_radius(look.small_corners())
                    .inner_margin(Margin::symmetric(10, 7));
                frame.show(ui, |ui| {
                    let edit = TextEdit::singleline(&mut palette.text)
                        .id(field)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .font(FontId::proportional(14.0))
                        .desired_width(f32::INFINITY)
                        .lock_focus(true)
                        .hint_text(t("What do you want to do?"));
                    let response = ui.add(edit);
                    if !response.has_focus() {
                        response.request_focus();
                    }
                    if response.changed() {
                        self.look_up(&mut palette);
                    }
                });
                if enter {
                    chosen = palette.found.get(palette.at).copied();
                }
                ui.add_space(8.0);
                if palette.found.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(t("Nothing found.")).color(look.quiet));
                    });
                    return;
                }
                let most = 420.0_f32.min(whole.height() * 0.6);
                ScrollArea::vertical().max_height(most).show(ui, |ui| {
                    for (slot, index) in palette.found.iter().enumerate() {
                        let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::CLICK);
                        let on = slot == palette.at;
                        if on && palette.moved {
                            ui.scroll_to_rect(row, None);
                        }
                        if slot == 0 {
                            palette.first_row = row.center();
                        }
                        if !ui.is_rect_visible(row) {
                            continue;
                        }
                        let item = &palette.items[*index];
                        self.fonts.for_text(ui.ctx(), &item.text);
                        if on || response.hovered() {
                            ui.painter().rect_filled(row, look.small_corners(), look.hover);
                        }
                        let sign = pos2(row.min.x + 18.0, row.center().y);
                        match &item.sign {
                            Sign::Icon(name) => {
                                let color = if name.ends_with(":full") { look.accent } else { look.quiet };
                                draw::icon(ui.painter(), name, sign, 16.0, color);
                            }
                            Sign::Picture(picture) => {
                                let area = Rect::from_center_size(sign, vec2(16.0, 16.0));
                                egui::Image::from_texture((picture.id(), area.size())).paint_at(ui, area);
                            }
                        }
                        let note = line(ui, &item.note, 12.0, look.quiet, row.width() * 0.4);
                        let end = row.max.x - 10.0 - note.size().x;
                        ui.painter().galley(pos2(end, row.center().y - note.size().y / 2.0), note, look.quiet);
                        let text = line(ui, &item.text, 13.5, look.ink, end - 12.0 - (row.min.x + 37.0));
                        ui.painter().galley(pos2(row.min.x + 37.0, row.center().y - text.size().y / 2.0), text, look.ink);
                        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &item.text));
                        if response.clicked() || response.middle_clicked() {
                            apart = response.middle_clicked() || ui.input(|input| input.modifiers.ctrl);
                            chosen = Some(*index);
                        }
                    }
                    palette.moved = false;
                });
            });
        });
        palette.area = shown.response.rect;
        let area = palette.area;
        let outside = ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !area.contains(at)));
        let goal = chosen.map(|index| palette.items[index].goal.clone());
        self.features.palette.open = Some(palette);
        if let Some(goal) = goal {
            self.actions.push(Action::Do(Box::new(move |browser| browser.reach(goal, apart))));
        } else if outside {
            self.actions.push(Action::Do(Box::new(|browser| {
                browser.features.palette.open = None;
            })));
        }
    }

    pub fn draw_key_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        self.features.palette.spots.clear();
        ui.add(Label::new(RichText::new(t("Keys work in every keyboard layout. One key runs one command.")).color(look.quiet)).wrap());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let sure = self.features.palette.sure;
            let text = RichText::new(if sure { t("Click again") } else { t("Reset all") }).color(if sure { look.danger } else { look.ink });
            let button = Button::new(text).min_size(vec2(0.0, 38.0));
            let room = line(ui, t("Reset all"), 14.0, look.ink, 400.0).size().x.max(line(ui, t("Click again"), 14.0, look.ink, 400.0).size().x) + 26.0;
            let searched = field(&look).show(ui, |ui| {
                self.fonts.for_text(ui.ctx(), &self.features.palette.search);
                let hint = t("Search for a command or a key");
                let width = (ui.available_width() - room - 10.0).max(80.0);
                ui.add(TextEdit::singleline(&mut self.features.palette.search).frame(Frame::NONE).desired_width(width).hint_text(hint));
            });
            self.key_spot("search", searched.response.rect);
            let reset = ui.add_enabled(settings.shortcuts.is_any_changed(), button);
            self.key_spot("reset all", reset.rect);
            let left = reset.lost_focus() || ui.input(|input| input.pointer.any_pressed()) && !reset.hovered();
            if reset.clicked() {
                self.features.palette.sure = !sure;
                if sure {
                    settings.shortcuts.reset_all();
                }
            } else if left {
                self.features.palette.sure = false;
            }
        });

        let found = settings.shortcuts.filter(&self.features.palette.search, |name| t(name).to_owned());
        for group in Group::ALL {
            let own: Vec<Command> = found.iter().copied().filter(|command| command.group() == group).collect();
            if !own.is_empty() {
                crate::view::section(ui, t(group.name()));
            }
            for command in own {
                ui.push_id(command.id(), |ui| self.draw_key_row(ui, settings, command));
            }
        }
        if found.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new(t("No command matches your search.")).color(look.quiet));
        }

        crate::view::section(ui, t("Keys that do not change"));
        for (text, keys) in FIXED_KEYS {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            let keys = line(ui, keys, 13.0, look.quiet, row.width() / 2.0);
            let text = line(ui, t(text), 13.5, look.ink, row.width() - keys.size().x - 16.0);
            ui.painter().galley(pos2(row.min.x, row.center().y - text.size().y / 2.0), text, look.ink);
            ui.painter().galley(pos2(row.max.x - keys.size().x, row.center().y - keys.size().y / 2.0), keys, look.quiet);
            ui.painter().hline(row.x_range(), row.max.y, Stroke::new(1.0_f32, look.line));
        }
        ui.add_space(6.0);
        let never = t("Alt+Tab, Ctrl+Alt+Del and everything with the Windows key never reach Odin. Ctrl with A, C, V, X, Y or Z is kept for editing text.");
        ui.add(Label::new(RichText::new(never).color(look.quiet)).wrap());
    }

    fn key_spot(&mut self, name: &str, area: Rect) {
        if self.test {
            self.features.palette.spots.insert(name.to_owned(), serde_json::json!([area.center().x, area.center().y]));
        }
    }

    fn draw_key_row(&mut self, ui: &mut Ui, settings: &mut Settings, command: Command) {
        let look = self.look;
        let title = t(command.name());
        let keys = settings.shortcuts.keys_of(command);
        let recording = self.features.palette.recording.as_ref().filter(|recording| recording.command == command);
        let mine = recording.is_some();
        let (held, why, taken) = recording.map_or((String::new(), None, None), |recording| (recording.held.clone(), recording.why, recording.found));
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), SETTING), Sense::hover());
        let mut whole = row;
        let middle = row.center().y;
        let mut end = row.max.x;
        let mut next = |width: f32| {
            let place = Rect::from_min_max(pos2(end - width, middle - 15.0), pos2(end, middle + 15.0));
            end -= width + 6.0;
            place
        };

        if let Some((combo, _)) = taken {
            let text = |ui: &Ui, text: &str| line(ui, text, 14.0, look.ink, 260.0).size().x + 28.0;
            let (cancel, take) = (next(text(ui, t("Cancel"))), next(text(ui, t("Use it here"))));
            let response = button_at(ui, take, Button::new(RichText::new(t("Use it here")).color(look.on_accent)).fill(look.accent));
            if ui.memory(|memory| memory.focused().is_none()) {
                response.request_focus();
            }
            if response.has_focus() {
                ui.painter().rect_stroke(take.expand(2.0), look.small_corners(), Stroke::new(1.5_f32, look.ink), StrokeKind::Outside);
            }
            self.key_spot("take", take);
            if response.clicked() {
                settings.shortcuts.add(command, combo);
                self.stop_recording(true);
            }
            if button_at(ui, cancel, Button::new(t("Cancel"))).clicked() {
                self.stop_recording(true);
            }
        } else {
            let id = ui.id().with("add");
            if mine {
                let text = match (held.is_empty(), why) {
                    (true, _) => t("Press the keys, Esc cancels").to_owned(),
                    (false, Some(_)) => held,
                    (false, None) => format!("{held}+…"),
                };
                let text = line(ui, &text, 13.5, look.ink, row.width() * 0.6);
                let place = next(text.size().x + 28.0);
                let response = ui.interact(place, id, Sense::click());
                ui.painter().rect(place, look.small_corners(), look.raised, Stroke::new(2.0_f32, look.accent), StrokeKind::Inside);
                ui.painter().galley(place.center() - text.size() / 2.0, text, look.ink);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Press the keys, Esc cancels")));
                if response.clicked() {
                    self.stop_recording(true);
                }
            } else {
                let place = next(30.0);
                let name = tf("Add a key for {name}", &[("name", title)]);
                let response = small_button(ui, &look, place, "plus", 16.0, &name, t("Add a key"));
                self.key_spot(&format!("add {}", command.id()), place);
                if self.features.palette.back_to == Some(command) {
                    self.features.palette.back_to = None;
                    response.request_focus();
                }
                if response.clicked() {
                    self.features.palette.recording = Some(Recording { command, held: String::new(), why: None, found: None, row });
                }
                if settings.shortcuts.is_changed(command) {
                    let losers: Vec<String> =
                        settings.shortcuts.losers_of_reset(command).into_iter().map(|other| tf("“{name}”", &[("name", t(other.name()))])).collect();
                    let hint = match losers.is_empty() {
                        true => t("Usual keys").to_owned(),
                        false => tf("Usual keys, taken back from {names}", &[("names", &losers.join(", "))]),
                    };
                    let place = next(30.0);
                    self.key_spot(&format!("reset {}", command.id()), place);
                    if small_button(ui, &look, place, "undo-2", 16.0, &format!("{title}: {hint}"), &hint).clicked() {
                        settings.shortcuts.reset(command);
                    }
                }
            }
            for combo in keys.iter().rev() {
                let label = combo.pretty();
                let text = line(ui, &label, 13.0, look.ink, 200.0);
                let chip = next(text.size().x + 40.0).shrink2(vec2(0.0, 1.0));
                ui.painter().rect_filled(chip, look.small_corners(), look.raised);
                ui.painter().galley(pos2(chip.min.x + 10.0, middle - text.size().y / 2.0), text, look.ink);
                let cross = Rect::from_center_size(pos2(chip.max.x - 14.0, middle), vec2(24.0, 24.0));
                let name = tf("Remove {key} from {name}", &[("key", &label), ("name", title)]);
                self.key_spot(&format!("remove {} {combo}", command.id()), cross);
                if small_button(ui, &look, cross, "x", 13.0, &name, &name).clicked() {
                    settings.shortcuts.remove(command, *combo);
                }
            }
        }

        let text = line(ui, title, 14.0, look.ink, end - row.min.x - 8.0);
        ui.painter().galley(pos2(row.min.x, middle - text.size().y / 2.0), text, look.ink);
        let message = match (taken, why) {
            (Some((combo, owner)), _) => {
                let words = tf("{key} belongs to “{name}”. That command will lose it.", &[("key", &combo.pretty()), ("name", t(owner.name()))]);
                Some((words, look.quiet))
            }
            (None, Some(why)) => Some((t(why).to_owned(), look.danger)),
            _ => None,
        };
        if let Some((message, color)) = message {
            let said = ui.add(Label::new(RichText::new(message).size(12.0).color(color)).wrap());
            whole = whole.union(said.rect.expand2(vec2(0.0, 6.0)));
        }
        ui.painter().hline(row.x_range(), whole.max.y, Stroke::new(1.0_f32, look.line));
        if let Some(recording) = self.features.palette.recording.as_mut().filter(|recording| recording.command == command) {
            recording.row = whole;
        }
    }

    pub fn palette_facts(&self) -> serde_json::Value {
        let state = &self.features.palette;
        serde_json::json!({
            "open": state.open.as_ref().map(|palette| serde_json::json!({
                "text": palette.text,
                "count": palette.found.len(),
                "at": palette.at,
                "found": palette.found.iter().take(12).map(|index| &palette.items[*index].text).collect::<Vec<_>>(),
                "notes": palette.found.iter().take(12).map(|index| &palette.items[*index].note).collect::<Vec<_>>(),
                "area": [palette.area.min.x, palette.area.min.y, palette.area.max.x, palette.area.max.y],
                "first_row": [palette.first_row.x, palette.first_row.y],
            })),
            "recording": state.recording.as_ref().filter(|_| self.records()).map(|recording| serde_json::json!({
                "command": recording.command.id(),
                "held": recording.held,
                "why": recording.why,
                "owner": recording.found.map(|(_, owner)| owner.id()),
            })),
            "keys": self.settings.shortcuts,
            "sure": state.sure,
            "spots": state.spots,
        })
    }
}
