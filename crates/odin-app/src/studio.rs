use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use egui::epaint::{Vertex, WHITE_UV};
use egui::{
    Align, Align2, Button, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Frame, Grid, Id, Image, Key, Label, Layout, Margin, Mesh, Modal, Modifiers, Order, Painter, Pos2, Rect, Response,
    RichText, ScrollArea, Sense, Shape, Slider, Stroke, StrokeKind, TextEdit, TextureHandle, TextureId, TextureOptions, Ui, UiBuilder, pos2, vec2,
};
use odin_lang::{t, tf};
use odin_mods::{
    About, Appearance, Backdrop, ColorPart, Density, EXTENSION, Edge, Font, History, LookSettings, Mod, Package, Picture, Place, Readability, Shelf, Shown, Side, SideItem, TabLayout, TabMark, TabState,
    TabStyle, Tool, Trouble, Wallpaper, Words, color_text, file_name, parse_color,
};
use odin_sounds::SoundSettings;

use crate::browser::{Action, Browser, Page};
use crate::draw;
use crate::fonts;
use crate::frame::{take_bottom, take_left, take_right, take_top};
use crate::settings::Settings;
use crate::theme::{Look, blend, color};
use crate::view::{field, line, quiet_button, section, slide, switch};

const WIDEST: f32 = 1240.0;
const LARGEST_PICTURE: u32 = 2560;
const LARGEST_FILE: u64 = 64 << 20;
const SMALL_PICTURE: u32 = 480;
const MODEL: f32 = 392.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Builder,
    Mods,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Layout,
    Colours,
    Background,
    Shape,
    Start,
    Sounds,
}

const PARTS: [(Part, &str); 6] = [
    (Part::Layout, "Layout"),
    (Part::Colours, "Colours"),
    (Part::Background, "Background"),
    (Part::Shape, "Shape"),
    (Part::Start, "Start page"),
    (Part::Sounds, "Sounds"),
];

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Bar {
    Tabs,
    Tool,
    Marks,
    Side,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Piece {
    Tool(Tool),
    Side(SideItem),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thing {
    Bar(Bar),
    Piece(Piece),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Edge(TabLayout),
    Off,
    Before(Option<Piece>, [Pos2; 2]),
}

#[derive(Default)]
struct Drawn {
    bars: Vec<(Bar, Rect)>,
    pieces: Vec<(Piece, Rect)>,
    grips: Vec<(Bar, Pos2)>,
}

type Pictures = [Option<TextureHandle>; 2];

struct Offer {
    package: Package,
    pictures: Pictures,
    replaces: Option<String>,
}

enum Dialog {
    Save(About),
    Rename(String, About),
    Info(String),
    Remove(String),
    Offer(Box<Offer>),
}

struct Hung {
    of: Option<String>,
    stamp: u64,
    picture: Option<TextureHandle>,
}

#[derive(Default)]
pub struct State {
    view: View,
    part: Part,
    history: History<(Appearance, SoundSettings)>,
    stepping: bool,
    dialog: Option<Dialog>,
    fresh: bool,
    busy: bool,
    shelf_changes: u64,
    small: HashMap<(String, bool, u64), Option<TextureHandle>>,
    hung: [Option<Hung>; 2],
    ground: Option<(odin_mods::Look, Rect, Arc<Mesh>)>,
    drag: Option<Thing>,
    hex: Option<(ColorPart, String)>,
    spots: BTreeMap<String, [f32; 2]>,
}

impl Bar {
    fn name(self) -> &'static str {
        match self {
            Self::Tabs => "Tabs",
            Self::Tool => "Toolbar",
            Self::Marks => "Bookmarks bar",
            Self::Side => "Sidebar",
        }
    }

    fn icon(self) -> &'static str {
        if self == Self::Marks { "bookmark" } else { "panel-left" }
    }

    fn can_go(self) -> bool {
        matches!(self, Self::Marks | Self::Side)
    }

    fn fits(self, edge: TabLayout) -> bool {
        match self {
            Self::Tabs => true,
            Self::Tool | Self::Marks => matches!(edge, TabLayout::Top | TabLayout::Bottom),
            Self::Side => matches!(edge, TabLayout::Left | TabLayout::Right),
        }
    }

    fn put(self, look: &mut LookSettings, edge: TabLayout) {
        let along = if edge == TabLayout::Bottom { Edge::Bottom } else { Edge::Top };
        match self {
            Self::Tabs => look.tab_layout = edge,
            Self::Tool => look.toolbar_place = along,
            Self::Marks => {
                look.marks_place = along;
                look.bookmarks_bar = true;
            }
            Self::Side => {
                look.sidebar_side = if edge == TabLayout::Right { Side::Right } else { Side::Left };
                look.sidebar_visible = true;
            }
        }
    }

    fn show(self, look: &mut LookSettings, on: bool) {
        match self {
            Self::Marks => look.bookmarks_bar = on,
            Self::Side => look.sidebar_visible = on,
            Self::Tabs | Self::Tool => {}
        }
    }
}

impl Piece {
    fn name(self) -> &'static str {
        match self {
            Self::Tool(tool) => tool.label(),
            Self::Side(item) => item.label(),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Tool(tool) => match tool {
                Tool::Back => "arrow-left",
                Tool::Forward => "arrow-right",
                Tool::Reload => "rotate-cw",
                Tool::Home => "house",
                Tool::Workspace => "type",
                Tool::Address => "search",
                Tool::Player => "music",
                Tool::Extensions => "puzzle",
                Tool::Downloads => "download",
                Tool::Cleaner => "brush-cleaning",
                Tool::Menu => "menu",
            },
            Self::Side(item) => match item {
                SideItem::Workspaces => "briefcase",
                SideItem::Panels => "globe",
                SideItem::Space => "move",
                SideItem::Player => "music",
                SideItem::Bookmarks => "bookmark",
                SideItem::History => "history",
                SideItem::Downloads => "download",
                SideItem::Control => "gauge",
                SideItem::Cleaner => "brush-cleaning",
                SideItem::Settings => "settings",
            },
        }
    }

    fn switch(self, look: &mut LookSettings) -> Option<&mut bool> {
        let (bar, items) = (&mut look.toolbar, &mut look.sidebar_items);
        Some(match self {
            Self::Tool(tool) => match tool {
                Tool::Back | Tool::Forward | Tool::Address => return None,
                Tool::Reload => &mut bar.reload,
                Tool::Home => &mut bar.home,
                Tool::Workspace => &mut bar.workspace_name,
                Tool::Player => &mut bar.player,
                Tool::Extensions => &mut bar.extensions,
                Tool::Downloads => &mut bar.downloads,
                Tool::Cleaner => &mut bar.cleaner,
                Tool::Menu => &mut bar.menu,
            },
            Self::Side(item) => match item {
                SideItem::Space => return None,
                SideItem::Workspaces => &mut items.workspaces,
                SideItem::Panels => &mut items.panels,
                SideItem::Player => &mut items.player,
                SideItem::Bookmarks => &mut items.bookmarks,
                SideItem::History => &mut items.history,
                SideItem::Downloads => &mut items.downloads,
                SideItem::Control => &mut items.control,
                SideItem::Cleaner => &mut items.cleaner,
                SideItem::Settings => &mut items.settings,
            },
        })
    }

    fn is_shown(self, look: &LookSettings) -> bool {
        match self {
            Self::Tool(tool) => look.shows_tool(tool),
            Self::Side(item) => look.shows_side_item(item),
        }
    }

    fn in_toolbar(self) -> bool {
        matches!(self, Self::Tool(_))
    }
}

fn pieces(look: &LookSettings, toolbar: bool) -> Vec<Piece> {
    if toolbar { look.toolbar_order.iter().copied().map(Piece::Tool).collect() } else { look.sidebar_order.iter().copied().map(Piece::Side).collect() }
}

fn visible(look: &LookSettings, toolbar: bool) -> Vec<Piece> {
    pieces(look, toolbar).into_iter().filter(|piece| piece.is_shown(look)).collect()
}

fn put_piece(look: &mut LookSettings, piece: Piece, before: Option<Piece>) {
    let toolbar = piece.in_toolbar();
    let last = visible(look, toolbar).into_iter().rfind(|other| *other != piece);
    let mut order = pieces(look, toolbar);
    order.retain(|other| *other != piece);
    let place = |one: Piece| order.iter().position(|other| *other == one);
    let at = match before {
        Some(before) => place(before),
        None => last.and_then(place).map(|at| at + 1),
    };
    order.insert(at.unwrap_or(order.len()), piece);
    look.toolbar_order = if toolbar { order.iter().filter_map(|piece| if let Piece::Tool(tool) = piece { Some(*tool) } else { None }).collect() } else { look.toolbar_order.clone() };
    look.sidebar_order = if toolbar { look.sidebar_order.clone() } else { order.iter().filter_map(|piece| if let Piece::Side(item) = piece { Some(*item) } else { None }).collect() };
    if let Some(on) = piece.switch(look) {
        *on = true;
    }
}

fn move_piece(look: &mut LookSettings, piece: Piece, later: bool) {
    let all = visible(look, piece.in_toolbar());
    let Some(at) = all.iter().position(|other| *other == piece) else {
        return;
    };
    if later && at + 1 < all.len() {
        put_piece(look, piece, all.get(at + 2).copied());
    } else if !later && at > 0 {
        put_piece(look, piece, Some(all[at - 1]));
    }
}

fn target(thing: Thing, at: Pos2, model: Rect, drawer: Rect, drawn: &Drawn, look: &mut LookSettings) -> Option<Target> {
    match thing {
        Thing::Bar(bar) => {
            if drawer.contains(at) {
                return bar.can_go().then_some(Target::Off);
            }
            let size = model.size();
            let far = [
                (TabLayout::Left, (at.x - model.min.x) / size.x),
                (TabLayout::Right, (model.max.x - at.x) / size.x),
                (TabLayout::Top, (at.y - model.min.y) / size.y),
                (TabLayout::Bottom, (model.max.y - at.y) / size.y),
            ];
            if far.iter().any(|(_, far)| *far < -0.15) {
                return None;
            }
            far.into_iter().filter(|(edge, _)| bar.fits(*edge)).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(edge, _)| Target::Edge(edge))
        }
        Thing::Piece(piece) => {
            if drawer.contains(at) {
                return piece.switch(look).is_some().then_some(Target::Off);
            }
            if !model.contains(at) {
                return None;
            }
            let across = piece.in_toolbar();
            let others: Vec<(Piece, Rect)> = drawn.pieces.iter().copied().filter(|(other, _)| other.in_toolbar() == across && *other != piece).collect();
            let next = others.iter().find(|(_, place)| if across { at.x < place.center().x } else { at.y < place.center().y });
            let place = next.or(others.last())?.1;
            let mark = match (across, next.is_some()) {
                (true, true) => [place.left_top(), place.left_bottom()],
                (true, false) => [place.right_top(), place.right_bottom()],
                (false, true) => [place.left_top(), place.right_top()],
                (false, false) => [place.left_bottom(), place.right_bottom()],
            };
            Some(Target::Before(next.map(|(piece, _)| *piece), mark))
        }
    }
}

fn apply(look: &mut LookSettings, thing: Thing, target: Target) {
    match (thing, target) {
        (Thing::Bar(bar), Target::Edge(edge)) => bar.put(look, edge),
        (Thing::Bar(bar), Target::Off) => bar.show(look, false),
        (Thing::Piece(piece), Target::Before(before, _)) => put_piece(look, piece, before),
        (Thing::Piece(piece), Target::Off) => {
            if let Some(on) = piece.switch(look) {
                *on = false;
            }
        }
        _ => {}
    }
}

fn decode(bytes: &[u8], most: u32) -> Option<ColorImage> {
    let mut picture = image::load_from_memory(bytes).ok()?;
    if picture.width().max(picture.height()) > most {
        picture = picture.resize(most, most, image::imageops::FilterType::Triangle);
    }
    let picture = picture.into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], picture.as_raw()))
}

fn file_of(place: Place) -> &'static str {
    match place {
        Place::Wallpaper => "wallpaper.img",
        Place::Backdrop => "backdrop.img",
    }
}

fn cover(picture: &TextureHandle, area: Rect) -> Rect {
    let size = picture.size_vec2();
    Rect::from_center_size(pos2(0.5, 0.5), area.size() / (area.width() / size.x).max(area.height() / size.y) / size)
}

fn ground_mesh(look: &odin_mods::Look, area: Rect) -> Mesh {
    const ACROSS: u32 = 32;
    const DOWN: u32 = 20;
    let mut mesh = Mesh::default();
    for row in 0..=DOWN {
        for column in 0..=ACROSS {
            let at = vec2(area.width() * column as f32 / ACROSS as f32, area.height() * row as f32 / DOWN as f32);
            mesh.colored_vertex(area.min + at, color(look.ground([at.x, at.y], [area.width(), area.height()])));
            if row > 0 && column > 0 {
                let here = row * (ACROSS + 1) + column;
                let above = here - ACROSS - 1;
                mesh.add_triangle(above - 1, above, here - 1);
                mesh.add_triangle(above, here - 1, here);
            }
        }
    }
    mesh
}

pub fn icon_button(ui: &mut Ui, look: &Look, icon: &str, hint: &str, enabled: bool) -> Response {
    let (place, response) = ui.allocate_exact_size(vec2(28.0, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && response.hovered() {
        ui.painter().rect_filled(place, look.small_corners(), look.hover);
    }
    let tone = if !enabled { look.quiet.gamma_multiply(0.45) } else if response.hovered() { look.ink } else { look.quiet };
    draw::icon(ui.painter(), icon, place.center(), 15.0, tone);
    crate::view::ring(ui, look, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, hint));
    response.on_hover_text(hint)
}

fn primary(ui: &mut Ui, look: &Look, text: &str) -> Response {
    ui.add(Button::new(RichText::new(text).color(look.on_accent)).fill(look.accent).min_size(vec2(0.0, 30.0)))
}

fn plain(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).min_size(vec2(0.0, 30.0)))
}

fn note(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(Label::new(RichText::new(text).color(look.quiet)).wrap());
}

fn named_row(ui: &mut Ui, look: &Look, title: &str, about: &str, room: f32, add: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    ui.horizontal(|ui| {
        let room = (width - room).max(80.0);
        if about.is_empty() {
            let text = egui::WidgetText::from(title).into_galley(ui, Some(egui::TextWrapMode::Wrap), room, egui::TextStyle::Body);
            let (place, _) = ui.allocate_exact_size(vec2(room, text.size().y.max(30.0)), Sense::hover());
            ui.painter().galley(pos2(place.min.x, place.center().y - text.size().y / 2.0), text, look.ink);
        } else {
            ui.vertical(|ui| {
                ui.set_width(room);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(Label::new(title).wrap());
                note(ui, look, about);
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

fn words(words: Words) -> String {
    match words {
        Words::Key(key) => t(key).to_owned(),
        Words::Own(text) => text.to_owned(),
    }
}

fn size_text(bytes: usize) -> String {
    let (count, digits, unit) = odin_cleaner::size_parts(bytes as u64);
    format!("{count:.digits$} {}", t(unit))
}

impl Browser {
    pub fn mark_spot(&mut self, name: &str, response: &Response) {
        if self.test {
            let at = response.rect.center();
            self.features.studio.spots.insert(name.to_owned(), [at.x, at.y]);
        }
    }

    pub fn pick_path(&mut self, title: &str, (kind, endings): (&str, &[&str]), save_as: Option<String>, job: impl FnOnce(&mut Browser, PathBuf) + Send + 'static) {
        if let Some(path) = self.test_files.take().and_then(|paths| paths.into_iter().next()) {
            job(self, path);
            return;
        }
        if self.test {
            return;
        }
        let dialog = rfd::FileDialog::new().set_parent(&*self.window).set_title(title).add_filter(kind, endings);
        let later = self.later();
        std::thread::spawn(move || {
            let path = match save_as {
                Some(name) => dialog.set_file_name(name).save_file(),
                None => dialog.pick_file(),
            };
            if let Some(path) = path {
                later(Box::new(move |browser| job(browser, path)));
            }
        });
    }

    fn refuses_in_private(&mut self) -> bool {
        if self.private {
            self.tell_user(t("A private window keeps nothing on this computer. Do this in a normal window.").to_owned());
        }
        self.private
    }

    pub fn choose_picture(&mut self, place: Place) {
        if self.refuses_in_private() {
            return;
        }
        let title = if place == Place::Wallpaper { t("Choose a picture for the start page") } else { t("Choose a picture for the window") };
        self.pick_path(title, (t("Pictures"), &["jpg", "jpeg", "png", "webp"]), None, move |browser, path| browser.keep_picture(place, path));
    }

    fn keep_picture(&mut self, place: Place, path: PathBuf) {
        let (later, target) = (self.later(), self.folder(file_of(place)));
        std::thread::spawn(move || {
            let fits = std::fs::metadata(&path).is_ok_and(|file| file.len() <= LARGEST_FILE);
            let picture = fits.then(|| std::fs::read(path).ok()).flatten().filter(|bytes| image::load_from_memory(bytes).is_ok());
            let kept = picture.ok_or(odin_keep::Trouble::Unreadable).and_then(|bytes| odin_keep::file::write(&target, &bytes).map_err(|_| odin_keep::Trouble::NotWritten));
            later(Box::new(move |browser| {
                if let Err(trouble) = kept {
                    browser.tell_user(trouble.message(t));
                    return;
                }
                let mut settings = browser.settings.clone();
                settings.appearance.use_own_picture(&browser.shelf.switched_on(&browser.settings.appearance.own.mods), place);
                let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |time| time.as_millis() as u64);
                match place {
                    Place::Wallpaper => settings.wallpaper_stamp = stamp,
                    Place::Backdrop => settings.backdrop_stamp = stamp,
                }
                browser.act(Action::Change(settings));
            }));
        });
    }

    pub fn picture_of(&mut self, place: Place) -> Option<TextureHandle> {
        let slot = usize::from(place == Place::Backdrop);
        let (of, own_stamp) = match place {
            Place::Wallpaper => (&self.worn.wallpaper_of, self.settings.wallpaper_stamp),
            Place::Backdrop => (&self.worn.backdrop_of, self.settings.backdrop_stamp),
        };
        let stamp = if of.is_some() { self.features.studio.shelf_changes } else { own_stamp };
        if let Some(hung) = &self.features.studio.hung[slot]
            && hung.of == *of
            && hung.stamp == stamp
        {
            return hung.picture.clone();
        }
        let of = of.clone();
        let old = self.features.studio.hung[slot].take().and_then(|hung| hung.picture);
        self.features.studio.hung[slot] = Some(Hung { of: of.clone(), stamp, picture: old.clone() });
        let (later, path) = (self.later(), self.folder(file_of(place)));
        let shelf = of.is_some().then(|| self.shelf.clone());
        std::thread::spawn(move || {
            let bytes = match (&of, shelf) {
                (Some(id), Some(shelf)) => shelf.picture(id, place).map(|picture| picture.bytes().to_vec()),
                _ => std::fs::read(path).ok(),
            };
            let picture = bytes.and_then(|bytes| decode(&bytes, LARGEST_PICTURE));
            later(Box::new(move |browser| {
                let texture = picture.and_then(|picture| browser.texture("picture", picture));
                if let Some(hung) = &mut browser.features.studio.hung[slot]
                    && hung.of == of
                    && hung.stamp == stamp
                {
                    hung.picture = texture;
                    browser.window.request_redraw();
                }
            }));
        });
        old
    }

    fn texture(&self, name: &str, picture: ColorImage) -> Option<TextureHandle> {
        self.egui.as_ref().map(|egui| egui.egui_ctx.load_texture(name, picture, TextureOptions::LINEAR))
    }

    pub fn look_changed(&mut self, before: &Settings) {
        let stepping = std::mem::take(&mut self.features.studio.stepping);
        let worn = before.appearance.worn(&self.shelf.switched_on(&before.appearance.own.mods)).look;
        let mut changed = worn.changed(&self.worn.look);
        if before.sounds != self.settings.sounds && self.tab().page == Page::Studio {
            changed.push("sounds");
        }
        if changed.is_empty() && before.appearance != self.settings.appearance {
            changed.push("mods");
        }
        if !stepping {
            self.features.studio.history.record((before.appearance.clone(), before.sounds), &changed, Instant::now());
        }
        if self.worn.look.wallpaper != Wallpaper::Image {
            self.features.studio.hung[0] = None;
        }
        if self.worn.look.backdrop != Backdrop::Image {
            self.features.studio.hung[1] = None;
        }
    }

    fn step_look(&mut self, back: bool) {
        let now = (self.settings.appearance.clone(), self.settings.sounds);
        let history = &mut self.features.studio.history;
        let found = if back { history.undo(now) } else { history.redo(now) };
        if let Ok((appearance, sounds)) = found {
            self.features.studio.stepping = true;
            self.act(Action::Change(Settings { appearance, sounds, ..self.settings.clone() }));
        }
    }

    pub fn turn_mods_off(&mut self) {
        let mut settings = self.settings.clone();
        let on = self.shelf.switched_on(&settings.appearance.own.mods).last().map(|found| words(found.title()));
        if let Some(name) = on {
            settings.appearance.turn_all_off();
            self.act(Action::Change(settings));
            self.tell_user(tf("{name} is off. The look from before is back.", &[("name", &name)]));
        }
    }

    pub fn draw_backdrop(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        match look.whole.backdrop {
            Backdrop::None => {}
            Backdrop::Glow | Backdrop::Gradient => {
                let kept = self.features.studio.ground.take().filter(|(made_for, place, _)| *made_for == look.whole && *place == area);
                let ground = kept.unwrap_or_else(|| (look.whole, area, Arc::new(ground_mesh(&look.whole, area))));
                ui.painter().add(Shape::Mesh(ground.2.clone()));
                self.features.studio.ground = Some(ground);
            }
            Backdrop::Image => {
                if let Some(picture) = self.picture_of(Place::Backdrop) {
                    ui.painter().image(picture.id(), area, cover(&picture, area), Color32::WHITE);
                    ui.painter().rect_filled(area, 0.0, look.base.gamma_multiply(look.whole.backdrop_veil));
                }
            }
        }
    }

    pub fn round_off_picture(&mut self, painter: &Painter, whole: Rect, area: Rect, radius: f32) -> bool {
        if self.look.whole.backdrop != Backdrop::Image {
            return false;
        }
        let Some(picture) = self.picture_of(Place::Backdrop) else {
            return false;
        };
        let part = cover(&picture, whole);
        let shown = |at: Pos2| part.min + (at - whole.min) / whole.size() * part.size();
        let veil = self.look.base.gamma_multiply(self.look.whole.backdrop_veil);
        for (texture, tone) in [(picture.id(), Color32::WHITE), (TextureId::default(), veil)] {
            let uv = |at| if texture == TextureId::default() { WHITE_UV } else { shown(at) };
            for (corner, center, arc) in draw::corners(area, radius) {
                let mut mesh = Mesh::with_texture(texture);
                let edge = arc.len() as u32;
                mesh.vertices.push(Vertex { pos: corner, uv: uv(corner), color: tone });
                mesh.vertices.extend(arc.iter().map(|at| Vertex { pos: *at, uv: uv(*at), color: tone }));
                mesh.vertices.extend(arc.iter().map(|at| {
                    let inner = *at + (center - *at).normalized();
                    Vertex { pos: inner, uv: uv(inner), color: Color32::TRANSPARENT }
                }));
                for step in 1..edge {
                    mesh.add_triangle(0, step, step + 1);
                    mesh.add_triangle(step, step + 1, step + edge);
                    mesh.add_triangle(step + 1, step + edge, step + edge + 1);
                }
                painter.add(mesh);
            }
        }
        true
    }

    fn on_shelf<T: Send + 'static>(&mut self, job: impl FnOnce(&mut Shelf) -> Result<T, Trouble> + Send + 'static, done: impl FnOnce(&mut Browser, T) + Send + 'static) {
        if std::mem::replace(&mut self.features.studio.busy, true) {
            return;
        }
        let (mut shelf, later) = (self.shelf.clone(), self.later());
        std::thread::spawn(move || {
            let result = job(&mut shelf);
            later(Box::new(move |browser| {
                browser.features.studio.busy = false;
                match result {
                    Ok(value) => {
                        browser.shelf = shelf;
                        browser.features.studio.shelf_changes += 1;
                        browser.features.studio.small.clear();
                        browser.dress();
                        done(browser, value);
                    }
                    Err(trouble) => browser.tell_user(t(trouble.text()).to_owned()),
                }
                browser.window.request_redraw();
            }));
        });
    }

    fn save_look(&mut self, about: About) {
        let (worn, sounds) = (self.worn.clone(), crate::sounds::pack_for_mods(self.pack()));
        let files = [Place::Wallpaper, Place::Backdrop].map(|place| self.folder(file_of(place)));
        self.on_shelf(
            move |shelf| {
                let own = |path: &Path| std::fs::read(path).map_err(|_| Trouble::Unreadable).and_then(|bytes| Picture::from_photo(&bytes));
                let find = |on: bool, of: &Option<String>, place, path: &Path| match (on, of) {
                    (false, _) => Ok(None),
                    (true, Some(id)) => Ok(shelf.picture(id, place)),
                    (true, None) => own(path).map(Some),
                };
                let wallpaper = find(worn.look.wallpaper == Wallpaper::Image, &worn.wallpaper_of, Place::Wallpaper, &files[0])?;
                let backdrop = find(worn.look.backdrop == Backdrop::Image, &worn.backdrop_of, Place::Backdrop, &files[1])?;
                shelf.add(Package::from_look(&about, &worn, sounds, wallpaper, backdrop))
            },
            |browser, _| {
                browser.features.studio.dialog = None;
                browser.tell_user(t("Saved. The mod is among yours.").to_owned());
            },
        );
    }

    fn import(&mut self) {
        if !self.refuses_in_private() {
            self.pick_path(t("Choose a mod"), (t("Mods of Odin"), &[EXTENSION, "json"]), None, |browser, path| browser.offer(path));
        }
    }

    fn offer(&mut self, path: PathBuf) {
        let later = self.later();
        std::thread::spawn(move || {
            let read = Package::open(&path).map(|package| {
                let small = [Place::Wallpaper, Place::Backdrop].map(|place| package.picture(place).and_then(|picture| decode(picture.bytes(), SMALL_PICTURE)));
                (package, small)
            });
            later(Box::new(move |browser| match read {
                Ok((package, small)) => {
                    let pictures = small.map(|picture| picture.and_then(|picture| browser.texture("mod", picture)));
                    let replaces = browser.shelf.replaced_by(&package).map(|found| words(found.title()));
                    browser.open_dialog(Dialog::Offer(Box::new(Offer { package, pictures, replaces })));
                }
                Err(trouble) => browser.tell_user(t(trouble.text()).to_owned()),
            }));
        });
    }

    fn add_mod(&mut self, package: Package, turn_on: bool) {
        let name = words(package.info().title());
        self.on_shelf(
            move |shelf| shelf.add(package),
            move |browser, id| {
                browser.features.studio.dialog = None;
                browser.features.studio.view = View::Mods;
                if turn_on {
                    browser.turn_mod(&id, true);
                } else {
                    browser.tell_user(tf("{name} is among your mods.", &[("name", &name)]));
                }
            },
        );
    }

    fn turn_mod(&mut self, id: &str, on: bool) {
        let Some(name) = self.shelf.find(id).map(|found| words(found.title())) else {
            return;
        };
        let mut settings = self.settings.clone();
        settings.appearance.turn(id, on);
        self.act(Action::Change(settings));
        let text = if on { "{name} is on." } else { "{name} is off. The look from before is back." };
        self.tell_user(tf(text, &[("name", &name)]));
    }

    fn remove_mod(&mut self, id: String) {
        let gone = id.clone();
        self.on_shelf(
            move |shelf| shelf.remove(&id),
            move |browser, ()| {
                browser.features.studio.dialog = None;
                if browser.settings.appearance.own.mods.contains(&gone) {
                    let mut settings = browser.settings.clone();
                    settings.appearance.turn(&gone, false);
                    browser.act(Action::Change(settings));
                }
            },
        );
    }

    fn export_mod(&mut self, id: String) {
        let Some(name) = self.shelf.find(&id).map(|found| file_name(&words(found.title()))) else {
            return;
        };
        self.pick_path(t("Save the mod to a file"), (t("Mods of Odin"), &[EXTENSION]), Some(name), move |browser, path| {
            let (shelf, later) = (browser.shelf.clone(), browser.later());
            std::thread::spawn(move || {
                let result = shelf.export(&id, &path);
                later(Box::new(move |browser| {
                    browser.tell_user(match result {
                        Ok(()) => t("Saved to a file.").to_owned(),
                        Err(trouble) => t(trouble.text()).to_owned(),
                    });
                }));
            });
        });
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        self.features.studio.dialog = Some(dialog);
        self.features.studio.fresh = true;
        self.window.request_redraw();
    }

    fn small_pictures(&mut self, found: &Mod) -> Pictures {
        [Place::Wallpaper, Place::Backdrop].map(|place| {
            let backdrop = place == Place::Backdrop;
            if (if backdrop { found.backdrop_size } else { found.wallpaper_size }) == 0 {
                return None;
            }
            let key = (found.id.clone(), backdrop, self.features.studio.shelf_changes);
            if let Some(picture) = self.features.studio.small.get(&key) {
                return picture.clone();
            }
            self.features.studio.small.insert(key.clone(), None);
            let (shelf, later) = (self.shelf.clone(), self.later());
            std::thread::spawn(move || {
                if let Some(picture) = shelf.picture(&key.0, place).and_then(|picture| decode(picture.bytes(), SMALL_PICTURE)) {
                    later(Box::new(move |browser| {
                        let texture = browser.texture("mod", picture);
                        if browser.features.studio.shelf_changes == key.2 {
                            browser.features.studio.small.insert(key, texture);
                        }
                        browser.window.request_redraw();
                    }));
                }
            });
            None
        })
    }

    fn paint_tab(&self, ui: &Ui, place: Rect, look: &Look, k: f32, title: &str, active: bool) {
        let paint = look.whole.tab(if active { TabState::Active } else { TabState::Idle }, false);
        if let Some(fill) = paint.fill {
            ui.painter().rect_filled(place, (look.shape.tab_corners * 0.6 * k).min(place.height() / 2.0), color(fill.color).gamma_multiply(fill.opacity));
        }
        match paint.mark {
            TabMark::None => {}
            TabMark::Beside => {
                ui.painter().rect_filled(Rect::from_center_size(pos2(place.min.x + k, place.center().y), vec2(2.0 * k, place.height() * 0.4)), k, look.accent);
            }
            TabMark::Below => {
                ui.painter().rect_filled(Rect::from_min_max(pos2(place.min.x + 6.0 * k, place.max.y - 1.5 * k), pos2(place.max.x - 6.0 * k, place.max.y)), 0.0, look.accent);
            }
        }
        let ink = color(paint.ink).gamma_multiply(paint.opacity);
        ui.painter().circle_filled(pos2(place.min.x + 11.0 * k, place.center().y), 3.5 * k, ink.gamma_multiply(0.55));
        let text = small_text(ui, title, 10.5 * k, ink, place.width() - 26.0 * k);
        ui.painter().galley(pos2(place.min.x + 19.0 * k, place.center().y - text.size().y / 2.0), text, ink);
    }

    fn paint_mark(&self, ui: &Ui, center: Pos2, size: f32, tone: Color32) {
        if let Some((small, large)) = &self.marks {
            let place = Rect::from_center_size(center, vec2(size, size));
            draw::mark(ui, if size > 40.0 { large } else { small }, place, tone);
        }
    }

    fn paint_window(&self, ui: &Ui, area: Rect, worn: &LookSettings, look: &Look, k: f32, pictures: &Pictures, grips: bool) -> Drawn {
        let painter = ui.painter();
        let shape = look.shape;
        let mut drawn = Drawn::default();
        painter.rect_filled(area, 0.0, look.base);
        match (look.whole.backdrop, &pictures[1]) {
            (Backdrop::Glow | Backdrop::Gradient, _) => {
                painter.add(ground_mesh(&look.whole, area));
            }
            (Backdrop::Image, Some(picture)) => {
                painter.image(picture.id(), area, cover(picture, area), Color32::WHITE);
                painter.rect_filled(area, 0.0, look.base.gamma_multiply(look.whole.backdrop_veil));
            }
            _ => {}
        }
        let mut rest = area;
        let title = take_top(&mut rest, 20.0 * k);
        for (step, name) in ["x", "square", "minus"].into_iter().enumerate() {
            draw::icon(painter, name, pos2(title.max.x - (14.0 + 20.0 * step as f32) * k, title.center().y), 9.0 * k, look.quiet);
        }

        let grip = if grips { 12.0 * k } else { 0.0 };
        let left = worn.sidebar_side == Side::Left;
        if worn.sidebar_visible {
            let side = if left { take_left(&mut rest, 34.0 * k) } else { take_right(&mut rest, 34.0 * k) };
            drawn.bars.push((Bar::Side, side));
            drawn.grips.push((Bar::Side, pos2(side.center().x, side.min.y + 4.0 * k)));
            if let Some(logo) = &self.logo {
                let center = pos2(side.center().x, side.min.y + grip * 0.7 + 12.0 * k);
                draw::mark(ui, logo, Rect::from_center_size(center, vec2(19.0 * k, 19.0 * k)), Color32::WHITE);
            }
            let step = 22.0 * k * shape.density;
            let shown = visible(worn, false);
            let panels: Vec<_> = self.settings.panels.iter().take(4).collect();
            let count = |piece: &Piece| match piece {
                Piece::Side(SideItem::Workspaces) => 2,
                Piece::Side(SideItem::Panels) => panels.len().max(1),
                Piece::Side(SideItem::Space) => 0,
                _ => 1,
            };
            let taken: f32 = shown.iter().map(|piece| count(piece) as f32 * step).sum();
            let mut at = side.min.y + grip * 0.7 + 25.0 * k;
            let free = (side.max.y - 5.0 * k - at - taken).max(12.0 * k);
            for piece in shown {
                let height = if piece == Piece::Side(SideItem::Space) { free } else { count(&piece) as f32 * step };
                let place = Rect::from_min_size(pos2(side.center().x - 13.0 * k, at), vec2(26.0 * k, height));
                at += height;
                if place.max.y > side.max.y + 1.0 {
                    break;
                }
                drawn.pieces.push((piece, place));
                for slot in 0..count(&piece) {
                    let center = pos2(place.center().x, place.min.y + (slot as f32 + 0.5) * step);
                    let own = panels.get(slot).and_then(|panel| panel.icon.as_deref()).filter(|_| piece == Piece::Side(SideItem::Panels)).map(|icon| format!("brand:{icon}"));
                    let icon = match (&own, piece) {
                        (Some(own), _) if draw::has_brand(&own[6..]) => own,
                        (_, Piece::Side(SideItem::Workspaces)) if slot == 0 => "house",
                        _ => piece.icon(),
                    };
                    draw::icon(painter, icon, center, 13.0 * k, look.quiet);
                }
            }
        }

        let gap = shape.gap * 0.6 * k;
        let (tabs, tool, marks) = ((shape.tab_height * 0.62 + 5.0) * k, shape.toolbar_height * 0.64 * k, 17.0 * k);
        let (mut tab_row, mut tool_row, mut mark_row) = (None, None, None);
        if worn.tab_layout == TabLayout::Top {
            tab_row = Some(take_top(&mut rest, tabs));
        }
        if worn.toolbar_place == Edge::Top {
            tool_row = Some(take_top(&mut rest, tool));
        }
        if worn.bookmarks_bar && worn.marks_place == Edge::Top {
            mark_row = Some(take_top(&mut rest, marks));
        }
        if worn.tab_layout == TabLayout::Bottom {
            tab_row = Some(take_bottom(&mut rest, tabs));
        }
        if worn.toolbar_place == Edge::Bottom {
            tool_row = Some(take_bottom(&mut rest, tool));
        }
        if worn.bookmarks_bar && worn.marks_place == Edge::Bottom {
            mark_row = Some(take_bottom(&mut rest, marks));
        }
        let names = [t("Start page"), "Wikipedia", t("News")];
        let (tab_width, tab_height) = (shape.tab_width * 0.45 * k, shape.tab_height * 0.62 * k);
        if let Some(row) = tab_row {
            drawn.bars.push((Bar::Tabs, row));
            let between = shape.tab_gap * 0.6 * k;
            let width = tab_width.min((row.width() - grip - 40.0 * k) / 3.0 - between);
            drawn.grips.push((Bar::Tabs, pos2(row.min.x + gap.max(4.0 * k) + 4.0 * k, row.center().y)));
            let mut at = row.min.x + gap.max(4.0 * k) + grip;
            for (slot, name) in names.into_iter().enumerate() {
                self.paint_tab(ui, Rect::from_min_size(pos2(at, row.center().y - tab_height / 2.0), vec2(width, tab_height)), look, k, name, slot == 0);
                at += width + between;
            }
            draw::icon(painter, "plus", pos2(at + 10.0 * k, row.center().y), 11.0 * k, look.quiet);
        }
        if matches!(worn.tab_layout, TabLayout::Left | TabLayout::Right) {
            let width = tab_width + 10.0 * k;
            let column = if worn.tab_layout == TabLayout::Left { take_left(&mut rest, width) } else { take_right(&mut rest, width) };
            drawn.bars.push((Bar::Tabs, column));
            drawn.grips.push((Bar::Tabs, pos2(column.center().x, column.min.y + 5.0 * k)));
            let mut at = column.min.y + 3.0 * k + grip;
            for (slot, name) in names.into_iter().enumerate() {
                self.paint_tab(ui, Rect::from_min_size(pos2(column.min.x + 5.0 * k, at), vec2(tab_width, tab_height)), look, k, name, slot == 0);
                at += tab_height + shape.tab_gap.max(1.0) * 0.6 * k;
            }
            draw::icon(painter, "plus", pos2(column.min.x + 16.0 * k, at + 10.0 * k), 11.0 * k, look.quiet);
        }
        if let Some(row) = tool_row {
            drawn.bars.push((Bar::Tool, row));
            let shown = visible(worn, true);
            let name = small_text(ui, t("Personal"), 10.5 * k, look.quiet, 90.0 * k);
            let width = |piece: &Piece| match piece {
                Piece::Tool(Tool::Address) => 0.0,
                Piece::Tool(Tool::Workspace) => name.size().x + 10.0 * k,
                _ => 22.0 * k,
            };
            let edge = gap.max(4.0 * k);
            let address = (row.width() - grip - 2.0 * edge - shown.iter().map(width).sum::<f32>()).max(40.0 * k);
            drawn.grips.push((Bar::Tool, pos2(row.min.x + edge + 4.0 * k, row.center().y)));
            let mut at = row.min.x + edge + grip;
            for piece in shown {
                let wide = if piece == Piece::Tool(Tool::Address) { address } else { width(&piece) };
                let place = Rect::from_min_size(pos2(at, row.center().y - 10.0 * k), vec2(wide, 20.0 * k));
                at += wide;
                drawn.pieces.push((piece, place));
                match piece {
                    Piece::Tool(Tool::Address) => {
                        let field = place.shrink2(vec2(4.0 * k, 0.0));
                        painter.rect_filled(field, shape.address_corners * 0.6 * k, look.surface);
                        if shape.address_line > 0.0 {
                            painter.rect_filled(Rect::from_min_max(pos2(field.min.x, field.max.y - shape.address_line * 0.7 * k), field.max), 0.0, look.line);
                        }
                        draw::icon(painter, "search", pos2(field.min.x + 12.0 * k, field.center().y), 11.0 * k, look.quiet);
                        let text = small_text(ui, t("Search or enter an address"), 10.5 * k, look.quiet, field.width() - 28.0 * k);
                        painter.galley(pos2(field.min.x + 22.0 * k, field.center().y - text.size().y / 2.0), text, look.quiet);
                    }
                    Piece::Tool(Tool::Workspace) => {
                        painter.galley(place.center() - name.size() / 2.0, name.clone(), look.quiet);
                    }
                    Piece::Tool(Tool::Menu) => self.paint_mark(ui, place.center(), 14.0 * k, look.accent),
                    _ => draw::icon(painter, piece.icon(), place.center(), 13.0 * k, look.quiet),
                }
            }
        }
        if let Some(row) = mark_row {
            drawn.bars.push((Bar::Marks, row));
            drawn.grips.push((Bar::Marks, pos2(row.min.x + gap.max(4.0 * k) + 4.0 * k, row.center().y)));
            for step in 0..4 {
                let place = Rect::from_min_size(pos2(row.min.x + gap + grip + (8.0 + 56.0 * step as f32) * k, row.center().y - 2.5 * k), vec2(44.0, 5.0) * k);
                painter.rect_filled(place, 2.5 * k, look.quiet.gamma_multiply(0.4));
            }
        }

        if worn.tab_layout != TabLayout::Left && (!worn.sidebar_visible || !left) {
            rest.min.x += gap;
        }
        if worn.tab_layout != TabLayout::Right && (!worn.sidebar_visible || left) {
            rest.max.x -= gap;
        }
        rest.max.y -= gap;
        self.paint_start(ui, rest, worn, look, k, &pictures[0]);
        drawn
    }

    fn paint_start(&self, ui: &Ui, page: Rect, worn: &LookSettings, look: &Look, k: f32, picture: &Option<TextureHandle>) {
        let painter = ui.painter();
        let round = CornerRadius::same((look.shape.corners * 0.6 * k).round() as u8);
        painter.rect_filled(page, round, blend(look.base, look.surface, 0.4));
        match (worn.wallpaper, picture) {
            (Wallpaper::Eye, _) => {
                let size = page.height() * 0.78;
                self.paint_mark(ui, pos2(page.max.x - page.width() * 0.07 - size / 2.0, page.center().y), size.min(page.width() * 0.45), look.accent.gamma_multiply(0.5));
            }
            (Wallpaper::Ridges, _) => crate::start::draw_ridges(ui, page, look),
            (Wallpaper::Image, Some(picture)) => {
                Image::from_texture((picture.id(), page.size())).uv(cover(picture, page)).corner_radius(round).paint_at(ui, page);
                painter.rect_filled(page, round, look.base.gamma_multiply(look.whole.wallpaper_veil));
            }
            _ => {}
        }
        let left = page.min.x + page.width() * 0.08;
        let dial = match worn.dial_size {
            odin_mods::DialSize::Small => 26.0,
            odin_mods::DialSize::Medium => 34.0,
            odin_mods::DialSize::Large => 44.0,
        } * k;
        let (clock, search) = (if worn.show_clock { 42.0 * k } else { 0.0 }, if worn.show_search { 30.0 * k } else { 0.0 });
        let mut at = page.center().y - (clock + search + dial * 0.8) / 2.0;
        if worn.show_clock {
            let time = if worn.clock_24h { "09:41" } else { "9:41" };
            painter.text(pos2(left, at), Align2::LEFT_TOP, time, FontId::new(30.0 * k, fonts::display()), look.ink);
            at += clock;
        }
        let round = look.shape.corners * 0.6 * k;
        if worn.show_search {
            let field = Rect::from_min_size(pos2(left, at), vec2(page.width() * 0.42, 20.0 * k));
            painter.rect(field, round.min(10.0 * k), look.raised, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
            at += search;
        }
        for step in 0..4 {
            let tile = Rect::from_min_size(pos2(left + (dial + 6.0 * k) * step as f32, at), vec2(dial, dial * 0.8));
            painter.rect_filled(tile, round.min(dial * 0.4), look.raised);
        }
    }

    pub fn draw_studio(&mut self, ui: &mut Ui) {
        self.features.studio.spots.clear();
        let area = ui.max_rect();
        let width = (area.width() - 48.0).clamp(0.0, WIDEST);
        let left = area.center().x - width / 2.0;
        let mut settings = self.settings.clone();
        ui.spacing_mut().button_padding = vec2(12.0, 6.0);

        let head = Rect::from_min_size(pos2(left, area.min.y + 22.0), vec2(width, 40.0));
        let head = ui.scope_builder(UiBuilder::new().max_rect(head).id_salt("studio head"), |ui| self.draw_studio_head(ui, &mut settings)).response.rect;
        let body = Rect::from_min_max(pos2(left, head.max.y + 16.0), pos2(left + width + 14.0, area.max.y));
        match self.features.studio.view {
            View::Mods => {
                ui.scope_builder(UiBuilder::new().max_rect(body).id_salt("mods"), |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.draw_mods(ui, &mut settings));
                });
            }
            View::Builder => {
                let mut next = self.worn.look.clone();
                if width >= 860.0 {
                    let middle = left + width * 0.555;
                    for (first, place) in [(true, Rect::from_min_max(body.min, pos2(middle, body.max.y))), (false, Rect::from_min_max(pos2(middle + 24.0, body.min.y), body.max))] {
                        ui.scope_builder(UiBuilder::new().max_rect(place).id_salt(("bench", first)), |ui| {
                            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                                ui.set_width(place.width() - 14.0);
                                if first { self.draw_model(ui, &mut next, &mut settings) } else { self.draw_controls(ui, &mut next, &mut settings) }
                                ui.add_space(28.0);
                            });
                        });
                    }
                } else {
                    ui.scope_builder(UiBuilder::new().max_rect(body).id_salt("bench"), |ui| {
                        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                            ui.set_width(width);
                            self.draw_model(ui, &mut next, &mut settings);
                            ui.add_space(20.0);
                            self.draw_controls(ui, &mut next, &mut settings);
                            ui.add_space(28.0);
                        });
                    });
                }
                if next != self.worn.look {
                    self.change_worn(&mut settings, |look| *look = next);
                }
            }
        }
        self.draw_studio_dialog(ui);
        self.take_dropped(ui, area);
        if self.features.studio.dialog.is_none() && !ui.ctx().text_edit_focused() {
            let (back, forth) = ui.input_mut(|input| {
                let forth = input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) | input.consume_key(Modifiers::COMMAND, Key::Y);
                (input.consume_key(Modifiers::COMMAND, Key::Z), forth)
            });
            if back || forth {
                self.actions.push(Action::Do(Box::new(move |browser| browser.step_look(back))));
            }
        }
        if settings != self.settings {
            self.actions.push(Action::Change(settings));
        }
    }

    fn draw_studio_head(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t("Builder and mods")).font(FontId::new(26.0, fonts::strong())));
            ui.add_space(12.0);
            for (view, name) in [(View::Builder, t("Builder")), (View::Mods, t("Mods"))] {
                let button = ui.add(Button::new(name).selected(self.features.studio.view == view).min_size(vec2(0.0, 30.0)));
                self.mark_spot(&format!("view {view:?}"), &button);
                if button.clicked() {
                    self.features.studio.view = view;
                }
            }
            ui.add_space(12.0);
            let history = &self.features.studio.history;
            for (back, can, icon, name, keys) in [(true, history.can_undo(), "undo-2", t("Undo"), "Ctrl+Z"), (false, history.can_redo(), "redo-2", t("Redo"), "Ctrl+Y")] {
                let button = icon_button(ui, &look, icon, &format!("{name} ({keys})"), can);
                self.mark_spot(if back { "undo" } else { "redo" }, &button);
                if button.clicked() {
                    self.actions.push(Action::Do(Box::new(move |browser| browser.step_look(back))));
                }
            }
            let reset = plain(ui, t("Reset"));
            self.mark_spot("reset", &reset);
            if reset.clicked() {
                settings.appearance.reset();
                self.tell_user(t("The look is as it was in the beginning. Undo brings yours back.").to_owned());
            }
            let save = primary(ui, &look, t("Save as a mod"));
            self.mark_spot("save", &save);
            if save.clicked() && !self.refuses_in_private() {
                self.open_dialog(Dialog::Save(About::default()));
            }
        });
    }

    fn draw_model(&mut self, ui: &mut Ui, next: &mut LookSettings, settings: &mut Settings) {
        let look = self.look;
        let on: Vec<(String, String)> = self.shelf.switched_on(&self.settings.appearance.own.mods).iter().map(|found| (found.id.clone(), words(found.title()))).collect();
        for (id, name) in on {
            self.fonts.for_text(ui.ctx(), &name);
            Frame::new().fill(look.tint).corner_radius(look.corners()).inner_margin(Margin::symmetric(13, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if quiet_button(ui, t("Turn off")) {
                            settings.appearance.turn(&id, false);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(Label::new(tf("{name} is on. Turning it off brings back the look from before it.", &[("name", &name)])).wrap());
                        });
                    });
                });
            });
            ui.add_space(4.0);
        }

        let width = ui.available_width();
        let (model, _) = ui.allocate_exact_size(vec2(width, MODEL.min(width * 0.68)), Sense::hover());
        let pictures = [Place::Wallpaper, Place::Backdrop].map(|place| {
            let used = if place == Place::Wallpaper { next.wallpaper == Wallpaper::Image } else { next.backdrop == Backdrop::Image };
            if used { self.picture_of(place) } else { None }
        });
        let worn = self.worn.look.clone();
        let drawn = self.paint_window(ui, model, &worn, &look, (model.height() / MODEL).max(0.7), &pictures, true);
        ui.painter().rect_stroke(model, 0.0, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
        for (bar, place) in &drawn.bars {
            let held = ui.interact(*place, Id::new(("model bar", *bar)), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
            if held.drag_started() {
                self.features.studio.drag = Some(Thing::Bar(*bar));
            }
        }
        for (bar, at) in &drawn.grips {
            for step in 0..6 {
                let (along, across) = (3.4 * (step / 2) as f32 - 3.4, 3.4 * (step % 2) as f32 - 1.7);
                let level = *bar == Bar::Side || matches!(worn.tab_layout, TabLayout::Left | TabLayout::Right) && *bar == Bar::Tabs;
                ui.painter().circle_filled(*at + if level { vec2(along, across) } else { vec2(across, along) }, 1.0, look.quiet);
            }
            if self.test {
                self.features.studio.spots.insert(format!("bar {bar:?}"), [at.x, at.y]);
            }
        }
        for (piece, place) in &drawn.pieces {
            let held = ui.interact(*place, Id::new(("model piece", *piece)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
            self.mark_spot(&format!("{piece:?}"), &held);
            held.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t(piece.name())));
            if held.clicked() {
                held.request_focus();
            }
            if held.clicked() || held.gained_focus() {
                ui.ctx().request_repaint();
            }
            if held.has_focus() {
                self.move_with_keys(ui, &held, *piece, next);
            }
            crate::view::ring(ui, &look, &held);
            if held.hovered() && *piece != Piece::Tool(Tool::Address) {
                ui.painter().rect_filled(*place, 4.0, look.hover.gamma_multiply(0.5));
            }
            if held.drag_started() {
                self.features.studio.drag = Some(Thing::Piece(*piece));
            }
            held.on_hover_text(t(piece.name()));
        }
        ui.add_space(6.0);
        note(ui, &look, t("Drag a bar by its empty space, or a button by itself. Changes apply at once."));
        ui.add_space(10.0);
        let drawer = self.draw_drawer(ui, next);
        self.follow_drag(ui, model, drawer, &drawn, next);
    }

    fn move_with_keys(&mut self, ui: &Ui, held: &Response, piece: Piece, next: &mut LookSettings) {
        let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(held.id, filter));
        let (earlier, later, out) = ui.input_mut(|input| {
            let mut pressed = |key| input.consume_key(Modifiers::NONE, key);
            (pressed(Key::ArrowLeft) | pressed(Key::ArrowUp), pressed(Key::ArrowRight) | pressed(Key::ArrowDown), pressed(Key::Delete))
        });
        if earlier || later {
            move_piece(next, piece, later);
        }
        if out && let Some(on) = piece.switch(next) {
            *on = false;
        }
    }

    fn draw_drawer(&mut self, ui: &mut Ui, next: &mut LookSettings) -> Rect {
        let look = self.look;
        let mut out: Vec<(&str, Vec<Thing>)> = Vec::new();
        let bars = [(Bar::Marks, next.bookmarks_bar), (Bar::Side, next.sidebar_visible)];
        out.push((t("Bars"), bars.into_iter().filter(|(_, on)| !on).map(|(bar, _)| Thing::Bar(bar)).collect()));
        for (toolbar, name) in [(true, t("Toolbar")), (false, t("Sidebar"))] {
            out.push((name, pieces(next, toolbar).into_iter().filter(|piece| !piece.is_shown(next)).map(Thing::Piece).collect()));
        }
        out.retain(|(_, things)| !things.is_empty());
        let inside = Frame::new().stroke(Stroke::new(1.0_f32, look.line)).corner_radius(look.corners()).inner_margin(Margin::symmetric(14, 12));
        let frame = inside.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(t("Not in use")).font(FontId::new(13.0, fonts::strong())));
            if out.is_empty() {
                note(ui, &look, t("Everything is in the window. Drag a piece here to take it out."));
            }
            let names: Vec<_> = out.iter().map(|(name, _)| line(ui, name, 13.0, look.quiet, 200.0)).collect();
            let wide = names.iter().fold(86.0_f32, |wide, name| wide.max(name.size().x));
            for ((_, things), text) in out.into_iter().zip(names) {
                ui.horizontal_wrapped(|ui| {
                    let (place, _) = ui.allocate_exact_size(vec2(wide + 8.0, 28.0), Sense::hover());
                    ui.painter().galley(pos2(place.min.x, place.center().y - text.size().y / 2.0), text, look.quiet);
                    for thing in things {
                        let (icon, name) = match thing {
                            Thing::Bar(bar) => (bar.icon(), bar.name()),
                            Thing::Piece(piece) => (piece.icon(), piece.name()),
                        };
                        let chip = self.draw_chip(ui, icon, t(name));
                        self.mark_spot(&format!("put {thing:?}"), &chip);
                        if chip.drag_started() {
                            self.features.studio.drag = Some(thing);
                        } else if chip.clicked() {
                            match thing {
                                Thing::Bar(bar) => bar.show(next, true),
                                Thing::Piece(piece) => {
                                    if let Some(on) = piece.switch(next) {
                                        *on = true;
                                    }
                                }
                            }
                        }
                    }
                });
            }
        });
        let place = frame.response.rect;
        if self.test {
            self.features.studio.spots.insert("drawer".to_owned(), [place.max.x - 8.0, place.min.y + 8.0]);
        }
        place
    }

    fn draw_chip(&mut self, ui: &mut Ui, icon: &str, name: &'static str) -> Response {
        let look = self.look;
        let text = line(ui, name, 13.0, look.ink, 220.0);
        let (place, response) = ui.allocate_exact_size(vec2(text.size().x + 40.0, 28.0), Sense::click_and_drag());
        ui.painter().rect(place, look.small_corners(), if response.hovered() { look.hover } else { look.raised }, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
        draw::icon(ui.painter(), icon, pos2(place.min.x + 17.0, place.center().y), 14.0, look.quiet);
        ui.painter().galley(pos2(place.min.x + 30.0, place.center().y - text.size().y / 2.0), text, look.ink);
        crate::view::ring(ui, &look, &response);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        response.on_hover_cursor(CursorIcon::Grab).on_hover_text(t("Click or drag to put it in the window"))
    }

    fn follow_drag(&mut self, ui: &mut Ui, model: Rect, drawer: Rect, drawn: &Drawn, next: &mut LookSettings) {
        let look = self.look;
        let (at, down, stopped) = ui.input(|input| (input.pointer.latest_pos(), input.pointer.any_down(), input.key_pressed(Key::Escape)));
        let (Some(thing), Some(at)) = (self.features.studio.drag, at) else {
            return;
        };
        let found = target(thing, at, model, drawer, drawn, next);
        if stopped || !down {
            self.features.studio.drag = None;
            if let Some(found) = found.filter(|_| !stopped) {
                apply(next, thing, found);
            }
            return;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, Id::new("studio drag")));
        match found {
            Some(Target::Edge(edge)) => {
                let mut rest = model.shrink(2.0);
                let mark = match edge {
                    TabLayout::Top => take_top(&mut rest, 26.0),
                    TabLayout::Bottom => take_bottom(&mut rest, 26.0),
                    TabLayout::Left => take_left(&mut rest, 60.0),
                    TabLayout::Right => take_right(&mut rest, 60.0),
                };
                painter.rect(mark, 6.0, look.accent.gamma_multiply(0.34), Stroke::new(1.5_f32, look.accent), StrokeKind::Inside);
            }
            Some(Target::Off) => {
                painter.rect(drawer, look.corners(), look.accent.gamma_multiply(0.12), Stroke::new(2.0_f32, look.accent), StrokeKind::Inside);
            }
            Some(Target::Before(_, mark)) => {
                painter.line_segment(mark, Stroke::new(3.0_f32, look.accent));
            }
            None => {}
        }
        let name = match thing {
            Thing::Bar(bar) => bar.name(),
            Thing::Piece(piece) => piece.name(),
        };
        let text = line(ui, t(name), 13.0, look.on_accent, 240.0);
        let ghost = Rect::from_min_size(at + vec2(14.0, 12.0), text.size() + vec2(20.0, 10.0));
        painter.rect_filled(ghost, look.small_corners(), look.accent);
        painter.galley(ghost.min + vec2(10.0, 5.0), text, look.on_accent);
    }

    fn choice<T: Copy + PartialEq>(&mut self, ui: &mut Ui, title: &str, all: &[T], label: fn(T) -> &'static str, value: &mut T) -> bool {
        let look = self.look;
        ui.add_space(4.0);
        ui.label(RichText::new(title).color(look.quiet));
        let before = *value;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for one in all {
                let button = ui.add(Button::new(t(label(*one))).selected(*value == *one).min_size(vec2(0.0, 30.0)));
                self.mark_spot(&format!("{title}: {}", label(*one)), &button);
                if button.clicked() {
                    *value = *one;
                }
            }
        });
        before != *value
    }

    fn range(&mut self, ui: &mut Ui, title: &str, value: &mut u16, limits: RangeInclusive<u16>, suffix: &str) {
        let look = self.look;
        named_row(ui, &look, title, "", 240.0, |ui| {
            let slider = slide(ui, Slider::new(value, limits).suffix(suffix));
            if self.test {
                let at = slider.rect.right_center() - vec2(80.0, 0.0);
                self.features.studio.spots.insert(title.to_owned(), [at.x, at.y]);
            }
        });
    }

    fn draw_controls(&mut self, ui: &mut Ui, next: &mut LookSettings, settings: &mut Settings) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (part, name) in PARTS {
                let button = ui.add(Button::new(t(name)).selected(self.features.studio.part == part).min_size(vec2(0.0, 30.0)));
                self.mark_spot(&format!("part {part:?}"), &button);
                if button.clicked() {
                    self.features.studio.part = part;
                }
            }
        });
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        match self.features.studio.part {
            Part::Layout => self.draw_layout_part(ui, next),
            Part::Colours => self.draw_colour_part(ui, next, settings),
            Part::Background => self.draw_background_part(ui, next, settings),
            Part::Shape => self.draw_shape_part(ui, next),
            Part::Start => self.draw_start_settings(ui, settings),
            Part::Sounds => self.draw_short_sound_settings(ui, settings),
        }
    }

    fn draw_layout_part(&mut self, ui: &mut Ui, next: &mut LookSettings) {
        self.choice(ui, t("Tabs"), TabLayout::ALL, TabLayout::label, &mut next.tab_layout);
        self.choice(ui, t("Toolbar"), Edge::ALL, Edge::label, &mut next.toolbar_place);
        switch(ui, &mut next.bookmarks_bar, t("Bookmarks bar"));
        self.choice(ui, t("Place of the bookmarks bar"), Edge::ALL, Edge::label, &mut next.marks_place);
        switch(ui, &mut next.sidebar_visible, t("Sidebar"));
        self.choice(ui, t("Side of the sidebar"), Side::ALL, Side::label, &mut next.sidebar_side);
        section(ui, t("Order of the toolbar"));
        self.draw_pieces(ui, next, true);
        section(ui, t("Inside the address bar"));
        switch(ui, &mut next.toolbar.shield, t("Number of blocked requests"));
        switch(ui, &mut next.toolbar.bookmark, t("Bookmark star"));
        section(ui, t("Order of the sidebar"));
        self.draw_pieces(ui, next, false);
    }

    fn draw_pieces(&mut self, ui: &mut Ui, next: &mut LookSettings, toolbar: bool) {
        let look = self.look;
        ui.spacing_mut().item_spacing.y = 2.0;
        let shown = visible(next, toolbar);
        for piece in pieces(next, toolbar) {
            let at = shown.iter().position(|other| *other == piece);
            let name = t(piece.name());
            ui.horizontal(|ui| {
                let (sign, _) = ui.allocate_exact_size(vec2(26.0, 30.0), Sense::hover());
                let tone = if at.is_some() { look.quiet } else { look.quiet.gamma_multiply(0.55) };
                draw::icon(ui.painter(), piece.icon(), sign.center(), 15.0, tone);
                ui.label(RichText::new(name).color(if at.is_some() { look.ink } else { look.quiet }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.allocate_ui_with_layout(vec2(64.0, 28.0), Layout::right_to_left(Align::Center), |ui| {
                        ui.set_width(64.0);
                        let shows = piece.is_shown(next);
                        match piece.switch(next) {
                            Some(on) => {
                                let mut wanted = shows;
                                let row = switch(ui, &mut wanted, "");
                                row.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, wanted, name));
                                self.mark_spot(&format!("switch {piece:?}"), &row);
                                if wanted != shows {
                                    *on = wanted;
                                }
                            }
                            None => {
                                ui.label(RichText::new(t("Always")).color(look.quiet));
                            }
                        }
                    });
                    for (later, icon, hint, can) in [
                        (true, "chevron-down", "Move {name} later", at.is_some_and(|at| at + 1 < shown.len())),
                        (false, "chevron-up", "Move {name} earlier", at.is_some_and(|at| at > 0)),
                    ] {
                        let button = icon_button(ui, &look, icon, &tf(hint, &[("name", name)]), can);
                        self.mark_spot(&format!("{} {piece:?}", if later { "later" } else { "earlier" }), &button);
                        if button.clicked() {
                            move_piece(next, piece, later);
                        }
                    }
                });
            });
        }
    }

    fn draw_colour_part(&mut self, ui: &mut Ui, next: &mut LookSettings, settings: &mut Settings) {
        let look = self.look;
        let dark = crate::system::dark_apps();
        self.draw_themes(ui, settings);
        ui.add_space(4.0);
        switch(ui, &mut next.follow_system, t("Follow Windows"));
        note(ui, &look, &tf("{dark} when Windows is dark, {light} when it is light.", &[("dark", t("Raven")), ("light", t("Bone"))]));
        section(ui, t("My colours"));
        for part in ColorPart::ALL {
            let about = match part {
                ColorPart::Text => t("Chosen by Odin unless you pick one."),
                ColorPart::Deep => t("The dark end of gradients and of the eye."),
                ColorPart::Background | ColorPart::Accent => "",
            };
            named_row(ui, &look, t(part.label()), about, 186.0, |ui| {
                let shown = next.picked_color(part, dark);
                let mut picked = shown;
                ui.spacing_mut().interact_size = vec2(44.0, 26.0);
                let button = ui.color_edit_button_srgb(&mut picked);
                self.mark_spot(&format!("colour {part:?}"), &button);
                let mut text = match &self.features.studio.hex {
                    Some((editing, text)) if *editing == part => text.clone(),
                    _ => color_text(shown),
                };
                let edit = ui.add(TextEdit::singleline(&mut text).desired_width(66.0).char_limit(7));
                self.mark_spot(&format!("hex {part:?}"), &edit);
                if edit.changed() {
                    picked = parse_color(&text).unwrap_or(picked);
                    self.features.studio.hex = Some((part, text));
                }
                if edit.lost_focus() {
                    self.features.studio.hex = None;
                }
                if picked != shown {
                    next.pick_color(part, picked, dark);
                }
                let own = next.theme == odin_mods::Theme::Custom && !next.follow_system;
                let chosen = match part {
                    ColorPart::Text => &mut next.custom_ink,
                    ColorPart::Deep => &mut next.custom_deep,
                    ColorPart::Background | ColorPart::Accent => return,
                };
                if own && chosen.is_some() && icon_button(ui, &look, "wand-sparkles", t("Let Odin choose"), true).clicked() {
                    *chosen = None;
                }
            });
        }
        ui.add_space(8.0);
        let read = Readability::of(next, dark);
        ui.horizontal(|ui| {
            Frame::new().fill(look.surface).stroke(Stroke::new(1.0_f32, look.line)).corner_radius(look.small_corners()).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("Aa").font(FontId::new(18.0, fonts::strong())).color(look.ink));
                ui.label(RichText::new("Aa").font(FontId::new(18.0, fonts::strong())).color(look.accent));
            });
            ui.vertical(|ui| {
                ui.label(RichText::new(tf("Contrast {ratio} : 1", &[("ratio", &format!("{:.1}", read.ratio))])).font(FontId::new(13.0, fonts::strong())));
                for text in &read.notes {
                    note(ui, &look, t(text));
                }
            });
        });
    }

    fn draw_background_part(&mut self, ui: &mut Ui, next: &mut LookSettings, settings: &Settings) {
        let look = self.look;
        let before = next.backdrop;
        let changed = self.choice(ui, t("Behind the window"), Backdrop::ALL, Backdrop::label, &mut next.backdrop);
        if changed && next.backdrop == Backdrop::Image && settings.backdrop_stamp == 0 && self.worn.backdrop_of.is_none() {
            next.backdrop = before;
            self.actions.push(Action::Do(Box::new(|browser| browser.choose_picture(Place::Backdrop))));
        }
        named_row(ui, &look, t("Your picture"), t("JPG, PNG or WebP from this computer."), 130.0, |ui| {
            let choose = plain(ui, t("Choose"));
            self.mark_spot("choose backdrop", &choose);
            if choose.clicked() {
                self.actions.push(Action::Do(Box::new(|browser| browser.choose_picture(Place::Backdrop))));
            }
        });
        if next.backdrop == Backdrop::Image {
            self.range(ui, t("Picture dimming"), &mut next.backdrop_dim, 0..=90, " %");
            note(ui, &look, t("More dimming makes tabs and buttons easier to read."));
        }
    }

    fn draw_shape_part(&mut self, ui: &mut Ui, next: &mut LookSettings) {
        self.range(ui, t("Corner rounding"), &mut next.corners, 0..=18, " px");
        self.range(ui, t("Space around the page"), &mut next.gap, 0..=20, " px");
        self.choice(ui, t("Density"), Density::ALL, Density::label, &mut next.density);
        section(ui, t("Text"));
        self.choice(ui, t("Font"), Font::ALL, Font::label, &mut next.font);
        self.range(ui, t("Size of text"), &mut next.font_size, 11..=17, " px");
        section(ui, t("Tabs"));
        self.choice(ui, t("Shape of tabs"), TabStyle::ALL, TabStyle::label, &mut next.tab_style);
        self.range(ui, t("Width of a tab"), &mut next.tab_width, 90..=320, " px");
        self.range(ui, t("Space between tabs"), &mut next.tab_gap, 0..=12, " px");
        let mut own = next.tab_corners.is_some();
        if switch(ui, &mut own, t("Tabs have their own corner rounding")).changed() {
            next.tab_corners = own.then_some(self.look.shape.tab_corners.min(18.0).round() as u16);
        }
        if let Some(corners) = &mut next.tab_corners {
            self.range(ui, t("Corner rounding of tabs"), corners, 0..=18, " px");
        }
        self.range(ui, t("Space between letters in tabs"), &mut next.tab_spacing, 0..=10, " %");
        self.range(ui, t("Visibility of tabs that are not in front"), &mut next.tab_opacity, 50..=100, " %");
        switch(ui, &mut next.bold_tab, t("Bold name of the tab in front"));
        section(ui, t("Address bar"));
        self.range(ui, t("Line under the address bar instead of a frame"), &mut next.address_line, 0..=3, " px");
    }

    fn draw_mods(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let look = self.look;
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Yours")).font(FontId::new(19.0, fonts::strong())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                let import = plain(ui, t("Import from a file"));
                self.mark_spot("import", &import);
                if import.clicked() {
                    self.actions.push(Action::Do(Box::new(Browser::import)));
                }
            });
        });
        ui.add_space(10.0);
        if self.shelf.own().is_empty() {
            note(ui, &look, t("Nothing here yet. Build a look and save it as a mod, or drop a mod file on this page."));
        }
        let own = self.shelf.own().to_vec();
        self.draw_cards(ui, &own, settings);
        ui.add_space(24.0);
        ui.label(RichText::new(t("Ready-made")).font(FontId::new(19.0, fonts::strong())));
        ui.add_space(10.0);
        let ready = self.shelf.ready_made().to_vec();
        self.draw_cards(ui, &ready, settings);
        ui.add_space(28.0);
    }

    fn draw_cards(&mut self, ui: &mut Ui, mods: &[Mod], settings: &mut Settings) {
        const GAP: f32 = 20.0;
        let look = self.look;
        let all = ui.available_width() - 14.0;
        let columns = ((all + GAP) / (290.0 + GAP)).floor().max(1.0);
        let width = (all + GAP) / columns - GAP;
        let shot = vec2(width - 2.0, (width - 2.0) * 380.0 / 600.0);
        for row in mods.chunks(columns as usize) {
            let texts: Vec<_> = row
                .iter()
                .map(|found| {
                    let (title, mut about) = (words(found.title()), words(found.description()));
                    if about.is_empty() && !found.about.author.is_empty() {
                        about = tf("by {author}", &[("author", &found.about.author)]);
                    }
                    self.fonts.for_text(ui.ctx(), &title);
                    self.fonts.for_text(ui.ctx(), &about);
                    let about = ui.painter().layout(about, FontId::proportional(12.0), look.quiet, width - 30.0);
                    let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), FontId::new(15.0, fonts::strong()), look.ink);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(width - 30.0);
                    (title, ui.painter().layout_job(job), about)
                })
                .collect();
            let high = shot.y + texts.iter().map(|(_, title, about)| title.size().y + about.size().y).fold(0.0, f32::max) + 70.0;
            let (line_place, _) = ui.allocate_exact_size(vec2(all, high), Sense::hover());
            if !ui.is_rect_visible(line_place) {
                continue;
            }
            for (slot, (found, (title, title_text, about))) in row.iter().zip(texts).enumerate() {
                let card = Rect::from_min_size(line_place.min + vec2((width + GAP) * slot as f32, 0.0), vec2(width, high));
                let on = settings.appearance.own.mods.contains(&found.id);
                ui.painter().rect_filled(card, look.corners(), look.raised);
                let mut worn = self.worn.look.clone();
                found.look.apply(&mut worn);
                let pictures = self.small_pictures(found);
                let window = Rect::from_min_size(card.min + vec2(1.0, 1.0), shot);
                self.paint_window(ui, window, &worn, &Look::new(&worn, false), width / 600.0, &pictures, false);
                draw::round_off(ui.painter(), Rect::from_min_max(window.min, window.max + vec2(0.0, 30.0)), look.shape.corners, |_| look.page());
                ui.painter().rect_filled(Rect::from_min_max(window.left_bottom(), window.max + vec2(0.0, 32.0)), 0.0, look.raised);
                let border = if on { Stroke::new(2.0_f32, look.accent) } else { Stroke::new(1.0_f32, look.line) };
                ui.painter().rect_stroke(card, look.corners(), border, StrokeKind::Inside);
                let at = pos2(card.min.x + 15.0, window.max.y + 13.0);
                let below = at + vec2(0.0, title_text.size().y + 3.0);
                ui.painter().galley(at, title_text, look.ink);
                ui.painter().galley(below, about, look.quiet);
                let acts = Rect::from_min_max(pos2(card.min.x + 14.0, card.max.y - 42.0), pos2(card.max.x - 10.0, card.max.y - 10.0));
                ui.scope_builder(UiBuilder::new().max_rect(acts).id_salt(("card", &found.id)).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let turn = plain(ui, if on { t("Turn off") } else { t("Turn on") });
                    self.mark_spot(&format!("turn {}", found.id), &turn);
                    if turn.clicked() {
                        let id = found.id.clone();
                        self.actions.push(Action::Do(Box::new(move |browser| browser.turn_mod(&id, !on))));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.draw_card_buttons(ui, found, &title));
                });
            }
            ui.add_space(GAP);
        }
    }

    fn draw_card_buttons(&mut self, ui: &mut Ui, found: &Mod, title: &str) {
        let look = self.look;
        let mut pressed = |browser: &mut Browser, icon: &str, hint: &str| {
            let button = icon_button(ui, &look, icon, &format!("{hint}: {title}"), true);
            browser.mark_spot(&format!("{icon} {}", found.id), &button);
            button.clicked()
        };
        let id = found.id.clone();
        if !found.is_ready_made() && pressed(self, "trash-2", t("Delete")) && !self.refuses_in_private() {
            self.open_dialog(Dialog::Remove(id.clone()));
        }
        if pressed(self, "upload", t("Export to a file")) {
            let id = id.clone();
            self.actions.push(Action::Do(Box::new(move |browser| browser.export_mod(id))));
        }
        if !found.is_ready_made() && pressed(self, "pencil", t("Rename")) && !self.refuses_in_private() {
            self.open_dialog(Dialog::Rename(id.clone(), found.about.clone()));
        }
        if pressed(self, "info", t("What it changes")) {
            self.open_dialog(Dialog::Info(id));
        }
    }

    fn draw_mod_facts(&mut self, ui: &mut Ui, found: &Mod, pictures: &Pictures) {
        let look = self.look;
        let mut worn = self.worn.look.clone();
        found.look.apply(&mut worn);
        let width = ui.available_width();
        let (shot, _) = ui.allocate_exact_size(vec2(width, width * 380.0 / 600.0), Sense::hover());
        self.paint_window(ui, shot, &worn, &Look::new(&worn, false), width / 600.0, pictures, false);
        ui.painter().rect_stroke(shot, 0.0, Stroke::new(1.0_f32, look.line), StrokeKind::Inside);
        ui.add_space(12.0);
        let (title, about) = (words(found.title()), words(found.description()));
        for text in [&title, &about, &found.about.author] {
            self.fonts.for_text(ui.ctx(), text);
        }
        ui.add(Label::new(RichText::new(title).font(FontId::new(18.0, fonts::strong()))).wrap());
        let author = if found.about.author.is_empty() { t("Author unknown").to_owned() } else { tf("by {author}", &[("author", &found.about.author)]) };
        note(ui, &look, &format!("{author}, {}", tf("version {version}", &[("version", &found.version)])));
        if !about.is_empty() {
            ui.add(Label::new(about).wrap());
        }
        section(ui, t("What it changes"));
        let rows = found.changes(&self.worn.look, crate::sounds::pack_for_mods(self.pack()), crate::system::dark_apps());
        if rows.is_empty() {
            note(ui, &look, t("Nothing: your browser already looks like this."));
        }
        Grid::new("changes").num_columns(2).spacing(vec2(18.0, 5.0)).show(ui, |ui| {
            for (name, shown) in rows {
                ui.label(RichText::new(t(name)).color(look.quiet));
                match shown {
                    Shown::Key(key) => _ = ui.label(t(key)),
                    Shown::Pixels(count) => _ = ui.label(format!("{count} px")),
                    Shown::Bytes(bytes) => _ = ui.label(size_text(bytes)),
                    Shown::Colors(colors) => {
                        let (place, _) = ui.allocate_exact_size(vec2(84.0, 18.0), Sense::hover());
                        for (slot, one) in colors.into_iter().enumerate() {
                            ui.painter().circle(pos2(place.min.x + 9.0 + 21.0 * slot as f32, place.center().y), 8.0, color(one), Stroke::new(1.0_f32, look.line));
                        }
                    }
                }
                ui.end_row();
            }
        });
        if found.ignores_css() {
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new(t("This mod also brings CSS for the interface. Odin leaves it out.")).color(look.accent)).wrap());
        }
    }

    fn draw_studio_dialog(&mut self, ui: &mut Ui) {
        let Some(mut dialog) = self.features.studio.dialog.take() else {
            return;
        };
        let fresh = std::mem::take(&mut self.features.studio.fresh);
        let mut keep = true;
        let shown = Modal::new(Id::new("studio dialog")).frame(crate::view::dialog(ui)).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().button_padding = vec2(12.0, 6.0);
            keep = match &mut dialog {
                Dialog::Save(about) => self.draw_about_form(ui, t("Save the look as a mod"), about, fresh, None),
                Dialog::Rename(id, about) => self.draw_about_form(ui, t("Rename the mod"), about, fresh, Some(id)),
                Dialog::Info(id) => self.draw_info(ui, id),
                Dialog::Remove(id) => self.draw_removal(ui, id),
                Dialog::Offer(offer) => self.draw_offer(ui, offer),
            };
        });
        if keep && !shown.should_close() {
            self.features.studio.dialog = Some(dialog);
        }
    }

    fn draw_about_form(&mut self, ui: &mut Ui, title: &str, about: &mut About, fresh: bool, renamed: Option<&String>) -> bool {
        let look = self.look;
        ui.label(RichText::new(title).font(FontId::new(18.0, fonts::strong())));
        ui.add_space(8.0);
        let mut entered = false;
        for (slot, (name, value, most)) in [(t("Name"), &mut about.name, 40), (t("Author"), &mut about.author, 40), (t("Description"), &mut about.description, 240)].into_iter().enumerate() {
            self.fonts.for_text(ui.ctx(), value);
            let edit = field(&look).show(ui, |ui| ui.add(TextEdit::singleline(value).frame(Frame::NONE).desired_width(f32::INFINITY).char_limit(most).hint_text(name))).inner;
            self.mark_spot(["about name", "about author", "about description"][slot], &edit);
            if fresh && slot == 0 {
                edit.request_focus();
            }
            entered |= edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            ui.add_space(4.0);
        }
        ui.add_space(6.0);
        let ready = !about.name.trim().is_empty() && !self.features.studio.busy;
        let mut keep = true;
        ui.horizontal(|ui| {
            let save = ui.add_enabled_ui(ready, |ui| primary(ui, &look, t("Save"))).inner;
            self.mark_spot("dialog yes", &save);
            if ready && (entered || save.clicked()) {
                match renamed {
                    None => self.save_look(about.clone()),
                    Some(id) => {
                        let (id, about) = (id.clone(), about.clone());
                        self.on_shelf(move |shelf| shelf.rename(&id, &about), |browser, ()| browser.features.studio.dialog = None);
                    }
                }
            }
            keep = !quiet_button(ui, t("Cancel"));
        });
        keep
    }

    fn draw_info(&mut self, ui: &mut Ui, id: &str) -> bool {
        let look = self.look;
        let Some(found) = self.shelf.find(id).cloned() else {
            return false;
        };
        let pictures = self.small_pictures(&found);
        let most = ui.ctx().content_rect().height() * 0.86 - 60.0;
        ScrollArea::vertical().max_height(most).show(ui, |ui| self.draw_mod_facts(ui, &found, &pictures));
        ui.add_space(12.0);
        let mut keep = true;
        ui.horizontal(|ui| {
            let on = self.settings.appearance.own.mods.contains(&found.id);
            let turn = primary(ui, &look, if on { t("Turn off") } else { t("Turn on") });
            self.mark_spot("dialog yes", &turn);
            if turn.clicked() {
                keep = false;
                let id = id.to_owned();
                self.actions.push(Action::Do(Box::new(move |browser| browser.turn_mod(&id, !on))));
            }
            let close = plain(ui, t("Close"));
            self.mark_spot("dialog no", &close);
            keep &= !close.clicked();
        });
        keep
    }

    fn draw_removal(&mut self, ui: &mut Ui, id: &str) -> bool {
        let look = self.look;
        let Some(name) = self.shelf.find(id).map(|found| words(found.title())) else {
            return false;
        };
        ui.add(Label::new(RichText::new(tf("Delete {name}?", &[("name", &name)])).font(FontId::new(18.0, fonts::strong()))).wrap());
        ui.add_space(4.0);
        note(ui, &look, t("The mod is erased from this computer. Export it first if you may want it back."));
        ui.add_space(12.0);
        let mut keep = true;
        ui.horizontal(|ui| {
            keep = !quiet_button(ui, t("Cancel"));
            let sure = ui.add(Button::new(RichText::new(t("Delete")).color(look.danger)).min_size(vec2(0.0, 30.0)));
            self.mark_spot("dialog yes", &sure);
            if sure.clicked() {
                self.remove_mod(id.to_owned());
            }
        });
        keep
    }

    fn draw_offer(&mut self, ui: &mut Ui, offer: &Offer) -> bool {
        let look = self.look;
        let most = ui.ctx().content_rect().height() * 0.86 - 60.0;
        ScrollArea::vertical().max_height(most).show(ui, |ui| {
            self.draw_mod_facts(ui, offer.package.info(), &offer.pictures);
            if let Some(name) = &offer.replaces {
                ui.add_space(8.0);
                ui.add(Label::new(RichText::new(tf("It replaces your mod {name}.", &[("name", name)])).color(look.accent)).wrap());
            }
        });
        ui.add_space(12.0);
        let mut keep = true;
        ui.horizontal(|ui| {
            let both = primary(ui, &look, t("Add and turn on"));
            self.mark_spot("dialog yes", &both);
            let add = plain(ui, t("Add"));
            self.mark_spot("dialog add", &add);
            if both.clicked() || add.clicked() {
                self.add_mod(offer.package.clone(), both.clicked());
            }
            keep = !quiet_button(ui, t("Cancel"));
        });
        keep
    }

    fn take_dropped(&mut self, ui: &mut Ui, area: Rect) {
        let look = self.look;
        let (over, dropped) = ui.input(|input| (!input.raw.hovered_files.is_empty(), input.raw.dropped_files.first().and_then(|file| file.path.clone())));
        if over {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(Order::Foreground, Id::new("drop a mod")));
            painter.rect_filled(area, look.corners(), look.base.gamma_multiply(0.82));
            painter.rect_stroke(Rect::from_center_size(area.center(), vec2(360.0, 90.0)), look.corners(), Stroke::new(2.0_f32, look.accent), StrokeKind::Inside);
            painter.text(area.center(), Align2::CENTER_CENTER, t("Drop the mod here"), FontId::proportional(17.0), look.ink);
        }
        if let Some(path) = dropped
            && !self.refuses_in_private()
        {
            self.offer(path);
        }
    }

    pub fn studio_facts(&self) -> serde_json::Value {
        let state = &self.features.studio;
        serde_json::json!({
            "view": format!("{:?}", state.view), "part": format!("{:?}", state.part), "undo": state.history.can_undo(), "redo": state.history.can_redo(),
            "busy": state.busy, "dialog": state.dialog.as_ref().map(|dialog| match dialog {
                Dialog::Save(_) => "save",
                Dialog::Rename(..) => "rename",
                Dialog::Info(_) => "info",
                Dialog::Remove(_) => "remove",
                Dialog::Offer(_) => "offer",
            }),
            "mods": self.shelf.own().iter().map(|found| (&found.id, words(found.title()))).collect::<Vec<_>>(), "on": self.settings.appearance.own.mods,
            "ready": self.shelf.ready_made().iter().map(|found| &found.id).collect::<Vec<_>>(), "look": self.worn.look, "face": self.fonts.face(),
            "hung": state.hung.iter().map(|hung| hung.as_ref().is_some_and(|hung| hung.picture.is_some())).collect::<Vec<_>>(), "spots": state.spots,
        })
    }
}

fn small_text(ui: &Ui, text: &str, size: f32, tone: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), tone);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_moves_among_the_visible_ones() {
        let mut look = LookSettings::default();
        look.toolbar.home = false;
        let before = visible(&look, true);
        move_piece(&mut look, before[0], true);
        let after = visible(&look, true);
        assert_eq!((after[0], after[1]), (before[1], before[0]));
        assert_eq!(after.len(), before.len());
        move_piece(&mut look, before[0], false);
        assert_eq!(visible(&look, true), before);
        assert_eq!(look.toolbar_order.len(), Tool::ALL.len());
    }

    #[test]
    fn a_piece_from_the_drawer_is_switched_on_where_it_lands() {
        let mut look = LookSettings::default();
        look.sidebar_items.history = false;
        let history = Piece::Side(SideItem::History);
        let first = visible(&look, false)[0];
        put_piece(&mut look, history, Some(first));
        assert!(look.sidebar_items.history);
        assert_eq!(visible(&look, false)[0], history);
        put_piece(&mut look, history, None);
        assert_eq!(visible(&look, false).last(), Some(&history));
    }

    #[test]
    fn bars_go_only_where_they_fit() {
        let (model, drawer) = (Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0)), Rect::from_min_size(pos2(0.0, 500.0), vec2(600.0, 80.0)));
        let mut look = LookSettings::default();
        let mut find = |bar, x, y| target(Thing::Bar(bar), pos2(x, y), model, drawer, &Drawn::default(), &mut look);
        assert_eq!(find(Bar::Tabs, 10.0, 200.0), Some(Target::Edge(TabLayout::Left)));
        assert_eq!(find(Bar::Tool, 10.0, 390.0), Some(Target::Edge(TabLayout::Bottom)));
        assert_eq!(find(Bar::Side, 590.0, 20.0), Some(Target::Edge(TabLayout::Right)));
        assert_eq!(find(Bar::Side, 300.0, 540.0), Some(Target::Off));
        assert_eq!(find(Bar::Tabs, 300.0, 540.0), None);
    }
}
