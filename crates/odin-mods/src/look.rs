use crate::choices::{BONE, Backdrop, Font, PRIVATE, RAVEN, Seeds, TabStyle, Theme};
use crate::color::{BLACK, Rgb, WHITE, contrast, is_dark, mix, mix_oklab, readable};
use crate::settings::LookSettings;

const EASY: f64 = 7.0;
const ENOUGH: f64 = 4.5;
const NIGHT: Rgb = [0x0b, 0x0e, 0x12];
const DANGER: Rgb = [0xe5, 0x48, 0x4d];
const GOOD: Rgb = [0x30, 0xa4, 0x6c];
const ASLEEP: f32 = 0.62;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub dark: bool,
    pub base: Rgb,
    pub surface: Rgb,
    pub raised: Rgb,
    pub hover: Rgb,
    pub line: Rgb,
    pub ink: Rgb,
    pub quiet: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub tint: Rgb,
    pub deep: Rgb,
    pub danger: Rgb,
    pub good: Rgb,
}

impl Colors {
    pub fn new(settings: &LookSettings, system_dark: bool, private: bool) -> Self {
        Self::from_seeds(if private {
            PRIVATE
        } else if settings.follow_system {
            if system_dark { RAVEN } else { BONE }
        } else {
            settings.theme.seeds().unwrap_or_else(|| Seeds {
                base: settings.custom_base,
                accent: settings.custom_accent,
                ink: settings.custom_ink.filter(|ink| contrast(*ink, settings.custom_base) >= ENOUGH),
                deep: settings.custom_deep,
            })
        })
    }

    pub fn from_seeds(Seeds { base, accent, ink, deep }: Seeds) -> Self {
        let dark = is_dark(base);
        let ink = ink.unwrap_or_else(|| if dark { mix(WHITE, base, 0.08) } else { mix(BLACK, base, 0.1) });
        let surface = if dark { mix(base, ink, 0.065) } else { mix(base, WHITE, 0.62) };
        let raised = if dark { mix(base, ink, 0.12) } else { mix(base, WHITE, 0.92) };
        let shown = readable(accent, surface, ENOUGH);
        Self {
            dark,
            base,
            surface,
            raised,
            hover: mix(surface, ink, 0.09),
            line: mix(surface, ink, 0.15),
            ink,
            quiet: readable(mix(ink, base, 0.38), surface, ENOUGH),
            accent: shown,
            on_accent: if contrast(WHITE, shown) > contrast(NIGHT, shown) { WHITE } else { NIGHT },
            tint: mix(surface, shown, 0.16),
            deep: deep.unwrap_or_else(|| mix(accent, base, 0.4)),
            danger: readable(DANGER, surface, ENOUGH),
            good: readable(GOOD, surface, ENOUGH),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Readability {
    pub ratio: f64,
    pub notes: Vec<&'static str>,
}

impl Readability {
    pub fn of(settings: &LookSettings, system_dark: bool) -> Self {
        let colors = Colors::new(settings, system_dark, false);
        let ratio = contrast(colors.ink, colors.surface);
        let mut notes = vec![if ratio >= EASY {
            "Very easy to read."
        } else if ratio >= ENOUGH {
            "Readable."
        } else {
            "Hard to read."
        }];
        if settings.theme == Theme::Custom && !settings.follow_system {
            if settings.custom_ink.is_some_and(|ink| contrast(ink, settings.custom_base) < ENOUGH) {
                notes.push("Your text colour is too faint on this background, so Odin uses its own.");
            }
            if colors.accent != settings.custom_accent {
                notes.push("Your accent is too close to the background, so Odin moves it to a shade that can be read.");
            }
        }
        Self { ratio, notes }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabState {
    Idle,
    Hovered,
    Active,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMark {
    None,
    Beside,
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub color: Rgb,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabPaint {
    pub fill: Option<Fill>,
    pub ink: Rgb,
    pub mark: TabMark,
    pub bold: bool,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub corners: f32,
    pub small_corners: f32,
    pub gap: f32,
    pub density: f32,
    pub font: Font,
    pub font_size: f32,
    pub tab_width: f32,
    pub tab_height: f32,
    pub tab_corners: f32,
    pub tab_gap: f32,
    pub tab_letter_spacing: f32,
    pub toolbar_height: f32,
    pub address_height: f32,
    pub address_corners: f32,
    pub address_line: f32,
    pub side_button_height: f32,
}

impl Shape {
    fn new(settings: &LookSettings) -> Self {
        let density = settings.density.factor();
        let corners = f32::from(settings.corners);
        let small_corners = corners * 0.7;
        let font_size = f32::from(settings.font_size);
        let tab_height = 32.0 * density;
        let address_line = f32::from(settings.address_line);
        let tab_corners = match (settings.tab_corners, settings.tab_style) {
            (Some(own), _) => f32::from(own).min(tab_height / 2.0),
            (None, TabStyle::Soft) => small_corners,
            (None, TabStyle::Pill) => tab_height / 2.0,
            (None, TabStyle::Line | TabStyle::Block) => 0.0,
        };
        Self {
            corners,
            small_corners,
            gap: settings.gap.into(),
            density,
            font: settings.font,
            font_size,
            tab_width: settings.tab_width.into(),
            tab_height,
            tab_corners,
            tab_gap: settings.tab_gap.into(),
            tab_letter_spacing: f32::from(settings.tab_spacing) / 100.0 * font_size,
            toolbar_height: 42.0 * density,
            address_height: 33.0 * density,
            address_corners: if address_line > 0.0 { 0.0 } else { corners },
            address_line,
            side_button_height: 34.0 * density,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub colors: Colors,
    pub shape: Shape,
    pub backdrop: Backdrop,
    pub backdrop_veil: f32,
    pub wallpaper_veil: f32,
    tab_style: TabStyle,
    tab_opacity: f32,
    bold_tab: bool,
    gradient_start: Rgb,
}

impl Look {
    pub fn new(settings: &LookSettings, system_dark: bool, private: bool) -> Self {
        let colors = Colors::new(settings, system_dark, private);
        Self {
            colors,
            shape: Shape::new(settings),
            backdrop: settings.backdrop,
            backdrop_veil: f32::from(settings.backdrop_dim) / 100.0,
            wallpaper_veil: f32::from(settings.wallpaper_dim) / 100.0,
            tab_style: settings.tab_style,
            tab_opacity: f32::from(settings.tab_opacity) / 100.0,
            bold_tab: settings.bold_tab,
            gradient_start: mix_oklab(colors.base, colors.deep, 0.55),
        }
    }

    pub fn tab(&self, state: TabState, asleep: bool) -> TabPaint {
        let colors = &self.colors;
        let solid = |color| Some(Fill { color, opacity: 1.0 });
        let active = state == TabState::Active;
        let (fill, ink) = match (self.tab_style, state) {
            (TabStyle::Pill, TabState::Active) => (solid(colors.tint), colors.accent),
            (TabStyle::Block, TabState::Active) => (solid(colors.accent), colors.on_accent),
            (TabStyle::Line, TabState::Active) => (None, colors.ink),
            (TabStyle::Soft, TabState::Active) => (solid(colors.surface), colors.ink),
            (TabStyle::Block, state) => {
                let ink = if state == TabState::Hovered { colors.ink } else { colors.quiet };
                (Some(Fill { color: colors.surface, opacity: 0.45 }), ink)
            }
            (_, TabState::Hovered) => (solid(colors.hover), colors.ink),
            (_, TabState::Idle) => (None, colors.quiet),
        };
        let mark = match self.tab_style {
            TabStyle::Soft if active => TabMark::Beside,
            TabStyle::Line if active => TabMark::Below,
            _ => TabMark::None,
        };
        let awake = if state == TabState::Idle { self.tab_opacity } else { 1.0 };
        TabPaint { fill, ink, mark, bold: active && self.bold_tab, opacity: if asleep { awake.min(ASLEEP) } else { awake } }
    }

    pub fn ground(&self, at: [f32; 2], size: [f32; 2]) -> Rgb {
        let [x, y] = at.map(f64::from);
        let [width, height] = size.map(|side| f64::from(side).max(1.0));
        let colors = &self.colors;
        match self.backdrop {
            Backdrop::None | Backdrop::Image => colors.base,
            Backdrop::Gradient => mix(self.gradient_start, colors.base, ((x + y) / (width + height) / 0.6).clamp(0.0, 1.0)),
            Backdrop::Glow => {
                let fade = |dx: f64, dy: f64| (1.0 - (dx / width).hypot(dy / height) / 0.7).max(0.0);
                let far = mix(colors.base, colors.deep, 0.26 * fade((width - x) / 0.6, (height - y) / 0.9));
                mix(far, colors.accent, 0.2 * fade(x / 0.7, y / 1.2))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::choices::Density;
    use crate::color::color_text;

    #[test]
    fn colors_are_the_ones_of_the_old_browser() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/colors.json")).unwrap();
        assert!(cases.len() > 100);
        for case in cases {
            let settings: LookSettings = serde_json::from_value(case["settings"].clone()).unwrap();
            let c = Colors::new(&settings, case["systemDark"] == true, case["private"] == true);
            let expected = &case["colors"];
            assert_eq!(expected["dark"], c.dark, "{case}");
            for (name, color) in [
                ("bg", c.base),
                ("surface", c.surface),
                ("raised", c.raised),
                ("hover", c.hover),
                ("line", c.line),
                ("ink", c.ink),
                ("ink2", c.quiet),
                ("accent", c.accent),
                ("onAccent", c.on_accent),
                ("tint", c.tint),
                ("deep", c.deep),
                ("danger", c.danger),
                ("good", c.good),
            ] {
                assert_eq!(expected[name], color_text(color), "{name} of {case}");
            }
        }
    }

    #[test]
    fn faint_colors_are_reported() {
        let mut settings = LookSettings { theme: Theme::Custom, custom_base: [0xe4, 0xdf, 0xd4], custom_ink: Some([0xcf, 0xca, 0xbf]), custom_accent: [0xe0; 3], ..LookSettings::default() };
        let found = Readability::of(&settings, true);
        assert!(found.ratio >= EASY);
        assert_eq!(found.notes.len(), 3);
        settings.follow_system = true;
        assert_eq!(Readability::of(&settings, true).notes, ["Very easy to read."]);
    }

    #[test]
    fn shapes_follow_density_and_tab_style() {
        let mut settings = LookSettings { density: Density::Roomy, tab_style: TabStyle::Pill, tab_spacing: 2, ..LookSettings::default() };
        let shape = Look::new(&settings, true, false).shape;
        assert_eq!((shape.tab_height, shape.tab_corners, shape.small_corners), (32.0 * 1.14, 16.0 * 1.14, 7.0));
        assert!((shape.tab_letter_spacing - 0.26).abs() < 1e-6);
        settings.tab_style = TabStyle::Block;
        settings.address_line = 1;
        let shape = Look::new(&settings, true, false).shape;
        assert_eq!((shape.tab_corners, shape.address_corners), (0.0, 0.0));
        settings.tab_corners = Some(4);
        assert_eq!(Look::new(&settings, true, false).shape.tab_corners, 4.0);
    }

    #[test]
    fn tabs_look_as_their_style_says() {
        let look = |tab_style| Look::new(&LookSettings { tab_style, tab_opacity: 80, bold_tab: true, ..LookSettings::default() }, true, false);
        let soft = look(TabStyle::Soft);
        let active = soft.tab(TabState::Active, false);
        assert_eq!((active.fill, active.mark, active.bold, active.opacity), (Some(Fill { color: soft.colors.surface, opacity: 1.0 }), TabMark::Beside, true, 1.0));
        assert_eq!((soft.tab(TabState::Idle, false).opacity, soft.tab(TabState::Idle, true).opacity), (0.8, 0.62));
        let line = look(TabStyle::Line).tab(TabState::Active, false);
        assert_eq!((line.fill, line.mark), (None, TabMark::Below));
        let block = look(TabStyle::Block);
        assert_eq!(block.tab(TabState::Active, false).ink, block.colors.on_accent);
        assert_eq!(block.tab(TabState::Hovered, false).fill, Some(Fill { color: block.colors.surface, opacity: 0.45 }));
    }

    #[test]
    fn the_ground_glows_in_its_corners() {
        let look = |backdrop| Look::new(&LookSettings { backdrop, ..LookSettings::default() }, true, false);
        let size = [1000.0, 600.0];
        let glow = look(Backdrop::Glow);
        assert_eq!(glow.ground([0.0, 0.0], size), mix(glow.colors.base, glow.colors.accent, 0.2));
        assert_eq!(glow.ground(size, size), mix(glow.colors.base, glow.colors.deep, 0.26));
        assert_eq!(glow.ground([1000.0, 0.0], size), glow.colors.base);
        let gradient = look(Backdrop::Gradient);
        assert_eq!(gradient.ground([0.0, 0.0], size), gradient.gradient_start);
        assert_eq!(gradient.ground([900.0, 500.0], size), gradient.colors.base);
        assert_eq!(look(Backdrop::None).ground([5.0, 5.0], [0.0, 0.0]), look(Backdrop::None).colors.base);
    }
}
