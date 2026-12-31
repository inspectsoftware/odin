use egui::{Color32, CornerRadius, Stroke, Visuals};
use odin_mods::{LookSettings, Rgb, Shape};

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub base: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub quiet: Color32,
    pub accent: Color32,
    pub deep: Color32,
    pub on_accent: Color32,
    pub tint: Color32,
    pub danger: Color32,
    pub shape: Shape,
    pub whole: odin_mods::Look,
}

pub fn color([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    color(odin_mods::mix([a.r(), a.g(), a.b()], [b.r(), b.g(), b.b()], f64::from(t)))
}

const ENOUGH: f64 = 4.5;

fn seen_on(wanted: Rgb, grounds: &[Rgb]) -> Rgb {
    let worst = |color| grounds.iter().map(|ground| odin_mods::contrast(color, *ground)).fold(f64::MAX, f64::min);
    let moved = grounds.iter().fold(wanted, |color, ground| odin_mods::readable(color, *ground, ENOUGH));
    if worst(moved) > worst(wanted) { moved } else { wanted }
}

impl Look {
    pub fn new(settings: &LookSettings, private: bool) -> Self {
        let whole = odin_mods::Look::new(settings, crate::system::dark_apps(), private);
        let colors = whole.colors;
        let mut grounds = vec![colors.base, colors.surface, colors.raised, colors.hover];
        for at in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0], [0.4, 0.0], [0.0, 0.4]] {
            grounds.push(whole.ground(at, [1.0, 1.0]));
        }
        let seen = |wanted| color(seen_on(wanted, &grounds));
        Self {
            dark: colors.dark,
            base: color(colors.base),
            surface: color(colors.surface),
            raised: color(colors.raised),
            hover: color(colors.hover),
            line: color(colors.line),
            ink: color(colors.ink),
            quiet: seen(colors.quiet),
            accent: color(seen_on(colors.accent, &grounds[..3])),
            deep: color(colors.deep),
            on_accent: color(colors.on_accent),
            tint: color(colors.tint),
            danger: seen(colors.danger),
            shape: whole.shape,
            whole,
        }
    }

    pub fn page(&self) -> Color32 {
        blend(self.base, self.surface, 0.55)
    }

    pub fn chosen(&self) -> Color32 {
        let steps = (3..=9).rev().map(|step| blend(self.surface, self.accent, step as f32 * 0.05));
        let readable = |fill: &Color32| odin_mods::contrast([self.ink.r(), self.ink.g(), self.ink.b()], [fill.r(), fill.g(), fill.b()]) >= ENOUGH;
        steps.into_iter().find(readable).unwrap_or(self.tint)
    }

    pub fn corners(&self) -> CornerRadius {
        CornerRadius::same(self.shape.corners.round() as u8)
    }

    pub fn small_corners(&self) -> CornerRadius {
        CornerRadius::same(self.shape.small_corners.round() as u8)
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.dark { Visuals::dark() } else { Visuals::light() };
        let round = self.small_corners();
        visuals.override_text_color = Some(self.ink);
        visuals.weak_text_color = Some(self.quiet);
        visuals.hyperlink_color = self.accent;
        visuals.window_fill = self.raised;
        visuals.panel_fill = self.base;
        visuals.window_stroke = Stroke::new(1.0_f32, self.line);
        visuals.window_corner_radius = self.corners();
        visuals.menu_corner_radius = self.corners();
        visuals.extreme_bg_color = self.surface;
        visuals.faint_bg_color = self.surface;
        visuals.selection.bg_fill = self.chosen();
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Circle;
        visuals.selection.stroke = Stroke::new(1.0_f32, self.accent);
        visuals.text_cursor.stroke = Stroke::new(1.5_f32, self.accent);
        let widgets = &mut visuals.widgets;
        for (state, fill, stroke) in [
            (&mut widgets.noninteractive, self.surface, self.line),
            (&mut widgets.inactive, self.surface, self.line),
            (&mut widgets.hovered, self.hover, self.line),
            (&mut widgets.active, self.tint, self.accent),
            (&mut widgets.open, self.hover, self.line),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0_f32, stroke);
            state.fg_stroke = Stroke::new(1.0_f32, self.ink);
            state.corner_radius = round;
            state.expansion = 0.0;
        }
        widgets.inactive.bg_fill = self.line;
        ctx.set_theme(if self.dark { egui::Theme::Dark } else { egui::Theme::Light });
        ctx.set_visuals(visuals);
        ctx.all_styles_mut(|style| {
            style.spacing.slider_width = 160.0;
            style.spacing.slider_rail_height = 5.0;
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            for (part, font) in &mut style.text_styles {
                font.size = match part {
                    egui::TextStyle::Small => 10.0,
                    egui::TextStyle::Heading => 18.0,
                    _ => 13.0,
                };
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use odin_mods::{Shelf, Theme};

    use super::*;

    #[test]
    fn every_text_can_be_read_in_every_theme_and_ready_mod() {
        let shelf = Shelf::open("");
        let themes = Theme::ALL.iter().map(|theme| (theme.id().to_owned(), LookSettings { theme: *theme, ..LookSettings::default() }));
        let mods = shelf.ready_made().iter().map(|found| {
            let mut look = LookSettings::default();
            found.look.apply(&mut look);
            (found.id.clone(), look)
        });
        let mut faint = Vec::new();
        for (name, settings) in themes.chain(mods) {
            let look = Look::new(&settings, false);
            let pairs = [
                ("ink", look.ink, vec![look.base, look.page(), look.surface, look.raised, look.hover, look.tint, look.chosen()]),
                ("quiet", look.quiet, vec![look.base, look.page(), look.surface, look.raised, look.hover]),
                ("danger", look.danger, vec![look.base, look.page(), look.surface, look.raised, look.hover]),
                ("accent", look.accent, vec![look.base, look.page(), look.surface, look.raised]),
                ("on accent", look.on_accent, vec![look.accent]),
            ];
            for (part, ink, grounds) in pairs {
                for ground in grounds {
                    let ratio = odin_mods::contrast([ink.r(), ink.g(), ink.b()], [ground.r(), ground.g(), ground.b()]);
                    if ratio < 4.45 {
                        faint.push(format!("{name}: {part} on {ground:?} {ratio:.2}"));
                    }
                }
            }
        }
        assert!(faint.is_empty(), "{faint:#?}");
    }
}
