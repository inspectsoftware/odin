use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Program, ExitCode, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::containers::menu::{MenuConfig, SubMenuButton};
use egui::{Align, Button, FontId, Frame, Id, Label, Layout, Popup, PopupCloseBehavior, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use odin_downloads::{Choice, Permission};
use odin_lang::{n, t, tf};
use odin_link::{Guarded, Order};
use odin_shield::{COLLECT_NAMES, Decision, Kind, Lists, Names, Rules, Status, https_version, site_of, style_script};
use servo::{UserContentManager, UserScript};
use url::Url;

use crate::address;
use crate::browser::{Action, Browser, Load};
use crate::draw;
use crate::fallback::Broken;
use crate::fonts;
use crate::keys::Command;
use crate::prefs::Part;
use crate::view::{line, ring, section, switch};
use crate::web::Web;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const IDLE_PRIORITY_CLASS: u32 = 0x40;
const AGAIN: Duration = Duration::from_secs(60 * 60);
const SHOWN_HOSTS: usize = 100;
const TOTAL: &str = "blocked";
const LOOK_AGAIN: [Duration; 2] = [Duration::from_millis(1500), Duration::from_secs(5)];
const AFTER_A_TOUCH: Duration = Duration::from_secs(1);
const TOO_MANY_REDIRECTS: i32 = -310;

#[derive(Default)]
pub struct State {
    folder: Option<PathBuf>,
    kind: Option<Lists>,
    busy: Option<Lists>,
    next: Option<Instant>,
    saved: u64,
    sign: Option<Rect>,
    switch: Option<Rect>,
    forget: Option<Rect>,
    plain: Option<Rect>,
    more: Option<Rect>,
    choices: Vec<Rect>,
    options: Vec<Rect>,
    open: bool,
    looks: Vec<(Instant, u64)>,
}

struct Work {
    folder: PathBuf,
    kind: Lists,
    may_build: bool,
    texts: Option<PathBuf>,
}

fn is_same_page(url: &Url, address: &str) -> bool {
    let page = |url: Url| {
        let mut page = address::without_password(url);
        page.set_fragment(None);
        page
    };
    Url::parse(address).is_ok_and(|address| page(address) == page(url.clone()))
}

pub fn build_lists(folder: Option<String>, kind: Option<String>) -> ExitCode {
    let Some((folder, kind)) = folder.map(PathBuf::from).zip(kind.as_deref().and_then(Lists::from_name)) else {
        return ExitCode::FAILURE;
    };
    let result = odin_shield::build(&folder, kind);
    let words = match &result {
        Ok(absent) if absent.is_empty() => "every list was read".to_owned(),
        Ok(absent) => format!("not read: {}", absent.join(", ")),
        Err(error) => error.to_string(),
    };
    let _ = std::fs::write(folder.join(format!("{}.log", kind.name())), words);
    if result.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn build(folder: &Path, kind: Lists) -> bool {
    let run = || {
        std::fs::create_dir_all(folder)?;
        Program::new(std::env::current_exe()?)
            .arg("--build-lists")
            .arg(folder)
            .arg(kind.name())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS)
            .status()
    };
    run().is_ok_and(|status| status.success())
}

fn compile(from: &Path, folder: &Path, kind: Lists) -> bool {
    let files = std::fs::read_dir(from).into_iter().flatten().flatten().map(|entry| entry.path());
    let texts = files.filter(|path| path.extension().is_some_and(|end| end == "txt")).filter_map(|path| std::fs::read_to_string(path).ok()).collect();
    odin_shield::compile(folder, kind, texts).is_ok()
}

impl Work {
    fn run(self, later: impl Fn(Box<dyn FnOnce(&mut Browser) + Send>)) {
        let Self { folder, kind, may_build, texts } = self;
        let ready = |rules: Rules| {
            let folder = folder.clone();
            later(Box::new(move |browser| browser.lists_ready(folder, kind, rules)));
        };
        if let Some(texts) = &texts {
            compile(texts, &folder, kind);
        }
        let known = Rules::read(&folder, kind);
        let mut wait = known.as_ref().map(Rules::fresh_for);
        if let Some(rules) = known {
            ready(rules);
        }
        if may_build && wait.is_none_or(|wait| wait.is_zero()) {
            let built = build(&folder, kind);
            if let Some(rules) = Rules::read(&folder, kind).filter(|_| built || wait.is_none()) {
                wait = Some(rules.fresh_for().max(AGAIN));
                ready(rules);
            } else {
                wait = wait.map(|_| AGAIN);
            }
        }
        later(Box::new(move |browser| browser.lists_done(kind, wait)));
    }
}

fn note(ui: &mut Ui, text: &str) {
    let quiet = ui.visuals().weak_text_color();
    ui.horizontal(|ui| {
        ui.add_space(37.0 - ui.spacing().item_spacing.x);
        ui.add(Label::new(RichText::new(text).color(quiet).size(12.5)).wrap());
    });
    ui.add_space(6.0);
}

impl Browser {
    pub fn start_shield(&mut self) {
        self.delegate.private.set(self.private);
        let total = self.store.setting(TOTAL).ok().flatten().and_then(|total| total.parse().ok()).unwrap_or_default();
        self.features.shield.saved = total;
        {
            let mut shield = self.delegate.shield.borrow_mut();
            shield.set_settings(self.settings.shield.clone());
            shield.count_from(total);
            shield.use_basic_rules();
        }
        self.obtain_lists();
    }

    fn obtain_lists(&mut self) {
        let kind = self.settings.shield.lists();
        if !self.settings.shield.on || self.features.shield.busy == Some(kind) {
            return;
        }
        let texts = std::env::var_os("ODIN_LISTS").filter(|_| self.test).map(PathBuf::from);
        let kept = self.folder("shield");
        let own = self.private && !kind.file(&kept).exists();
        let work = Work {
            folder: if own { std::env::temp_dir().join("shield") } else { kept },
            kind,
            may_build: !self.test && (own || !self.private),
            texts,
        };
        self.features.shield.busy = Some(kind);
        let later = self.later();
        std::thread::spawn(move || work.run(later));
    }

    fn lists_ready(&mut self, folder: PathBuf, kind: Lists, rules: Rules) {
        if self.settings.shield.lists() != kind {
            return;
        }
        self.delegate.shield.borrow_mut().use_rules(rules);
        self.features.shield.folder = Some(folder);
        if self.features.shield.kind.replace(kind).is_none() {
            self.protect_open_pages();
        }
        self.tell_chromium_rules();
        self.window.request_redraw();
    }

    fn protect_open_pages(&self) {
        for tab in &self.tabs {
            let (Some(view), Ok(url)) = (tab.view.as_ref().and_then(Web::gungnir), Url::parse(tab.address())) else {
                continue;
            };
            self.delegate.put_in_script(view, &url);
            let script = self.delegate.shield.borrow().script_for(url.as_str(), self.private);
            if !script.is_empty() {
                view.evaluate_javascript(script, |_| {});
            }
        }
    }

    fn lists_done(&mut self, kind: Lists, wait: Option<Duration>) {
        if self.features.shield.busy == Some(kind) {
            self.features.shield.busy = None;
        }
        if self.settings.shield.lists() != kind {
            return;
        }
        if wait.is_none() {
            self.delegate.shield.borrow_mut().lists_failed();
            self.window.request_redraw();
        }
        if !self.private && !self.test {
            let at = Instant::now() + wait.unwrap_or(AGAIN);
            self.features.shield.next = Some(at);
            self.wake_by(at);
        }
    }

    pub fn shield_order(&self) -> Order {
        let shield = self.delegate.shield.borrow();
        let settings = odin_shield::Settings { exceptions: shield.exceptions_for(self.private), ..shield.settings().clone() };
        Order::Shield {
            lists: self.features.shield.folder.as_ref().map(|folder| folder.to_string_lossy().into_owned()),
            settings: serde_json::to_value(settings).unwrap_or_default(),
            plain: shield.plain_hosts(),
        }
    }

    fn tell_chromium_rules(&self) {
        if let Some(link) = &self.chromium {
            link.tell(self.shield_order());
        }
    }

    pub fn shield_changed(&mut self) {
        if *self.delegate.shield.borrow().settings() == self.settings.shield {
            return;
        }
        self.delegate.shield.borrow_mut().set_settings(self.settings.shield.clone());
        if self.features.shield.kind != Some(self.settings.shield.lists()) {
            self.obtain_lists();
        }
        self.tell_chromium_rules();
    }

    pub fn tick_shield(&mut self, now: Instant) {
        match self.features.shield.next {
            Some(at) if at <= now => self.obtain_lists(),
            Some(at) => self.wake_by(at),
            None => {}
        }
        let looks = std::mem::take(&mut self.features.shield.looks);
        let (due, left): (Vec<_>, Vec<_>) = looks.into_iter().partition(|(at, _)| *at <= now);
        if let Some((at, _)) = left.iter().min() {
            self.wake_by(*at);
        }
        self.features.shield.looks = left;
        for (_, id) in due {
            if let Some(index) = self.place(id).filter(|index| !self.tabs[*index].loading) {
                self.hide_by_names(index);
            }
        }
    }

    fn keep_total(&mut self) {
        let total = self.delegate.shield.borrow().total();
        if !self.private && total != self.features.shield.saved && self.store.set_setting(TOTAL, &total.to_string()).is_ok() {
            self.features.shield.saved = total;
        }
    }

    pub fn end_shield(&mut self) {
        self.keep_total();
    }

    pub fn page_scripts(&self) -> Rc<UserContentManager> {
        let scripts = UserContentManager::new(&self.servo);
        scripts.add_script(Rc::new(UserScript::new(crate::downloads::HELPER.into(), None)));
        Rc::new(scripts)
    }

    pub fn ask_securely(&mut self, index: usize, url: Url) -> Url {
        let plain = url.scheme() == "http";
        let better = self.better(url);
        if plain && better.scheme() == "https" {
            self.tabs[index].upgraded = Some(better.clone());
        }
        better
    }

    fn better(&self, url: Url) -> Url {
        let decision = self.delegate.shield.borrow_mut().judge(&odin_shield::Request {
            url: url.as_str(),
            page: "",
            referrer: None,
            kind: Kind::Page,
            method: "GET",
            private: self.private,
        });
        match decision {
            Decision::Redirect(better) => Url::parse(&better).unwrap_or(url),
            _ => url,
        }
    }

    pub fn load_better(&mut self, index: usize, url: Url) {
        let tab = &mut self.tabs[index];
        let Some(view) = tab.view.as_ref().and_then(Web::gungnir) else {
            return;
        };
        self.delegate.forget_load(view.id());
        view.load(url.clone());
        tab.loading = true;
        if let Some(load) = tab.going.take() {
            self.await_load(index, Load { by_page: load.by_page, ..Load::new(url, load.visit) });
        }
    }

    pub fn shielded(&mut self, index: usize, event: Guarded) {
        let tab = &mut self.tabs[index];
        match event {
            Guarded::Begun(url) => {
                tab.upgraded.take_if(|upgraded| !is_same_page(upgraded, &url));
                self.delegate.shield.borrow_mut().reset_tab(tab.id);
            }
            Guarded::Blocked(url) => self.delegate.shield.borrow_mut().count(Some(tab.id), &url),
            Guarded::Upgraded(url) => tab.upgraded = Url::parse(&url).ok(),
            Guarded::Looped(url) => self.went_in_circles(index, &url),
        }
        if index == self.active {
            self.window.request_redraw();
        }
    }

    fn went_in_circles(&mut self, index: usize, url: &str) {
        let Some(secure) = https_version(url).and_then(|secure| Url::parse(&secure).ok()) else {
            return;
        };
        self.tabs[index].leave_behind();
        self.forget_view(index);
        let tab = &mut self.tabs[index];
        tab.url = address::without_password(secure.clone()).into();
        tab.title.clear();
        tab.icon = None;
        tab.upgraded = Some(secure);
        self.broke(index, Broken::Error { code: TOO_MANY_REDIRECTS, reason: "ERR_TOO_MANY_REDIRECTS".into() });
        self.save_session();
    }

    pub fn shield_arrived(&mut self, _index: usize) {
        let mut shield = self.delegate.shield.borrow_mut();
        shield.keep_tabs(|id| self.tabs.iter().any(|tab| tab.id == id));
    }

    pub fn shield_loaded(&mut self, index: usize) {
        self.keep_total();
        self.hide_by_names(index);
        let id = self.tabs[index].id;
        self.features.shield.looks.retain(|(_, tab)| *tab != id);
        for pause in LOOK_AGAIN {
            self.look_again(id, pause);
        }
    }

    fn look_again(&mut self, tab: u64, pause: Duration) {
        let at = Instant::now() + pause;
        self.features.shield.looks.push((at, tab));
        self.wake_by(at);
    }

    pub fn shield_touched(&mut self, index: usize) {
        let id = self.tabs[index].id;
        if self.tabs[index].url.starts_with("http") && !self.features.shield.looks.iter().any(|(_, tab)| *tab == id) {
            self.look_again(id, AFTER_A_TOUCH);
        }
    }

    fn hide_by_names(&mut self, index: usize) {
        let tab = &self.tabs[index];
        let (id, url, private) = (tab.id, tab.url.clone(), self.private);
        let cosmetics = self.delegate.shield.borrow().cosmetics(&url, &url, private);
        if !cosmetics.wants_names {
            return;
        }
        self.ask_page(index, COLLECT_NAMES, move |browser, names| {
            let Some(index) = browser.place(id).filter(|index| browser.tabs[*index].url == url) else {
                return;
            };
            let Some(names) = names.as_deref().and_then(Names::read) else {
                return;
            };
            let css = browser.delegate.shield.borrow().css_for_names(&cosmetics, &names);
            if let Some(view) = browser.tabs[index].view.as_ref().filter(|_| !css.is_empty()) {
                view.run(&style_script(&css));
            }
        });
    }

    pub fn may_open_plain(&self, id: u64) -> bool {
        self.place(id).map(|index| &self.tabs[index]).is_some_and(|tab| {
            let asked = tab.upgraded.as_ref().is_some_and(|upgraded| is_same_page(upgraded, tab.address()));
            asked && !tab.broken.as_ref().is_some_and(Broken::is_distrust)
        })
    }

    fn open_plain(&mut self, id: u64) {
        let Some(index) = self.place(id).filter(|_| self.may_open_plain(id)) else {
            return;
        };
        let plain = self.delegate.shield.borrow_mut().open_without_encryption(self.tabs[index].address());
        if let Some(url) = plain.and_then(|plain| Url::parse(&plain).ok()) {
            self.tell_chromium_rules();
            self.load_in(index, url);
        }
    }

    fn switch_shield(&mut self, id: u64) {
        let Some(index) = self.place(id) else {
            return;
        };
        let url = self.tabs[index].url.clone();
        self.delegate.shield.borrow_mut().toggle_site(&url, self.private);
        self.tell_chromium_rules();
        if !self.private {
            let mut settings = self.settings.clone();
            settings.shield = self.delegate.shield.borrow().settings().clone();
            self.act(Action::Change(settings));
        }
        if index == self.active {
            self.act(Action::Run(Command::Reload));
        }
    }

    pub fn draw_plain_choice(&mut self, ui: &mut Ui, id: u64) {
        let quiet = self.look.quiet;
        ui.add_space(12.0);
        let words = t("Odin asked for an encrypted connection. This site may only work without one, and then anyone on the network can read what you send.");
        ui.add(Label::new(RichText::new(words).color(quiet).size(12.5)).wrap());
        ui.add_space(6.0);
        let open = ui.add(Button::new(t("Open without encryption")).min_size(vec2(0.0, 32.0)));
        self.features.shield.plain = Some(open.rect);
        if open.clicked() {
            Popup::close_all(ui.ctx());
            self.actions.push(Action::Do(Box::new(move |browser| browser.open_plain(id))));
        }
    }

    pub fn draw_shield_sign(&mut self, ui: &mut Ui, bar: Rect, settled: bool) -> f32 {
        let look = self.look;
        let tab = self.tab();
        let (id, url) = (tab.id, tab.url.clone());
        let (active, blocked) = {
            let shield = self.delegate.shield.borrow();
            (shield.is_active_for(&url, self.private), shield.blocked_in(id))
        };
        let plain = settled && url.starts_with("http://");
        let (icon, color) = match (plain, active) {
            (true, _) => ("lock-open", look.danger),
            (false, true) => ("eye", look.accent),
            (false, false) => ("eye-off", look.quiet),
        };
        let text = if plain {
            Some(line(ui, t("Not secure"), 12.5, look.danger, 200.0))
        } else {
            (active && blocked > 0 && self.worn.look.toolbar.shield).then(|| line(ui, &blocked.to_string(), 12.5, look.quiet, 60.0))
        };
        let width = 28.0 + text.as_ref().map_or(0.0, |text| text.size().x + 6.0);
        let place = Rect::from_min_size(pos2(bar.min.x + 5.0, bar.center().y - 14.0), vec2(width, 28.0));
        let hint = if plain {
            t("This connection is not encrypted").to_owned()
        } else if active {
            tf("Protection is on, {n} blocked", &[("n", &blocked.to_string())])
        } else {
            t("Protection is off on this site").to_owned()
        };
        let response = ui.interact(place, Id::new("shield-sign"), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(place, 8.0, look.hover);
        }
        draw::icon(ui.painter(), icon, pos2(place.min.x + 14.0, place.center().y), 15.0, color);
        if let Some(text) = text {
            let at = pos2(place.min.x + 27.0, place.center().y - text.size().y / 2.0);
            ui.painter().galley(at, text, color);
        }
        ring(ui, &look, &response);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hint));
        self.features.shield.sign = Some(place);
        self.features.shield.switch = None;
        let popup = Popup::menu(&response).width(300.0).gap(8.0).frame(Frame::menu(ui.style()).inner_margin(14.0)).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        self.features.shield.open = popup.show(|ui| ui.vertical(|ui| self.draw_shield_popup(ui, id, &url))).is_some();
        if !self.features.shield.open {
            response.on_hover_text(hint);
        }
        place.max.x + 5.0
    }

    fn draw_shield_popup(&mut self, ui: &mut Ui, id: u64, url: &str) {
        let look = self.look;
        let (on, active, status, report) = {
            let shield = self.delegate.shield.borrow();
            (shield.settings().on, shield.is_active_for(url, self.private), shield.status(), shield.report(id))
        };
        let (failed, loading) = (self.tab().broken.is_some(), self.tab().going.is_some());
        ui.set_width(300.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut wanted = active;
                let name = t("Protection on this site");
                let turn = ui.add_enabled_ui(on, |ui| switch(ui, &mut wanted, "")).inner;
                turn.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, on, active, name));
                self.features.shield.switch = Some(turn.rect);
                if turn.on_hover_text(name).clicked() {
                    self.actions.push(Action::Do(Box::new(move |browser| browser.switch_shield(id))));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(site_of(url)).font(FontId::new(16.0, fonts::strong()))).truncate());
                });
            });
        });
        if !failed {
            let (color, words) = if url.starts_with("https://") {
                (look.quiet, t("Encrypted connection"))
            } else {
                (look.danger, t("Not encrypted. Do not enter passwords here."))
            };
            ui.add(Label::new(RichText::new(words).color(color).size(12.5)).wrap());
        }
        if (failed || loading) && self.may_open_plain(id) {
            self.draw_plain_choice(ui, id);
        }
        ui.add_space(8.0);
        if !active {
            let words = if on { t("Protection is off on this site.") } else { t("Protection is turned off in settings.") };
            ui.label(RichText::new(words).color(look.quiet));
        } else if !failed {
            ui.horizontal(|ui| {
                ui.label(RichText::new(report.count.to_string()).font(FontId::new(26.0, fonts::strong())).color(look.accent));
                let words = n(report.count, "ad or tracker blocked on this page", "ads and trackers blocked on this page");
                ui.add(Label::new(words).wrap());
            });
            if let Some(words) = status.text() {
                ui.label(RichText::new(t(words)).color(look.quiet).size(12.5));
            }
            ui.add_space(4.0);
            ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                for (host, count) in report.hosts.iter().take(SHOWN_HOSTS) {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(count.to_string()).color(look.quiet).size(12.5));
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(Label::new(RichText::new(host).color(look.quiet).size(12.5)).truncate());
                            });
                        });
                    });
                }
            });
        }
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
        self.draw_site_permissions(ui, url);
        ui.add_space(6.0);
        let forget = ui.add(Button::new(t("Delete this site’s data")).min_size(vec2(ui.available_width(), 32.0)));
        self.features.shield.forget = Some(forget.rect);
        if forget.clicked() {
            Popup::close_all(ui.ctx());
            let site = site_of(url);
            self.actions.push(Action::Do(Box::new(move |browser| {
                browser.forget_data_of(&site, move |browser| {
                    if let Some(view) = browser.place(id).and_then(|index| browser.tabs[index].view.as_ref()) {
                        view.reload(false);
                    }
                });
            })));
        }
        let more = ui.add(Button::new(t("Settings")).min_size(vec2(ui.available_width(), 32.0)));
        self.features.shield.more = Some(more.rect);
        if more.clicked() {
            Popup::close_all(ui.ctx());
            self.actions.push(Action::Do(Box::new(|browser| browser.show_settings(Part::Privacy))));
        }
    }

    fn draw_site_permissions(&mut self, ui: &mut Ui, url: &str) {
        self.features.shield.choices.clear();
        self.features.shield.options.clear();
        let Some((page, info)) = Url::parse(url).ok().and_then(|page| Some((page.clone(), self.site_info(&page)?))) else {
            return;
        };
        let quiet = self.look.quiet;
        for (permission, name, choice) in info.permissions {
            let icon = match permission {
                Permission::Camera => "camera",
                Permission::Microphone => "mic",
                Permission::Geolocation => "map-pin",
                Permission::Notifications => "bell",
                _ => "download",
            };
            let mut wanted = choice;
            ui.horizontal(|ui| {
                let (spot, _) = ui.allocate_exact_size(vec2(18.0, 30.0), Sense::hover());
                draw::icon(ui.painter(), icon, spot.center(), 15.0, quiet);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = |choice| t(Choice::label(choice));
                    let config = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
                    let button = Button::new(label(choice)).right_text("").min_size(vec2(120.0, 30.0));
                    let (button, options) = SubMenuButton::from_button(button).config(config).ui(ui, |ui| {
                        let values = [None, Some(Choice::Allow), Some(Choice::Deny)];
                        values.map(|value| {
                            let option = ui.add(Button::selectable(wanted == value, label(value)).min_size(vec2(110.0, 30.0)));
                            if option.clicked() {
                                wanted = value;
                            }
                            option.rect
                        })
                    });
                    draw::icon(ui.painter(), "chevron-down", pos2(button.rect.max.x - 12.0, button.rect.center().y), 13.0, quiet);
                    self.features.shield.choices.push(button.rect);
                    if let Some(options) = options {
                        self.features.shield.options = options.inner.to_vec();
                    }
                    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, format!("{}: {}", t(name), label(choice))));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(t(name)).truncate()));
                });
            });
            if wanted != choice {
                let page = page.clone();
                self.actions.push(Action::Do(Box::new(move |browser| browser.set_permission(&page, permission, wanted))));
            }
        }
    }

    pub fn draw_shield_settings(&mut self, ui: &mut Ui, settings: &mut crate::settings::Settings) {
        let look = self.look;
        let (total, status) = {
            let shield = self.delegate.shield.borrow();
            (shield.total(), shield.status())
        };
        let shield = &mut settings.shield;
        section(ui, t("Protection"));
        if total > 0 {
            ui.label(RichText::new(n(total, "{n} ad or tracker blocked so far.", "{n} ads and trackers blocked so far.")).color(look.quiet));
        }
        if shield.on
            && status != Status::Ready
            && let Some(words) = status.text()
        {
            ui.label(RichText::new(t(words)).color(look.quiet));
        }
        switch(ui, &mut shield.on, t("Protection"));
        note(ui, t("Blocks ads and trackers and applies the options below. You can turn it off for one site with the eye in the address bar."));
        ui.add_enabled_ui(shield.on, |ui| {
            switch(ui, &mut shield.hide_cookie_banners, t("Hide cookie banners"));
            note(ui, t("Also hides newsletter pop-ups and similar clutter."));
            switch(ui, &mut shield.block_third_party_cookies, t("Block third-party cookies"));
            let stops = t("Stops companies from following you between sites. Some embedded sign-in forms may need this off.");
            note(ui, &format!("{stops}\n{}", t("Works on pages opened with Chromium.")));
            switch(ui, &mut shield.https_upgrade, t("Always use encrypted connections"));
            note(ui, t("Asks before opening a site that only works over plain HTTP."));
            switch(ui, &mut shield.strip_tracking, t("Clean links"));
            note(ui, t("Removes tracking tags such as utm_source and fbclid from addresses."));
            switch(ui, &mut shield.send_gpc, t("Ask sites not to sell my data"));
            let signal = t("Sends the Global Privacy Control signal. Sites decide whether to respect it.");
            note(ui, &format!("{signal}\n{}", t("Works on pages opened with Chromium.")));
        });
        section(ui, t("Sites without protection"));
        if shield.exceptions.is_empty() {
            ui.label(RichText::new(t("None.")).color(look.quiet));
        }
        let mut again = None;
        for site in &shield.exceptions {
            ui.push_id(site, |ui| {
                ui.horizontal(|ui| {
                    let hint = tf("Protect {site} again", &[("site", site)]);
                    let (place, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    if response.hovered() {
                        ui.painter().rect_filled(place, 8.0, look.hover);
                    }
                    draw::icon(ui.painter(), "x", place.center(), 14.0, look.quiet);
                    ring(ui, &look, &response);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hint));
                    if response.on_hover_text(&hint).clicked() {
                        again = Some(site.clone());
                    }
                    ui.label(site);
                });
            });
        }
        if let Some(site) = again {
            shield.exceptions.retain(|exception| *exception != site);
        }
    }

    pub fn shield_facts(&self) -> serde_json::Value {
        let shield = self.delegate.shield.borrow();
        let tab = self.tab();
        let report = shield.report(tab.id);
        let middle = |place: Option<Rect>| place.map(|place| [place.center().x, place.center().y]);
        serde_json::json!({
            "status": format!("{:?}", shield.status()),
            "lists": self.features.shield.kind.map(Lists::name),
            "active": shield.is_active_for(&tab.url, self.private),
            "count": report.count,
            "hosts": report.hosts,
            "total": shield.total(),
            "upgraded": self.may_open_plain(tab.id),
            "open": self.features.shield.open,
            "sign": middle(self.features.shield.sign),
            "switch": middle(self.features.shield.switch),
            "forget": middle(self.features.shield.forget),
            "plain": middle(self.features.shield.plain),
            "settings": middle(self.features.shield.more),
            "choices": self.features.shield.choices.iter().map(|place| middle(Some(*place))).collect::<Vec<_>>(),
            "options": self.features.shield.options.iter().map(|place| middle(Some(*place))).collect::<Vec<_>>(),
            "waiting": self.features.shield.looks.len(),
        })
    }
}
