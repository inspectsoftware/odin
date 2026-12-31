use egui::{Button, FontId, Id, Label, Modal, Popup, RichText, Sense, Ui, vec2};
use odin_keep::Tab as _;
use odin_lang::{n, t, tf};
use odin_mods::LookSettings;

use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::fonts;
use crate::keys::Command;
use crate::panels::PanelEditor;
use crate::view::{dialog, field, low_menu, main_button, menu_look, menu_rule, ring};

const ICONS: [&str; 24] = [
    "house", "briefcase", "graduation-cap", "gamepad-2", "code", "music", "film", "book-open", "shopping-bag", "plane", "heart", "coffee", "brush",
    "camera", "rocket", "flame", "leaf", "star", "bug", "terminal", "globe", "map-pin", "folder", "user",
];

#[derive(Default)]
pub struct Spaces {
    pub panel: Option<PanelEditor>,
    pub editor: Option<SpaceEditor>,
    pub strip: f32,
    pub strip_shown: Option<(u64, bool)>,
    pub typed: String,
    closing: Option<Closing>,
}

struct Closing {
    list: Vec<u64>,
    texts: u64,
    tell: bool,
}

pub struct SpaceEditor {
    pub id: Option<u32>,
    pub name: String,
    pub icon: String,
}

impl Browser {
    pub fn change_look(&mut self, change: impl FnOnce(&mut LookSettings)) {
        let mut look = self.worn.look.clone();
        change(&mut look);
        let mut settings = self.settings.clone();
        settings.appearance.change(&self.shelf.switched_on(&self.settings.appearance.own.mods), look);
        self.act(Action::Change(settings));
    }

    pub fn go_to_workspace(&mut self, id: u32) {
        if let Some(next) = self.workspaces.select(id, &self.tabs) {
            self.follow(next);
            self.save_session();
        }
    }

    pub fn own_tabs(&self) -> Vec<usize> {
        let here = self.workspaces.current();
        (0..self.tabs.len()).filter(|index| self.tabs[*index].workspace == here).collect()
    }

    fn reorder(&mut self, change: impl FnOnce(&mut [crate::browser::Tab])) {
        let active = self.tab().id;
        change(&mut self.tabs);
        self.active = self.place(active).unwrap_or(0);
        self.save_session();
        self.window.request_redraw();
    }

    fn new_tab_beside(&mut self, index: usize) {
        let tab = self.blank(Page::Start);
        let place = self.put_beside(index, tab, false);
        self.select(place);
        self.edit_address();
        self.save_session();
    }

    pub fn duplicate(&mut self, index: usize) {
        let mut saved = self.tabs[index].saved();
        saved.pinned = false;
        let start = self.tabs[index].page == Page::Start;
        let mut tab = self.from_saved(saved);
        if start {
            tab.page = Page::Start;
        }
        tab.zoom = self.tabs[index].zoom;
        let place = self.place_beside(index);
        self.tabs.insert(place, tab);
        self.active += usize::from(self.active >= place);
        self.select(place);
        self.save_session();
    }

    pub fn pin(&mut self, id: u64) {
        self.reorder(|tabs| odin_keep::toggle_pin(tabs, id));
    }

    pub fn mute(&mut self, index: usize, muted: bool) {
        self.set_muted(index, muted);
        self.save_session();
    }

    fn set_muted(&mut self, index: usize, muted: bool) {
        self.tabs[index].muted = muted;
        if let Some(view) = &self.tabs[index].view {
            view.mute(muted);
        }
        self.window.request_redraw();
    }

    pub fn mute_all(&mut self, muted: bool, except: Option<u64>) {
        for index in 0..self.tabs.len() {
            if Some(self.tabs[index].id) != except && !self.tabs[index].is_aside() {
                self.set_muted(index, muted);
            }
        }
        self.save_session();
    }

    pub fn close_list(&mut self, list: Vec<u64>) {
        for id in list {
            if let Some(index) = self.place(id) {
                self.close(index);
            }
        }
    }

    pub fn close_asking(&mut self, list: Vec<u64>, tell: bool) {
        let texts = list.iter().filter(|id| self.holds_text(**id)).count() as u64;
        if texts > 0 {
            self.spaces.closing = Some(Closing { list, texts, tell });
            self.focus_page(false);
            self.window.request_redraw();
        } else {
            self.close_told(list, tell);
        }
    }

    fn close_told(&mut self, list: Vec<u64>, tell: bool) {
        let count = list.len() as u64;
        self.close_list(list);
        if tell {
            self.tell_user(if count == 0 { t("No duplicate tabs").to_owned() } else { n(count, "1 tab closed", "{n} tabs closed") });
        }
    }

    pub fn draw_close_question(&mut self, ui: &mut Ui) {
        let Some(closing) = self.spaces.closing.take() else {
            return;
        };
        let look = self.look;
        let shown = Modal::new(Id::new("close-question")).frame(dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(360.0);
            let title = n(closing.texts, "1 tab holds text you typed", "{n} tabs hold text you typed");
            ui.add(Label::new(RichText::new(title).font(FontId::new(17.0, fonts::strong()))).wrap());
            ui.add_space(6.0);
            ui.add(Label::new(RichText::new(t("If you close the tabs, the text may be lost.")).size(12.5).color(look.quiet)).wrap());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let sure = ui.add(Button::new(RichText::new(t("Close")).color(look.danger)).min_size(vec2(0.0, 30.0)));
                self.spot("close-typed".to_owned(), sure.rect.center());
                let no = ui.add(Button::new(t("Cancel")).min_size(vec2(0.0, 30.0)));
                self.spot("keep-typed".to_owned(), no.rect.center());
                if no.clicked() {
                    ui.close();
                }
                sure.clicked()
            })
            .inner
        });
        if shown.inner {
            self.actions.push(Action::Do(Box::new(move |browser| browser.close_told(closing.list, closing.tell))));
        } else if shown.should_close() {
            self.return_to_page();
        } else {
            self.spaces.closing = Some(closing);
        }
    }

    pub fn can_sleep(&self, index: usize) -> bool {
        let tab = &self.tabs[index];
        tab.page == Page::Web && tab.view.is_some() && !self.is_shown(index)
    }

    pub fn put_to_sleep(&mut self, index: usize) -> bool {
        if !self.can_sleep(index) {
            return false;
        }
        self.tabs[index].url = self.tabs[index].saved().url;
        self.forget_view(index);
        self.window.request_redraw();
        true
    }

    pub fn move_to_workspace(&mut self, id: u64, to: u32) {
        let active = self.tab().id;
        let next = self.workspaces.move_tab(&mut self.tabs, id, to, active);
        self.active = self.place(active).unwrap_or(0);
        if let Some(next) = next {
            self.follow(next);
        }
        self.save_session();
        self.window.request_redraw();
    }

    pub fn reload_all(&mut self) {
        for index in 0..self.tabs.len() {
            if !self.tabs[index].is_aside()
                && let Some(view) = self.view_of(index)
            {
                view.reload(false);
            }
        }
    }

    pub fn run_tab_command(&mut self, command: Command) -> bool {
        let id = self.tab().id;
        match command {
            Command::DuplicateTab => self.duplicate(self.active),
            Command::PinTab => self.pin(id),
            Command::MuteTab => self.mute(self.active, !self.tab().muted),
            Command::MuteOthers => self.mute_all(true, Some(id)),
            Command::CloseOthers => self.close_asking(odin_keep::others(&self.tabs, id), false),
            Command::ReloadAll => self.reload_all(),
            Command::SleepOthers => self.sleep_others(self.tab().id),
            Command::CloseDuplicates => {
                let list = odin_keep::duplicates(&self.tabs, self.workspaces.current(), id);
                self.close_asking(list, true);
            }
            Command::SortTabs => self.reorder(|tabs| odin_keep::sort_by_site(tabs)),
            Command::NextWorkspace | Command::PreviousWorkspace => {
                let by = if command == Command::NextWorkspace { 1 } else { -1 };
                if let Some(next) = self.workspaces.step(by, &self.tabs) {
                    self.follow(next);
                    self.save_session();
                }
            }
            Command::Sidebar => self.change_look(|look| look.sidebar_visible = !look.sidebar_visible),
            Command::BookmarksBar => self.change_look(|look| look.bookmarks_bar = !look.bookmarks_bar),
            Command::ModOff => self.turn_mods_off(),
            _ => return false,
        }
        true
    }

    pub fn draw_workspace_buttons(&mut self, ui: &mut Ui) {
        let look = self.look;
        let list = self.workspaces.list().to_vec();
        for (index, workspace) in list.iter().enumerate() {
            let on = workspace.id == self.workspaces.current();
            let (place, response) = ui.allocate_exact_size(vec2(36.0, look.shape.side_button_height), Sense::click());
            if on || response.hovered() {
                ui.painter().rect_filled(place, look.small_corners(), if on { look.surface } else { look.hover });
            }
            draw::icon(ui.painter(), &workspace.icon, place.center(), 17.0, if on { look.accent } else { look.quiet });
            let name = workspace.shown(t).to_owned();
            self.fonts.for_text(ui.ctx(), &name);
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, &name));
            let id = workspace.id;
            if response.clicked() {
                self.actions.push(Action::Do(Box::new(move |browser| browser.go_to_workspace(id))));
            }
            if response.secondary_clicked() {
                self.spaces.editor = Some(SpaceEditor { id: Some(id), name: name.clone(), icon: workspace.icon.clone() });
            }
            ring(ui, &look, &response);
            response.on_hover_text(if index < 9 { format!("{name} (Alt+{})", index + 1) } else { name });
        }
        let (place, response) = ui.allocate_exact_size(vec2(36.0, look.shape.side_button_height), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(place, look.small_corners(), look.hover);
        }
        draw::icon(ui.painter(), "plus", place.center(), 16.0, look.quiet.gamma_multiply(0.7));
        let hint = t("Add a workspace");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
        if response.clicked() {
            let icon = ICONS[(self.workspaces.list().len()) % ICONS.len()].to_owned();
            self.spaces.editor = Some(SpaceEditor { id: None, name: String::new(), icon });
        }
        ring(ui, &look, &response);
        response.on_hover_text(hint);
    }

    pub fn draw_space_editor(&mut self, ui: &mut Ui) {
        let Some(mut editor) = self.spaces.editor.take() else {
            return;
        };
        let look = self.look;
        let title = if editor.id.is_some() { t("Edit workspace") } else { t("New workspace") };
        let (mut save, mut leave, mut remove) = (false, false, false);
        self.fonts.for_text(ui.ctx(), &editor.name);
        let shown = egui::Modal::new(Id::new("space-editor")).frame(dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(330.0);
            ui.spacing_mut().button_padding = vec2(14.0, 6.0);
            ui.label(egui::RichText::new(title).font(FontId::new(18.0, fonts::strong())));
            ui.add_space(8.0);
            field(&look).show(ui, |ui| {
                let edit = egui::TextEdit::singleline(&mut editor.name).id(Id::new("space-name")).frame(egui::Frame::NONE).desired_width(f32::INFINITY);
                let response = ui.add(edit.hint_text(t("Name, for example Games")));
                if ui.memory(|memory| memory.focused().is_none()) {
                    response.request_focus();
                }
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for name in ICONS {
                    let (place, response) = ui.allocate_exact_size(vec2(36.0, 34.0), Sense::click());
                    let on = editor.icon == name;
                    if on || response.hovered() {
                        ui.painter().rect_filled(place, look.small_corners(), if on { look.tint } else { look.hover });
                    }
                    draw::icon(ui.painter(), name, place.center(), 17.0, if on { look.accent } else { look.quiet });
                    if response.clicked() {
                        editor.icon = name.to_owned();
                    }
                }
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if let Some(id) = editor.id.filter(|_| self.workspaces.list().len() > 1) {
                    let count = odin_keep::in_workspace(&self.tabs, id).filter(|tab| tab.page != Page::Start).count() as u64;
                    let name = if count == 0 { t("Delete").to_owned() } else { odin_lang::n(count, "Delete with 1 tab", "Delete with {n} tabs") };
                    let text = egui::RichText::new(name).color(look.danger);
                    remove = ui.add(Button::new(text).min_size(vec2(84.0, 32.0))).clicked();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save = ui.add(main_button(&look, if editor.id.is_some() { t("Save") } else { t("Create") })).clicked();
                    leave = ui.add(Button::new(t("Cancel")).min_size(vec2(84.0, 32.0))).clicked();
                });
                save |= ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
        });
        if remove && let Some(id) = editor.id {
            self.actions.push(Action::Do(Box::new(move |browser| browser.remove_workspace(id))));
        } else if save {
            self.actions.push(Action::Do(Box::new(move |browser| {
                match editor.id {
                    Some(id) => browser.workspaces.change(id, &editor.name, &editor.icon, t),
                    None => {
                        let next = browser.workspaces.create(&editor.name, &editor.icon, t);
                        browser.follow(next);
                    }
                }
                browser.save_session();
            })));
        } else if !leave && !shown.should_close() {
            self.spaces.editor = Some(editor);
        }
    }

    pub fn remove_workspace(&mut self, id: u32) {
        let Some(removal) = self.workspaces.remove(id, &self.tabs) else {
            return;
        };
        if let Some(next) = removal.next {
            self.follow(next);
        }
        self.close_list(removal.close);
        self.save_session();
    }

    pub fn tab_menu(&mut self, response: &egui::Response, index: usize) {
        let tab = &self.tabs[index];
        let (id, pinned, muted, workspace) = (tab.id(), tab.pinned, tab.muted, tab.workspace);
        let web = tab.page == Page::Web;
        let address = tab.saved().url;
        let others = !odin_keep::others(&self.tabs, id).is_empty();
        let following = !odin_keep::following(&self.tabs, id).is_empty();
        let closed = !self.closed.is_empty();
        let sleepy = self.can_sleep(index);
        let popped = self.is_popped(index);
        let spaces: Vec<(u32, String)> = self.workspaces.list().iter().map(|space| (space.id, space.shown(t).to_owned())).collect();
        let look = self.look;
        Popup::context_menu(response).style(menu_look).show(|ui| low_menu(ui, 280.0, 0.0, |ui| {
            let mut item = |ui: &mut Ui, on: bool, text: &str, job: Box<dyn FnOnce(&mut Browser)>| {
                if ui.add_enabled(on, Button::new(text)).clicked() {
                    self.actions.push(Action::Do(job));
                }
            };
            let at = move |job: fn(&mut Browser, usize)| -> Box<dyn FnOnce(&mut Browser)> {
                Box::new(move |browser: &mut Browser| {
                    if let Some(index) = browser.place(id) {
                        job(browser, index);
                    }
                })
            };
            item(ui, true, t("New tab"), at(Browser::new_tab_beside));
            item(ui, true, t("Duplicate"), at(|browser, index| browser.duplicate(index)));
            item(ui, true, if pinned { t("Unpin") } else { t("Pin") }, Box::new(move |browser| browser.pin(id)));
            item(ui, web, t("Copy address"), Box::new(move |browser| browser.copy(address)));
            menu_rule(ui, &look);
            item(ui, web, t("Reload"), at(|browser, index| match browser.view_of(index) {
                Some(view) => view.reload(false),
                None => browser.repair(index),
            }));
            item(ui, true, t("Reload all tabs"), Box::new(|browser| browser.reload_all()));
            menu_rule(ui, &look);
            item(ui, true, if muted { t("Unmute") } else { t("Mute") }, at(|browser, index| browser.mute(index, !browser.tabs[index].muted)));
            item(ui, true, t("Mute all other tabs"), Box::new(move |browser| browser.mute_all(true, Some(id))));
            item(ui, true, t("Unmute all tabs"), Box::new(|browser| browser.mute_all(false, None)));
            menu_rule(ui, &look);
            item(ui, sleepy, t("Put to sleep"), Box::new(move |browser| browser.sleep_by_hand(id)));
            item(ui, others, t("Put other tabs to sleep"), Box::new(move |browser| browser.sleep_others(id)));
            menu_rule(ui, &look);
            if popped {
                item(ui, true, t("Bring back to the tab"), Box::new(move |browser| browser.bring_back(id, true)));
            } else {
                item(ui, web, t("Pop out the video"), at(|browser, index| browser.pop_video(index)));
                item(ui, web, t("Pop out the tab"), at(|browser, index| browser.pop_tab(index)));
            }
            menu_rule(ui, &look);
            ui.menu_button(t("Move to workspace"), |ui| {
                for (space, name) in &spaces {
                    let space = *space;
                    item(ui, space != workspace, name, Box::new(move |browser| browser.move_to_workspace(id, space)));
                }
            });
            item(ui, true, t("Sort tabs by site"), Box::new(|browser| browser.run(Command::SortTabs)));
            menu_rule(ui, &look);
            item(ui, true, t("Close tab"), at(|browser, index| browser.ask_to_close(index)));
            item(ui, others, t("Close other tabs"), Box::new(move |browser| browser.close_asking(odin_keep::others(&browser.tabs, id), false)));
            item(ui, following, t("Close tabs after this one"), Box::new(move |browser| browser.close_asking(odin_keep::following(&browser.tabs, id), false)));
            item(ui, true, t("Close duplicate tabs"), Box::new(|browser| browser.run(Command::CloseDuplicates)));
            item(ui, closed, t("Reopen closed tab"), Box::new(|browser| browser.run(Command::ReopenTab)));
        }));
    }

    pub fn copy(&mut self, text: String) {
        if let Some(egui) = &mut self.egui {
            egui.egui_winit.set_clipboard_text(text);
        }
    }

    pub fn search_address(&self) -> String {
        if let Some(own) = self.settings.own_search().filter(|_| self.settings.engine == "custom") {
            return own;
        }
        crate::address::engine_by_id(&self.settings.engine).url.to_owned()
    }

    pub fn search_name(&self) -> String {
        if let Some(own) = self.settings.own_search().filter(|_| self.settings.engine == "custom") {
            return crate::address::site(&own).unwrap_or_else(|| t("Your own search engine").to_owned());
        }
        crate::address::engine_by_id(&self.settings.engine).name.to_owned()
    }

    pub fn address_hint(&self) -> String {
        tf("Search with {engine} or enter an address", &[("engine", &self.search_name())])
    }
}
