use std::hash::{BuildHasher, Hasher, RandomState};

use egui::{Align, FontId, Frame, Id, Key, Margin, Modifiers, Rect, Stroke, TextEdit, Ui, pos2, vec2};
use odin_lang::{t, tf};
use odin_link::Order;

use crate::browser::Browser;
use crate::view::{button, line, select_all};
use crate::web::Web;

pub const HEIGHT: f32 = 42.0;
const FIELD: &str = "find-text";
const SCRIPT: &str = include_str!("find.js");

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub text: String,
    pub case: bool,
    asked: String,
    chosen: String,
    focus: bool,
    tab: u64,
    name: String,
    turn: u64,
    pub total: u32,
    pub current: u32,
    pub done: bool,
}

impl Find {
    pub fn facts(&self) -> serde_json::Value {
        serde_json::json!({ "open": self.open, "text": self.text, "total": self.total, "current": self.current })
    }
}

impl Browser {
    pub fn open_find(&mut self) {
        if self.view().is_none() {
            return;
        }
        self.leave_fullscreen();
        self.type_into(Id::new(FIELD));
        self.find.open = true;
        self.find.focus = true;
        let tab = self.tab().id;
        if std::mem::replace(&mut self.find.tab, tab) != tab {
            self.find.name.clear();
        }
        self.find.asked.clear();
        self.find.chosen.clear();
        self.look_for(true);
    }

    fn stop_finding(&mut self) {
        self.find.open = false;
        self.find.turn += 1;
        self.find.total = 0;
        self.find.current = 0;
        self.find.done = false;
        match self.place(self.find.tab).and_then(|index| self.view_of(index)) {
            Some(Web::Chromium(page)) => page.tell(Order::StopFind { page: page.id }),
            Some(Web::Gungnir(view)) if !self.find.name.is_empty() => view.evaluate_javascript(format!("{}.clear()", self.find.name), |_| {}),
            _ => {}
        }
    }

    pub fn forget_find(&mut self, index: usize) {
        if self.tabs[index].id == self.find.tab {
            self.find.name.clear();
        }
    }

    pub fn close_find(&mut self) {
        if self.find.open {
            self.stop_finding();
            self.focus_page(true);
            self.window.request_redraw();
        }
    }

    pub fn look_for(&mut self, forward: bool) {
        let again = self.find.asked == self.find.text;
        self.find.asked.clone_from(&self.find.text);
        self.find.done = false;
        self.find.turn += 1;
        let turn = self.find.turn;
        let (text, case) = (self.find.text.clone(), self.find.case);
        let known = !self.find.name.is_empty();
        if !known && self.view().is_some_and(|view| view.gungnir().is_some()) {
            self.find.name = format!("odin{:016x}", RandomState::new().build_hasher().finish());
        }
        let name = &self.find.name;
        match self.view() {
            Some(Web::Chromium(page)) if text.is_empty() => page.tell(Order::StopFind { page: page.id }),
            Some(Web::Chromium(page)) => page.tell(Order::Find { page: page.id, text, forward, again, case }),
            Some(Web::Gungnir(view)) => {
                let words = serde_json::to_string(&text).unwrap_or_default();
                let later = self.later();
                let first = if known { String::new() } else { format!("const {name} = {SCRIPT};\n") };
                view.evaluate_javascript(format!("{first}{name}.look({words}, {forward}, {again}, {case})"), move |result| {
                    let lost = result.is_err();
                    let counts = match result {
                        Ok(servo::JSValue::String(counts)) => counts,
                        _ => String::new(),
                    };
                    let mut counts = counts.split(' ').filter_map(|part| part.parse().ok());
                    let (current, total) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
                    later(Box::new(move |browser| {
                        if browser.find.turn == turn {
                            if lost {
                                browser.find.name.clear();
                            }
                            browser.found(current, total);
                        }
                    }));
                });
            }
            None => {}
        }
        if self.find.text.is_empty() {
            self.found(0, 0);
        }
    }

    pub fn found(&mut self, current: u32, total: u32) {
        if !self.find.open {
            return;
        }
        if current == 0 && total > 0 && self.find.chosen != self.find.asked {
            self.find.chosen.clone_from(&self.find.asked);
            self.look_for(true);
            return;
        }
        self.find.chosen.clone_from(&self.find.asked);
        let some = !self.find.text.is_empty();
        self.find.current = if some { current } else { 0 };
        self.find.total = if some { total } else { 0 };
        self.find.done = true;
        self.window.request_redraw();
    }

    pub fn draw_find(&mut self, ui: &mut Ui, area: Rect) {
        if self.find.tab != self.tab().id {
            self.stop_finding();
            self.window.request_redraw();
            return;
        }
        let look = self.look;
        ui.painter().rect_filled(area, 0.0, look.base);
        ui.painter().hline(area.x_range(), area.max.y - 0.5, Stroke::new(1.0_f32, look.line));
        let middle = area.center().y;
        let bar = Rect::from_min_max(pos2(area.min.x + 10.0, middle - 15.0), pos2((area.min.x + 330.0).min(area.max.x - 180.0), middle + 15.0));
        ui.painter().rect_filled(bar, look.small_corners(), look.raised);
        let id = Id::new(FIELD);
        let starts = std::mem::take(&mut self.find.focus);
        if starts {
            ui.memory_mut(|memory| memory.request_focus(id));
            select_all(ui, id, &self.find.text);
        }
        let (mut next, mut back, mut leave) = (false, false, false);
        if ui.memory(|memory| memory.has_focus(id)) {
            ui.input_mut(|input| {
                back = input.consume_key(Modifiers::SHIFT, Key::Enter);
                next = input.consume_key(Modifiers::NONE, Key::Enter);
                leave = input.consume_key(Modifiers::NONE, Key::Escape);
            });
        }
        self.fonts.for_text(ui.ctx(), &self.find.text);
        let edit = TextEdit::singleline(&mut self.find.text)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(FontId::proportional(13.5))
            .vertical_align(Align::Center)
            .hint_text(t("Find in page"));
        let response = ui.put(bar.shrink2(vec2(10.0, 0.0)), edit);
        if starts {
            response.request_focus();
        }
        let place = |step: f32| Rect::from_center_size(pos2(bar.max.x + 20.0 + step * 32.0, middle), vec2(30.0, 30.0));
        let some = self.find.total > 0;
        let up = button(ui, &look, place(0.0), "chevron-up", some, t("Previous match")).clicked();
        let down = button(ui, &look, place(1.0), "chevron-down", some, t("Next match")).clicked();
        if up || down {
            response.request_focus();
        }
        back |= up;
        next |= down;
        leave |= button(ui, &look, place(2.0), "x", true, t("Close search")).clicked();
        if self.find.done && !self.find.text.is_empty() {
            let count = if some {
                tf("{index} of {matches}", &[("index", &self.find.current.to_string()), ("matches", &self.find.total.to_string())])
            } else {
                t("No matches").to_owned()
            };
            let text = line(ui, &count, 12.5, look.quiet, area.max.x - place(3.0).min.x);
            ui.painter().galley(pos2(place(3.0).min.x, middle - text.size().y / 2.0), text, look.quiet);
        }
        if leave {
            self.close_find();
        } else if response.changed() || next || back {
            self.look_for(!back);
        }
    }
}
