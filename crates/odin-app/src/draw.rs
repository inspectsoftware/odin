use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;

use egui::{Color32, ColorImage, Image, Painter, Pos2, Rect, Stroke, TextureHandle, TextureOptions, pos2, vec2};
use resvg::{tiny_skia, usvg};
use serde::Deserialize;

#[derive(Deserialize)]
struct Pictures {
    ui: HashMap<String, String>,
    brand: HashMap<String, String>,
}

struct Icons {
    pictures: Pictures,
    drawn: HashMap<(u64, String, u32), Option<TextureHandle>>,
}

thread_local! {
    static ICONS: RefCell<Icons> = RefCell::new(Icons {
        pictures: serde_json::from_str(include_str!("../assets/icons.json")).expect("the icons can be read"),
        drawn: HashMap::new(),
    });
}

fn render(svg: &str, size: u32) -> Option<ColorImage> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut picture = tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut picture.as_mut());
    Some(ColorImage::from_rgba_premultiplied([size as usize; 2], picture.data()))
}

impl Pictures {
    fn svg(&self, name: &str) -> Option<String> {
        if let Some(brand) = name.strip_prefix("brand:") {
            return self.brand.get(brand).map(|paths| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#fff">{paths}</svg>"##));
        }
        let (name, fill) = name.strip_suffix(":full").map_or((name, "none"), |name| (name, "#fff"));
        self.ui.get(name).map(|paths| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{fill}" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"##
            )
        })
    }
}

pub fn has_brand(name: &str) -> bool {
    ICONS.with_borrow(|icons| icons.pictures.brand.contains_key(name))
}

pub fn name_window(ctx: &egui::Context, number: u64) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("odin window"), number));
}

pub fn window_of(ctx: &egui::Context) -> u64 {
    ctx.data(|data| data.get_temp(egui::Id::new("odin window"))).unwrap_or_default()
}

pub fn forget_window(number: u64) {
    ICONS.with_borrow_mut(|icons| icons.drawn.retain(|(window, ..), _| *window != number));
}

pub fn icon(painter: &Painter, name: &str, center: Pos2, size: f32, color: Color32) {
    let scale = painter.ctx().pixels_per_point();
    let pixels = (size * scale).round().max(1.0);
    let window = window_of(painter.ctx());
    let texture = ICONS.with_borrow_mut(|icons| {
        let Icons { pictures, drawn } = icons;
        let made = drawn.entry((window, name.to_owned(), pixels as u32)).or_insert_with(|| {
            let picture = render(&pictures.svg(name)?, pixels as u32)?;
            Some(painter.ctx().load_texture(format!("icon {name}"), picture, TextureOptions::LINEAR))
        });
        made.as_ref().map(TextureHandle::id)
    });
    if let Some(texture) = texture {
        let half = pixels / scale / 2.0;
        let corner = pos2(((center.x - half) * scale).round() / scale, ((center.y - half) * scale).round() / scale);
        let place = Rect::from_min_size(corner, vec2(half * 2.0, half * 2.0));
        painter.image(texture, place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), color);
    }
}

pub fn mark(ui: &egui::Ui, texture: &TextureHandle, place: Rect, color: Color32) {
    Image::from_texture((texture.id(), place.size())).tint(color).paint_at(ui, place);
}

pub fn corners(area: Rect, radius: f32) -> [(Pos2, Pos2, Vec<Pos2>); 4] {
    [
        (area.left_top(), vec2(1.0, 1.0)),
        (area.right_top(), vec2(-1.0, 1.0)),
        (area.right_bottom(), vec2(-1.0, -1.0)),
        (area.left_bottom(), vec2(1.0, -1.0)),
    ]
    .map(|(corner, inward)| {
        let center = corner + inward * radius;
        let arc = (0..=16)
            .map(|step| {
                let angle = TAU / 4.0 * step as f32 / 16.0;
                center - vec2(inward.x * angle.cos(), inward.y * angle.sin()) * radius
            })
            .collect();
        (corner, center, arc)
    })
}

pub fn round_off(painter: &Painter, area: Rect, radius: f32, ground: impl Fn(Pos2) -> Color32) {
    for (corner, _, arc) in corners(area, radius) {
        let color = ground(corner);
        let mut fan = egui::Mesh::default();
        fan.colored_vertex(corner, color);
        arc.iter().for_each(|at| fan.colored_vertex(*at, color));
        (1..arc.len() as u32).for_each(|step| fan.add_triangle(0, step, step + 1));
        painter.add(fan);
        painter.line(arc, Stroke::new(1.0_f32, color));
    }
}

pub fn spinner(painter: &Painter, center: Pos2, size: f32, time: f64, color: Color32) {
    let turn = (time * 0.9).fract() as f32;
    let points = (0..=24)
        .map(|step| {
            let angle = (turn + 0.7 * step as f32 / 24.0) * TAU;
            center + vec2(angle.cos(), angle.sin()) * size * 0.36
        })
        .collect();
    painter.line(points, Stroke::new(1.6_f32, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_drawn() {
        ICONS.with_borrow(|icons| {
            let names = icons.pictures.ui.keys().cloned().chain(icons.pictures.brand.keys().map(|name| format!("brand:{name}")));
            for name in names.chain(["star:full".to_owned(), "play:full".to_owned()]) {
                let picture = render(&icons.pictures.svg(&name).unwrap(), 32).unwrap();
                assert!(picture.pixels.iter().any(|pixel| pixel.a() > 200), "{name}");
            }
        });
    }

    #[test]
    fn every_icon_of_the_interface_exists() {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in ["asks.rs", "cleaning.rs", "downloads.rs", "extensions.rs", "fallback.rs", "find.rs", "frame.rs", "limits.rs", "palette.rs", "panels.rs", "player.rs", "popout.rs", "prefs.rs", "saved.rs", "shield.rs", "sidebar.rs", "sounds.rs", "spaces.rs", "start.rs", "studio.rs", "updates.rs", "view.rs"] {
            let code = std::fs::read_to_string(source.join(file)).unwrap();
            for part in code.split("icon(\"").skip(1) {
                let name = part.split('"').next().unwrap();
                assert!(ICONS.with_borrow(|icons| icons.pictures.svg(name).is_some()), "{name}");
            }
        }
    }
}
