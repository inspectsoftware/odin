use std::process::Command as Process;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Button, Label, RichText, Ui, vec2};
use odin_keep::{EVERY, FEED, FIRST_CHECK, Feed, Info, READY_NOTICE, Status, Updates};
use odin_lang::{t, tf};

use crate::browser::{Action, Browser};
use crate::settings::Settings;
use crate::system;
use crate::view::{section, switch};

#[derive(Default)]
pub struct State {
    updates: Option<Arc<Updates>>,
    next: Option<Instant>,
    check: Option<[f32; 2]>,
}

impl State {
    fn info(&self) -> Option<Info> {
        self.updates.as_ref().map(|updates| updates.info())
    }
}

impl Browser {
    pub fn start_updates(&mut self) {
        let given = std::env::var("ODIN_FEED").ok().filter(|_| self.test);
        let given = given.as_deref().and_then(|given| given.split_once('#'));
        let key = given.and_then(|(_, key)| odin_keep::from_hex(key));
        let given = given.zip(key.as_ref()).map(|((address, _), key)| Feed { address, keys: std::slice::from_ref(key) });
        let feed = if self.test { given } else { Some(FEED) };
        let updates = Updates::new(feed, &self.folder("updates"), env!("CARGO_PKG_VERSION"));
        self.features.updates.updates = Some(Arc::new(updates));
        self.plan_updates();
    }

    fn can_update(&self) -> bool {
        !self.private && self.features.updates.info().is_some_and(|info| info.status != Status::NoFeed)
    }

    fn plan_updates(&mut self) {
        if !self.can_update() || !self.settings.auto_update {
            self.features.updates.next = None;
        } else if self.features.updates.next.is_none() {
            self.await_check(FIRST_CHECK);
        }
    }

    fn await_check(&mut self, wait: Duration) {
        let at = Instant::now() + wait;
        self.features.updates.next = Some(at);
        self.wake_by(at);
    }

    pub fn updates_changed(&mut self) {
        self.plan_updates();
    }

    pub fn tick_updates(&mut self, now: Instant) {
        match self.features.updates.next {
            Some(at) if at <= now => {
                self.check_updates();
                self.await_check(EVERY);
            }
            Some(at) => self.wake_by(at),
            None => {}
        }
    }

    fn check_updates(&mut self) {
        if !self.can_update() {
            return;
        }
        let Some(updates) = self.features.updates.updates.clone() else {
            return;
        };
        let later = self.later();
        std::thread::spawn(move || {
            updates.check(|info| {
                later(Box::new(move |browser| {
                    if let (Status::Ready, Some(version)) = (info.status, &info.version) {
                        browser.tell_user(tf(READY_NOTICE, &[("version", version)]));
                    }
                    browser.window.request_redraw();
                }));
            });
        });
    }

    pub fn end_updates(&mut self) {
        if self.test || self.private {
            return;
        }
        if let Some(installer) = self.features.updates.updates.as_ref().and_then(|updates| updates.installer()) {
            let _ = system::start_apart(Process::new(installer));
        }
    }

    pub fn draw_update_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let Some(info) = self.features.updates.info().filter(|info| !matches!(info.status, Status::NoFeed)) else {
            return;
        };
        let look = self.look;
        section(ui, t("Updates"));
        switch(ui, &mut settings.auto_update, t("Update automatically"));
        let small = |ui: &mut Ui, text: &str| ui.add(Label::new(RichText::new(text).size(12.5).color(look.quiet)).wrap());
        small(ui, t("A new version is loaded in the background and installed when you close Odin."));
        ui.add_space(4.0);
        if let Some(text) = info.status.text() {
            let version = info.version.unwrap_or_default();
            small(ui, &tf(text, &[("version", &version), ("percent", &format!("{} %", info.percent))]));
        }
        self.features.updates.check = None;
        if !self.can_update() {
            return;
        }
        match info.status {
            Status::Idle | Status::Latest | Status::Failed => {
                let check = ui.add(Button::new(t("Check now")).min_size(vec2(0.0, 30.0)));
                self.features.updates.check = Some(check.rect.center().into());
                if check.clicked() {
                    self.actions.push(Action::Do(Box::new(|browser| browser.check_updates())));
                }
            }
            Status::Ready => {
                let install = RichText::new(t("Restart and update")).color(look.on_accent);
                if ui.add(Button::new(install).fill(look.accent).min_size(vec2(0.0, 30.0))).clicked() {
                    self.actions.push(Action::Do(Box::new(|browser| browser.ask_to_quit())));
                }
            }
            Status::NoFeed | Status::Checking | Status::Loading => {}
        }
    }

    pub fn updates_facts(&self) -> serde_json::Value {
        let state = &self.features.updates;
        let info = state.info();
        serde_json::json!({
            "status": info.as_ref().map(|info| format!("{:?}", info.status)),
            "version": info.as_ref().and_then(|info| info.version.clone()),
            "planned": state.next.is_some(),
            "check": state.check,
        })
    }
}
