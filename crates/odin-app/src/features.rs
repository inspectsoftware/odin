use std::path::PathBuf;
use std::time::Instant;

use egui::Ui;
use odin_link::{News, Order};

use crate::browser::{Browser, Job, Page, UserEvent};
use crate::chromium::Question;
use crate::keys::Command;
use crate::web::Web;

#[derive(Default)]
pub struct Features {
    pub shield: crate::shield::State,
    pub downloads: crate::downloads::State,
    pub asks: crate::asks::State,
    pub palette: crate::palette::State,
    pub saved: crate::saved::State,
    pub studio: crate::studio::State,
    pub sounds: crate::sounds::State,
    pub cleaning: crate::cleaning::State,
    pub limits: crate::limits::State,
    pub player: crate::player::State,
    pub popout: crate::popout::State,
    pub updates: crate::updates::State,
    pub extensions: crate::extensions::State,
}

impl Browser {
    pub fn start_features(&mut self) {
        self.start_saved();
        self.start_sounds();
        self.start_downloads();
        self.start_asks();
        self.start_cleaning();
        self.start_limits();
        self.start_player();
        self.start_popout();
        self.start_updates();
        self.start_extensions();
    }

    pub fn features_changed(&mut self) {
        self.saved_changed();
        self.shield_changed();
        self.sounds_changed();
        self.limits_changed();
        self.cleaning_changed();
        self.popout_changed();
        self.updates_changed();
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        self.tick_saved(now);
        self.tick_shield(now);
        self.tick_downloads(now);
        self.tick_asks(now);
        self.tick_cleaning(now);
        self.tick_limits(now);
        self.tick_player(now);
        self.tick_popout(now);
        self.tick_updates(now);
    }

    pub fn end_features(&mut self) {
        self.end_popout();
        self.end_player();
        self.end_downloads();
        self.end_limits();
        self.end_cleaning();
        self.end_shield();
        self.end_saved();
        self.end_updates();
    }

    pub fn arrived_at(&mut self, index: usize) {
        self.zoom_arrived(index);
        self.shield_arrived(index);
        self.asks_arrived(index);
        self.downloads_arrived(index);
        self.player_arrived(index);
    }

    pub fn page_begun(&mut self, index: usize) {
        self.asks_begun(index);
        if index == self.active && self.find.open {
            self.close_find();
        }
        self.forget_find(index);
    }

    pub fn page_loaded(&mut self, index: usize) {
        self.shield_loaded(index);
        self.downloads_loaded(index);
        self.asks_loaded(index);
        self.player_loaded(index);
        self.popout_loaded(index);
        self.limits_loaded(index);
    }

    pub fn news_for_features(&mut self, index: usize, news: News, question: Option<Question>) {
        match news {
            News::Found { total, current, last, .. } => {
                if last && index == self.active {
                    self.found(current.max(0) as u32, total.max(0) as u32);
                }
            }
            News::Permission { .. } => self.asks_news(index, news, question),
            News::Save { .. } => self.downloads_news(index, news, question),
            News::Outside { url, .. } => self.page_opens_outside(index, url),
            News::Answered { question, value, .. } => {
                if let Some((_, job)) = self.answers.remove(&question) {
                    let answer = serde_json::from_str::<serde_json::Value>(&value).unwrap_or_default();
                    job(self, answer["result"]["value"].as_str().map(str::to_owned));
                }
            }
            _ => {}
        }
    }

    pub fn ask_page(&mut self, index: usize, code: &str, job: impl FnOnce(&mut Browser, Option<String>) + 'static) {
        let question = self.next_question;
        self.next_question += 1;
        let tab = self.tabs[index].id;
        self.answers.retain(|_, (asked, _)| self.tabs.iter().any(|tab| tab.id == *asked));
        self.answers.insert(question, (tab, Box::new(job)));
        match &self.tabs[index].view {
            Some(Web::Chromium(page)) => page.tell(Order::Ask { page: page.id, question, code: code.to_owned() }),
            Some(Web::Gungnir(view)) => {
                let proxy = self.proxy.clone();
                view.evaluate_javascript(code, move |result| {
                    let value = match result {
                        Ok(servo::JSValue::String(text)) => Some(text),
                        _ => None,
                    };
                    let _ = proxy.send_event(UserEvent::Run(Job(Box::new(move |browser| {
                        if let Some((_, job)) = browser.answers.remove(&question) {
                            job(browser, value);
                        }
                    }))));
                });
            }
            None => {
                if let Some((_, job)) = self.answers.remove(&question) {
                    job(self, None);
                }
            }
        }
    }

    pub fn later(&self) -> impl Fn(Box<dyn FnOnce(&mut Browser) + Send>) + Send + Clone + 'static {
        let proxy = self.proxy.clone();
        move |job| {
            let _ = proxy.send_event(UserEvent::Run(Job(job)));
        }
    }

    pub fn run_more(&mut self, command: Command) {
        let _ = self.run_tab_command(command)
            || self.run_palette(command)
            || self.run_saved(command)
            || self.run_popout(command)
            || self.run_player(command)
            || self.run_cleaning(command)
            || self.run_tools(command);
    }

    pub fn takes_keys(&self) -> bool {
        self.palette_takes_keys()
    }

    pub fn draw_own_page(&mut self, ui: &mut Ui, page: Page, narrow: bool) {
        match page {
            Page::Web | Page::Start => {}
            Page::History | Page::Bookmarks => self.draw_list(ui, page),
            Page::Settings => self.draw_settings(ui),
            Page::Downloads => self.draw_downloads(ui, narrow),
            Page::SavedTabs => self.draw_saved(ui),
            Page::Crashes => self.draw_crashes(ui),
            Page::Control => self.draw_limits(ui, narrow),
            Page::Cleaner => self.draw_cleaner(ui, narrow),
            Page::Player => self.draw_player(ui, narrow),
            Page::Extensions => self.draw_extensions(ui),
            Page::Studio => self.draw_studio(ui),
        }
    }

    pub fn draw_over(&mut self, ui: &mut Ui) {
        self.draw_download_popup(ui);
        self.draw_palette(ui);
        self.draw_saved_popup(ui);
        self.draw_cleaning_popup(ui);
        self.draw_limits_popup(ui);
    }

    pub fn facts_of_features(&self) -> serde_json::Value {
        serde_json::json!({
            "shield": self.shield_facts(), "downloads": self.downloads_facts(), "asks": self.asks_facts(), "palette": self.palette_facts(),
            "saved": self.saved_facts(), "cleaning": self.cleaning_facts(), "limits": self.limits_facts(), "player": self.player_facts(),
            "popout": self.popout_facts(), "updates": self.updates_facts(), "sounds": self.sounds_facts(), "extensions": self.extensions_facts(), "studio": self.studio_facts(),
        })
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        self.profile.join(name)
    }
}
