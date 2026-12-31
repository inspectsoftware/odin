use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use egui::epaint::text::{FontTweak, VariationCoords};
use egui::{Context, FontData, FontDefinitions, FontFamily};
use odin_mods::Font;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Han,
    Kana,
    Hangul,
    Thai,
    Indic,
}

type Face = (&'static str, &'static [(&'static [u8; 4], f32)]);

const NORMAL: f32 = 13.0;
const TEXT: usize = 0;
const STRONG: usize = 1;
const DISPLAY: usize = 2;

fn faces(font: Font) -> [&'static [Face]; 3] {
    match font {
        Font::System => [
            &[("SegUIVar.ttf", &[(b"wght", 400.0), (b"opsz", 10.5)]), ("segoeui.ttf", &[])],
            &[("SegUIVar.ttf", &[(b"wght", 600.0), (b"opsz", 10.5)]), ("seguisb.ttf", &[])],
            &[("SegUIVar.ttf", &[(b"wght", 300.0), (b"opsz", 36.0)]), ("segoeuil.ttf", &[])],
        ],
        Font::Serif => [
            &[("SitkaVF.ttf", &[(b"wght", 400.0), (b"opsz", 11.0)]), ("cambria.ttc", &[]), ("georgia.ttf", &[])],
            &[("SitkaVF.ttf", &[(b"wght", 600.0), (b"opsz", 14.0)]), ("cambriab.ttf", &[]), ("georgiab.ttf", &[])],
            &[("SitkaVF.ttf", &[(b"wght", 400.0), (b"opsz", 27.5)]), ("cambria.ttc", &[]), ("georgia.ttf", &[])],
        ],
        Font::Mono => [
            &[("CascadiaMono.ttf", &[(b"wght", 400.0)]), ("consola.ttf", &[])],
            &[("CascadiaMono.ttf", &[(b"wght", 600.0)]), ("consolab.ttf", &[])],
            &[("CascadiaMono.ttf", &[(b"wght", 300.0)]), ("consola.ttf", &[])],
        ],
        Font::Round => [
            &[("bahnschrift.ttf", &[(b"wght", 400.0), (b"wdth", 100.0)])],
            &[("bahnschrift.ttf", &[(b"wght", 600.0), (b"wdth", 100.0)])],
            &[("bahnschrift.ttf", &[(b"wght", 300.0), (b"wdth", 100.0)])],
        ],
    }
}

fn drop_to_middle(file: &str) -> f32 {
    match file {
        "SitkaVF.ttf" => 0.187,
        "bahnschrift.ttf" => 0.161,
        "consola.ttf" | "consolab.ttf" => 0.162,
        "YuGothR.ttc" => 0.297,
        "seguiemj.ttf" => 0.157,
        "CascadiaMono.ttf" | "georgia.ttf" | "georgiab.ttf" => 0.0,
        "msyh.ttc" => -0.02,
        "cambria.ttc" | "cambriab.ttf" => -0.031,
        _ => -0.064,
    }
}

const BASE: [&str; 3] = ["segoeui.ttf", "seguisym.ttf", "seguiemj.ttf"];

fn files(script: Script) -> &'static [&'static str] {
    match script {
        Script::Han => &["msyh.ttc"],
        Script::Kana => &["YuGothR.ttc"],
        Script::Hangul => &["malgun.ttf"],
        Script::Thai => &["LeelawUI.ttf"],
        Script::Indic => &["Nirmala.ttc", "Nirmala.ttf"],
    }
}

fn script_of(c: char) -> Option<Script> {
    match c as u32 {
        0x0900..=0x0dff => Some(Script::Indic),
        0x0e00..=0x0e7f => Some(Script::Thai),
        0x3040..=0x30ff => Some(Script::Kana),
        0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => Some(Script::Hangul),
        0x3000..=0x303f | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff => Some(Script::Han),
        _ => None,
    }
}

pub struct Fonts {
    font: Font,
    size: f32,
    face: &'static str,
    loaded: Vec<Script>,
    files: HashMap<&'static str, Option<&'static [u8]>>,
    ready: bool,
    pub version: u64,
    pub now: FontDefinitions,
}

impl Default for Fonts {
    fn default() -> Self {
        Self { font: Font::System, size: NORMAL, face: "", loaded: Vec::new(), files: HashMap::new(), ready: false, version: 0, now: FontDefinitions::empty() }
    }
}

impl Fonts {
    pub fn wear(&mut self, font: Font, size: f32) {
        if (self.font, self.size) != (font, size) {
            (self.font, self.size) = (font, size);
            self.ready = false;
        }
    }

    pub fn face(&self) -> &'static str {
        self.face
    }

    pub fn for_language(&mut self, ctx: &Context, code: &str) {
        let script = match code {
            "zh" => Some(Script::Han),
            "ja" => Some(Script::Kana),
            "ko" => Some(Script::Hangul),
            _ => None,
        };
        if let Some(script) = script.filter(|script| self.loaded.first() != Some(script)) {
            self.loaded.retain(|loaded| *loaded != script);
            self.loaded.insert(0, script);
            self.install(ctx);
        } else if !self.ready {
            self.install(ctx);
        }
    }

    pub fn for_text(&mut self, ctx: &Context, text: &str) {
        let mut missing = false;
        for script in text.chars().filter_map(script_of) {
            if !self.loaded.contains(&script) {
                self.loaded.push(script);
                missing = true;
            }
        }
        if missing {
            self.install(ctx);
        }
    }

    fn file(&mut self, folder: &Path, name: &'static str) -> Option<&'static [u8]> {
        *self.files.entry(name).or_insert_with(|| std::fs::read(folder.join(name)).ok().map(|bytes| &*bytes.leak()))
    }

    fn install(&mut self, ctx: &Context) {
        self.ready = true;
        let folder = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let folder = Path::new(&folder).join("Fonts");
        let mut fonts = FontDefinitions::default();
        let names: Vec<&'static str> = BASE[..1].iter().copied().chain(self.loaded.iter().flat_map(|script| files(*script).iter().copied())).chain(BASE[1..].iter().copied()).collect();
        let scale = self.size / NORMAL;
        let shaped = |file, scale, coords| FontTweak { scale, y_offset_factor: drop_to_middle(file), coords, ..FontTweak::default() };
        let mut order = Vec::new();
        for name in names {
            if let Some(bytes) = self.file(&folder, name) {
                fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes).tweak(shaped(name, scale, VariationCoords::default()))));
                order.push(name.to_owned());
            }
        }
        let mut heading = order.clone();
        let mut display = order.clone();
        for (list, name, part) in [(&mut order, "text", TEXT), (&mut heading, "strong", STRONG), (&mut display, "display", DISPLAY)] {
            let chosen = faces(self.font)[part].iter().chain(faces(Font::System)[part]);
            let Some((file, coords, bytes)) = chosen.copied().find_map(|(file, coords)| Some((file, coords, self.file(&folder, file)?))) else {
                continue;
            };
            let coords = VariationCoords::new(coords.iter().copied());
            fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes).tweak(shaped(file, if part == DISPLAY { 1.0 } else { scale }, coords))));
            list.insert(0, name.to_owned());
            if part == TEXT {
                self.face = file;
            }
        }
        let family = fonts.families.entry(FontFamily::Proportional).or_default();
        order.append(family);
        *family = order;
        heading.extend(family.iter().cloned());
        display.extend(family.iter().cloned());
        fonts.families.insert(strong(), heading);
        fonts.families.insert(self::display(), display);
        self.version += 1;
        self.now = fonts.clone();
        ctx.set_fonts(fonts);
        ctx.request_repaint();
    }
}

pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_recognised() {
        assert!(script_of('я').is_none());
        assert!(script_of('é').is_none());
        assert!(matches!(script_of('語'), Some(Script::Han)));
        assert!(matches!(script_of('の'), Some(Script::Kana)));
        assert!(matches!(script_of('한'), Some(Script::Hangul)));
        assert!(matches!(script_of('ไ'), Some(Script::Thai)));
        assert!(matches!(script_of('ह'), Some(Script::Indic)));
    }
}
