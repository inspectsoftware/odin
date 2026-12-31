use egui::{Align, Label, Layout, RichText, Sense, Ui, vec2};
use odin_lang::t;

use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::prefs::Part;
use crate::view::{field, heading, section};

#[derive(Clone, Copy)]
enum Place {
    Page(Page),
    Part(Part),
}

const INSTEAD: [(&str, &str, &str, Place); 7] = [
    ("shield", "Block ads and trackers", "Blocks ads, trackers and cookie banners. Nothing has to be installed.", Place::Part(Part::Privacy)),
    ("wand-sparkles", "Change how Odin looks", "Ready-made mods, colours and corners.", Place::Page(Page::Studio)),
    ("picture-in-picture-2", "Small windows", "A video, a piece of a page or a whole tab stays in view while you work in other programs.", Place::Part(Part::Windows)),
    ("music", "Player", "Pause, skip and change the volume without looking for the tab.", Place::Page(Page::Player)),
    ("gauge", "Control", "Shows which tabs are heavy and limits what Odin may use.", Place::Page(Page::Control)),
    ("brush-cleaning", "Cleaner", "Removes the traces that sites have left.", Place::Page(Page::Cleaner)),
    ("keyboard", "Keyboard shortcuts", "Any function of Odin on the keys you like.", Place::Part(Part::Keys)),
];

#[derive(Default)]
pub struct State {
    spots: Vec<(&'static str, [f32; 2])>,
}

impl Browser {
    pub fn start_extensions(&mut self) {}

    pub fn draw_extensions(&mut self, ui: &mut Ui) {
        self.features.extensions.spots.clear();
        self.column(ui, |this, ui| {
            let look = this.look;
            heading(ui, t("Extensions"));
            ui.label(t("Odin cannot run extensions made for Chrome."));
            ui.add_space(4.0);
            let why = t("Neither of its two engines has the interfaces they need. A list that adds extensions which then do nothing would only waste your time.");
            ui.add(Label::new(RichText::new(why).color(look.quiet)).wrap());
            section(ui, t("What Odin has instead"));
            for (icon, name, note, place) in INSTEAD {
                field(&look).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (spot, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                        draw::icon(ui.painter(), icon, spot.center(), 18.0, look.accent);
                        ui.add_space(6.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let open = ui.button(t("Open"));
                            this.features.extensions.spots.push((name, open.rect.center().into()));
                            if open.clicked() {
                                this.actions.push(Action::Do(Box::new(move |browser| match place {
                                    Place::Page(page) => browser.show_page(page),
                                    Place::Part(part) => browser.show_settings(part),
                                })));
                            }
                            ui.add_space(8.0);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                ui.label(t(name));
                                ui.add(Label::new(RichText::new(t(note)).color(look.quiet)).wrap());
                            });
                        });
                    });
                });
                ui.add_space(6.0);
            }
        });
    }

    pub fn extensions_facts(&self) -> serde_json::Value {
        let spots: serde_json::Map<_, _> = self.features.extensions.spots.iter().map(|(name, at)| ((*name).to_owned(), serde_json::json!(at))).collect();
        serde_json::json!({ "spots": spots })
    }
}
