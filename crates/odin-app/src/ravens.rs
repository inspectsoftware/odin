use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Vec2, pos2};
use egui_glow::glow::{self, HasContext};

use crate::stars::{BYTES, FEW, lay_out};
use crate::theme::Look;

const REACH: f32 = 46.0;
const COLLAPSE: f32 = 1.38;
const THIN: [f32; 2] = [1.6, 2.3];
const GATHER: f32 = 0.6;
const FULL: usize = 490_000;
const CALM: usize = 360_000;

const EDGE_CALM: f32 = 170.0;
const EDGE_FLIGHT: f32 = 400.0;
const DARKEST: f32 = 0.15;
const COLUMN: f32 = 730.0;

const TOUCHED: Duration = Duration::from_secs(12);
const RATE_TOUCHED: f32 = 62.0;
const RATE_QUIET: f32 = 46.0;
const RATE_HEAVY: f32 = 31.0;

const TIME_ELAPSED: u32 = 0x88bf;
const DISJOINT: u32 = 0x8fbb;

struct Grade {
    share: f32,
    pixels: f32,
    detail: f32,
}

const GRADES: [Grade; 5] = [
    Grade { share: 1.0, pixels: 6.3e6, detail: 2.0 },
    Grade { share: 0.6, pixels: 4.0e6, detail: 1.5 },
    Grade { share: 0.34, pixels: 2.7e6, detail: 1.0 },
    Grade { share: 0.17, pixels: 2.2e6, detail: 1.0 },
    Grade { share: 0.08, pixels: 1.1e6, detail: 1.0 },
];

const SHEET: &str = include_str!("../assets/shaders/sheet.vert");
const SOURCES: [[&str; 2]; 5] = [
    [include_str!("../assets/shaders/stars.vert"), include_str!("../assets/shaders/stars.frag")],
    [include_str!("../assets/shaders/eye.vert"), include_str!("../assets/shaders/eye.frag")],
    [SHEET, include_str!("../assets/shaders/shrink.frag")],
    [SHEET, include_str!("../assets/shaders/grow.frag")],
    [SHEET, include_str!("../assets/shaders/finish.frag")],
];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn grade_for(card: &str) -> usize {
    let has = |word: &str| card.contains(word);
    if has("Intel") && !has("Arc") || has("Adreno") || has("Mali") || has("Basic Render") || has("SwiftShader") {
        return 3;
    }
    let radeon = card.split("Radeon").nth(1).unwrap_or_default().replace("(TM)", "");
    let model = radeon.split_whitespace().next().unwrap_or_default();
    let mobile = model.len() == 4 && model.ends_with('M') && model[..3].bytes().all(|b| b.is_ascii_digit());
    if mobile || has("Arc") && (has("Arc(TM) Graphics") || has("V GPU") || has("V Graphics")) {
        return 2;
    }
    if radeon.contains("Graphics") { 3 } else { 0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub center: Pos2,
    pub radius: f32,
    pub dim: f32,
}

#[derive(Clone, Copy)]
pub struct Corner {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
}

pub fn spot_for(size: Vec2, corner: Option<Corner>) -> Spot {
    let room = size.x - COLUMN;
    if room >= 360.0 {
        let radius = (size.y * 0.4).min(room * 0.45);
        let x = size.x - (radius * 1.1).max((radius * 1.24 + room / 2.0) / 2.0);
        return Spot { center: pos2(x, size.y / 2.0), radius, dim: 1.0 };
    }
    let radius = (size.y * 0.36).min(size.x * 0.3);
    let x = size.x - radius * 0.95;
    let small = corner
        .filter(|corner| x - radius * 0.2 < corner.right)
        .map(|corner| ((corner.bottom / 2.3).min((size.x - corner.left) / 2.6).min(radius), corner.bottom));
    match small {
        Some((small, bottom)) if small >= 50.0 => Spot { center: pos2(size.x - small * 1.2, bottom / 2.0), radius: small, dim: 1.0 },
        _ => Spot { center: pos2(x, size.y / 2.0), radius, dim: 0.3 },
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Arrival {
    Full,
    Short,
    None,
}

pub struct View {
    pub look: Look,
    pub scale: f32,
    pub spot: Spot,
    pub words: Vec<Rect>,
    pub pointer: Option<Pos2>,
    pub moves: bool,
    pub still: bool,
    pub rate: f32,
}

struct Program {
    id: glow::Program,
    uniforms: Vec<(String, glow::UniformLocation)>,
}

struct Target {
    texture: glow::Texture,
    frame: glow::Framebuffer,
    width: i32,
    height: i32,
}

#[derive(Default)]
struct Values {
    screen: [f32; 2],
    mark: [f32; 3],
    sides: [f32; 4],
    words: [f32; 8],
    view: [f32; 9],
    wave: [f32; 2],
    spark: [f32; 4],
    lean: [f32; 2],
    glance: [f32; 2],
    palette: [f32; 12],
    ground: [f32; 3],
    texel: [f32; 2],
    time: f32,
    since: f32,
    turn: f32,
    arrival: f32,
    share: f32,
    awake: f32,
    fire: f32,
    day: f32,
    dim: f32,
    soft: f32,
    fine: f32,
    mist: f32,
    keep: i32,
    spare: f32,
    edge: f32,
    quiet: f32,
    ragged: f32,
    grain: f32,
    darkest: f32,
}

impl Values {
    unsafe fn send(&self, gl: &glow::Context, name: &str, at: Option<&glow::UniformLocation>) {
        unsafe {
            match name {
                "screen" => gl.uniform_2_f32_slice(at, &self.screen),
                "mark" => gl.uniform_3_f32_slice(at, &self.mark),
                "sides" => gl.uniform_4_f32_slice(at, &self.sides),
                "words" => gl.uniform_4_f32_slice(at, &self.words),
                "view" => gl.uniform_matrix_3_f32_slice(at, false, &self.view),
                "wave" => gl.uniform_2_f32_slice(at, &self.wave),
                "spark" => gl.uniform_4_f32_slice(at, &self.spark),
                "lean" => gl.uniform_2_f32_slice(at, &self.lean),
                "glance" => gl.uniform_2_f32_slice(at, &self.glance),
                "palette" => gl.uniform_3_f32_slice(at, &self.palette),
                "ground" => gl.uniform_3_f32_slice(at, &self.ground),
                "texel" => gl.uniform_2_f32_slice(at, &self.texel),
                "keep" => gl.uniform_1_i32(at, self.keep),
                "picture" => gl.uniform_1_i32(at, 0),
                "haze" => gl.uniform_1_i32(at, 1),
                "first" => gl.uniform_1_i32(at, 0),
                "facing" => gl.uniform_1_f32(at, 1.0),
                _ => gl.uniform_1_f32(at, self.number(name)),
            }
        }
    }

    fn number(&self, name: &str) -> f32 {
        match name {
            "time" => self.time,
            "since" => self.since,
            "turn" => self.turn,
            "arrival" => self.arrival,
            "share" => self.share,
            "awake" => self.awake,
            "fire" => self.fire,
            "day" => self.day,
            "dim" => self.dim,
            "soft" => self.soft,
            "fine" => self.fine,
            "mist" => self.mist,
            "spare" => self.spare,
            "edge" => self.edge,
            "quiet" => self.quiet,
            "ragged" => self.ragged,
            "grain" => self.grain,
            "darkest" => self.darkest,
            _ => unreachable!("the shaders have no uniform {name}"),
        }
    }
}

struct Store {
    buffer: glow::Buffer,
    few: glow::VertexArray,
    faint: glow::VertexArray,
    stored: usize,
}

struct Tools {
    programs: Vec<Program>,
    store: Store,
    none: glow::VertexArray,
    targets: Vec<Target>,
    grade: usize,
    bearable: f32,
    timer: bool,
    asked: Vec<glow::Query>,
}

enum State {
    Asleep,
    Building(Vec<glow::Program>),
    Ready(Box<Tools>),
    Failed,
}

pub struct Ravens {
    state: State,
    stars: Option<Receiver<Vec<u8>>>,
    values: Values,
    view: Option<View>,
    arrival: Arrival,
    extra: bool,
    arriving: bool,
    time: f32,
    step: f32,
    last: Option<Instant>,
    due: bool,
    touched: Option<Instant>,
    aim: Vec2,
    lean: Vec2,
    speed: Vec2,
    fine: f32,
    cost: f32,
    load: f32,
    heavy: bool,
    late: f32,
    shown: Option<Instant>,
    beat: f32,
    pictures: u64,
    longest: Duration,
    used: Option<Instant>,
}

impl Ravens {
    pub fn new() -> Self {
        Self {
            state: State::Asleep,
            stars: None,
            values: Values::default(),
            view: None,
            arrival: Arrival::None,
            extra: true,
            arriving: false,
            time: 0.0,
            step: 0.0,
            last: None,
            due: true,
            touched: None,
            aim: Vec2::ZERO,
            lean: Vec2::ZERO,
            speed: Vec2::ZERO,
            fine: 1.0,
            cost: 0.0,
            load: 0.0,
            heavy: false,
            late: 0.0,
            shown: None,
            beat: 1000.0 / 60.0,
            pictures: 0,
            longest: Duration::ZERO,
            used: None,
        }
    }

    pub fn prepare(&mut self) {
        if self.stars.is_none() && matches!(self.state, State::Asleep) {
            let (give, take) = channel();
            let faint = if self.extra { FULL } else { CALM };
            std::thread::spawn(move || give.send(lay_out(faint)));
            self.stars = Some(take);
        }
    }

    pub fn arrive(&mut self, arrival: Arrival) {
        self.arrival = if arrival == Arrival::Full && !self.extra { Arrival::Short } else { arrival };
        self.time = 0.0;
        self.longest = Duration::ZERO;
        self.last = None;
    }

    pub fn failed(&self) -> bool {
        matches!(self.state, State::Failed)
    }

    pub fn facts(&self) -> serde_json::Value {
        let (grade, size) = match &self.state {
            State::Ready(tools) => (tools.grade, tools.targets.first().map(|target| [target.width, target.height])),
            _ => (0, None),
        };
        serde_json::json!({
            "ready": matches!(self.state, State::Ready(_)), "failed": self.failed(), "grade": grade, "size": size,
            "gpu": self.cost, "pictures": self.pictures, "time": self.time, "arriving": self.arriving, "longest": self.longest.as_secs_f32() * 1000.0,
        })
    }

    pub fn show(&mut self, view: View, hold: Option<f32>) -> Option<Duration> {
        self.prepare();
        let now = Instant::now();
        self.used = Some(now);
        let spot = view.spot;
        let aim = view.pointer.map_or(Vec2::ZERO, |at| {
            let far = at - spot.center;
            far / far.length().max(spot.radius * 1.6)
        });
        if aim != self.aim {
            self.touched = Some(now);
        }
        self.aim = aim;
        let moves = view.moves && hold.is_none();
        let beat = 1000.0 / view.rate.max(30.0);
        self.beat = beat;
        self.view = Some(view);
        if self.failed() {
            return None;
        }
        if !matches!(self.state, State::Ready(_)) {
            self.due = true;
            return Some(Duration::from_millis(8));
        }
        if let Some(at) = hold {
            self.time = at;
            self.due = true;
            return None;
        }
        if !moves {
            self.last = None;
            self.due = true;
            return None;
        }
        let wait = self.wait(now);
        let gone = self.last.map(|last| now - last);
        self.due = gone.is_none_or(|gone| gone.as_secs_f32() * 1000.0 >= wait - beat * 0.5);
        if self.due {
            if self.arriving {
                self.longest = self.longest.max(gone.unwrap_or_default());
            }
            self.step = gone.map_or(0.0, |gone| gone.as_secs_f32().min(0.05));
            self.time += self.step;
            self.last = Some(now);
        }
        if self.lively() {
            return Some(Duration::ZERO);
        }
        let gone = if self.due { 0.0 } else { gone.map_or(0.0, |gone| gone.as_secs_f32() * 1000.0) };
        Some(Duration::from_secs_f32((wait - beat * 0.4 - gone).max(0.0) / 1000.0))
    }

    fn lively(&self) -> bool {
        self.arriving || self.pictures < 2 || self.speed.x.abs() + self.speed.y.abs() > 0.02
    }

    fn wait(&self, now: Instant) -> f32 {
        if self.lively() {
            return self.beat;
        }
        let rate = if self.heavy {
            RATE_HEAVY
        } else if self.touched.is_some_and(|touched| now - touched < TOUCHED) {
            RATE_TOUCHED
        } else {
            RATE_QUIET
        };
        (1000.0 / self.beat / rate - 0.1).ceil().max(1.0) * self.beat
    }

    pub fn unused_since(&self) -> Option<Instant> {
        match &self.state {
            State::Ready(tools) if !tools.targets.is_empty() => self.used,
            _ => None,
        }
    }

    pub fn rest(&mut self, gl: &glow::Context) {
        if let State::Ready(tools) = &mut self.state {
            tools.drop_targets(gl);
        }
        self.last = None;
    }

    pub fn paint(&mut self, gl: &glow::Context, place: egui::epaint::ViewportInPixels) {
        match std::mem::replace(&mut self.state, State::Asleep) {
            State::Asleep => self.state = State::Building(unsafe { compile(gl) }),
            State::Building(programs) => {
                self.state = match self.finish(gl, &programs) {
                    Ok(None) => State::Building(programs),
                    Ok(Some(tools)) => State::Ready(Box::new(tools)),
                    Err(trouble) => {
                        eprintln!("The mark cannot be drawn: {trouble}");
                        State::Failed
                    }
                };
            }
            State::Ready(mut tools) => {
                if place.width_px > 1 && place.height_px > 1 {
                    unsafe { self.draw(gl, &mut tools, place) };
                }
                self.state = State::Ready(tools);
            }
            State::Failed => self.state = State::Failed,
        }
    }

    fn finish(&mut self, gl: &glow::Context, programs: &[glow::Program]) -> Result<Option<Tools>, String> {
        unsafe {
            let extensions = gl.supported_extensions();
            if !extensions.contains("GL_EXT_color_buffer_float") && !extensions.contains("GL_EXT_color_buffer_half_float") {
                return Err("no floating point pictures".into());
            }
            if extensions.contains("GL_KHR_parallel_shader_compile") && !programs.iter().all(|program| gl.get_program_completion_status(*program)) {
                return Ok(None);
            }
            let Some(stars) = self.stars.as_ref().and_then(|stars| stars.try_recv().ok()) else {
                return Ok(None);
            };
            self.stars = None;
            let mut ready = Vec::new();
            for &id in programs {
                if !gl.get_program_link_status(id) {
                    return Err(gl.get_program_info_log(id));
                }
                let uniforms = (0..gl.get_active_uniforms(id))
                    .filter_map(|index| {
                        let uniform = gl.get_active_uniform(id, index)?;
                        let at = gl.get_uniform_location(id, &uniform.name)?;
                        Some((uniform.name.trim_end_matches("[0]").to_owned(), at))
                    })
                    .collect();
                ready.push(Program { id, uniforms });
            }
            let grade = grade_for(&gl.get_parameter_string(glow::RENDERER));
            let most = if self.extra { FULL } else { CALM };
            let stored = (most as f32 * GRADES[grade].share).round() as usize;
            let store = make_room(gl, stored)?;
            gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, &stars[..(FEW + stored) * BYTES]);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(Some(Tools {
                programs: ready,
                store,
                none: gl.create_vertex_array()?,
                targets: Vec::new(),
                grade,
                bearable: if grade > 0 { 5.0 } else { 8.0 },
                timer: extensions.contains("GL_EXT_disjoint_timer_query"),
                asked: Vec::new(),
            }))
        }
    }

    fn judge(&mut self, gl: &glow::Context, tools: &mut Tools) {
        while let Some(&query) = tools.asked.first() {
            unsafe {
                if gl.get_query_parameter_u32(query, glow::QUERY_RESULT_AVAILABLE) == 0 {
                    break;
                }
                if gl.get_parameter_i32(DISJOINT) == 0 {
                    self.cost = gl.get_query_parameter_u32(query, glow::QUERY_RESULT) as f32 / 1e6;
                }
                gl.delete_query(query);
            }
            tools.asked.remove(0);
        }
        let now = Instant::now();
        let gap = self.shown.map_or(1000.0, |shown| (now - shown).as_secs_f32() * 1000.0);
        self.shown = Some(now);
        if gap > 200.0 {
            return;
        }
        let slow = if self.arriving {
            gap > (self.beat * 1.5).max(10.0) && (!tools.timer || self.cost > 5.0)
        } else if tools.timer {
            self.cost > tools.bearable
        } else {
            gap > 50.0
        };
        self.late = if slow { self.late + 1.0 } else { (self.late - 0.5).max(0.0) };
        let patience = match (self.arriving, self.arrival) {
            (false, _) => 40.0,
            (true, Arrival::Full) => 3.0,
            (true, _) => 6.0,
        };
        if self.late >= patience {
            self.late = 0.0;
            if tools.grade < GRADES.len() - 1 {
                let steps = if self.arriving && gap > 30.0 { 2 } else { 1 };
                tools.grade = (tools.grade + steps).min(GRADES.len() - 1);
                tools.drop_targets(gl);
            }
        }
        if !self.arriving {
            self.load += (self.cost - self.load) * 0.1;
            self.heavy = self.load > if self.heavy { 2.5 } else { 4.0 };
        }
    }

    unsafe fn draw(&mut self, gl: &glow::Context, tools: &mut Tools, place: egui::epaint::ViewportInPixels) {
        let Some(view) = self.view.take() else {
            return;
        };
        unsafe {
            let outside = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            gl.disable(glow::SCISSOR_TEST);
            gl.active_texture(glow::TEXTURE0);
            let new = tools.make_targets(gl, place.width_px, place.height_px, view.scale);
            if new || self.due {
                self.judge(gl, tools);
                if tools.targets.is_empty() {
                    tools.make_targets(gl, place.width_px, place.height_px, view.scale);
                }
                self.pictures += 1;
                self.set_values(&view, tools, place.width_px);
                if self.extra && !self.arriving {
                    tools.slim(gl);
                    self.extra = false;
                }
                self.draw_stars(gl, tools);
            }
            let scene = &tools.targets[0];
            self.values.dim = view.spot.dim;
            self.values.soft = if self.fine > 1.05 { 0.5 } else { 0.0 };
            self.values.texel = [1.0 / place.width_px as f32, 1.0 / place.height_px as f32];
            gl.disable(glow::BLEND);
            gl.bind_framebuffer(glow::FRAMEBUFFER, outside);
            gl.viewport(place.left_px, place.from_bottom_px, place.width_px, place.height_px);
            tools.start(gl, 4, &self.values);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(tools.targets[1].texture));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(scene.texture));
            gl.bind_vertex_array(Some(tools.none));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
        }
    }

    fn set_values(&mut self, view: &View, tools: &Tools, width: i32) {
        let time = self.time;
        let since = if self.arrival == Arrival::None || view.still { 99.0 } else { time };
        let big = self.arrival == Arrival::Full;
        self.speed += (22.0 * (self.aim - self.lean) - 9.4 * self.speed) * self.step;
        self.lean += self.speed * self.step;
        let lean = self.lean;

        self.arriving = since
            < match self.arrival {
                Arrival::Full => THIN[1],
                Arrival::Short => GATHER + 0.2,
                Arrival::None => 0.0,
            };
        let lit = since - (COLLAPSE - 0.03);
        let faint = self.faint(tools);
        let v = &mut self.values;
        tint(v, &view.look);
        v.time = time;
        v.since = since;
        v.arrival = match (self.arriving, big) {
            (false, _) => 0.0,
            (true, true) => 2.0,
            (true, false) => 1.0,
        };
        v.fire = if big && lit > 0.0 { (lit / 0.05).min(1.0) * (-lit * 4.2).exp() } else { 0.0 };
        v.mist = if big { 1.0 + 1.5 * (1.0 - smooth(0.8, COLLAPSE, since)) } else { 1.0 };
        v.awake = match self.arrival {
            Arrival::None => 1.0,
            Arrival::Full => smooth(-0.06, 0.05, lit),
            Arrival::Short => smooth(0.0, 0.35, since),
        };
        v.wave = [
            5.0 + 190.0 * (1.0 - (-lit.max(0.0) * 1.7).exp()),
            if big && lit > 0.0 { (lit / 0.04).min(1.0) * (-lit * 3.4).exp() * (1.0 - smooth(0.8, 1.2, lit)) } else { 0.0 },
        ];
        v.turn = time * std::f32::consts::TAU / 260.0;
        let yaw = 0.1 * (time * 0.21).sin() + lean.x * 0.2;
        let pitch = 0.07 * (time * 0.17).sin() + lean.y * 0.16;
        let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
        v.view = [cy, sy * sp, -sy * cp, 0.0, cp, sp, sy, -cy * sp, cy * cp];
        let angle = -2.2 + time * 0.27;
        let reach = 48.8 + 1.4 * (angle * 2.0 + time * 0.11).sin();
        let bright = if since > 90.0 {
            1.0
        } else if big {
            smooth(2.0, 4.2, time)
        } else {
            smooth(1.2, 3.4, time)
        };
        v.spark = [angle.cos() * reach, angle.sin() * reach * 0.97, (angle + 0.6).sin() * 7.0, bright];
        v.lean = [lean.x, lean.y];
        v.glance = [lean.x * 1.4, lean.y * 1.4];

        let scene = &tools.targets[0];
        self.fine = scene.width as f32 / width as f32;
        let own = view.scale * self.fine;
        v.fine = self.fine.max(0.8);
        let (wide, high) = (scene.width as f32, scene.height as f32);
        v.screen = [wide, high];
        let spot = view.spot;
        let unit = spot.radius * own / REACH;
        let (x, y) = (spot.center.x * own, spot.center.y * own);
        v.mark = [x, y, unit];
        v.sides = [-x / unit, -y / unit, (wide - x) / unit, (high - y) / unit];

        let gap = view.words.iter().map(|words| words.distance_to_pos(spot.center)).fold(f32::MAX, f32::min) - spot.radius;
        let (edge, quiet) = if !view.words.is_empty() && gap > 30.0 { (gap.min(EDGE_CALM), 1.0) } else { (EDGE_CALM, 0.0) };
        let flight = if big && self.arriving { 1.0 - smooth(COLLAPSE - 0.4, COLLAPSE, since) } else { 0.0 };
        v.edge = (edge + (EDGE_FLIGHT - edge) * flight) * own;
        v.quiet = quiet + (1.0 - quiet) * flight;
        v.ragged = flight;
        v.grain = 1.0 / (EDGE_FLIGHT * own);
        v.darkest = (DARKEST / spot.dim).min(1.0);
        for (i, place) in v.words.chunks_exact_mut(4).enumerate() {
            let words = view.words.get(i).map(|words| {
                let (center, half) = (words.center(), words.size() / 2.0);
                [center.x, center.y, half.x, half.y].map(|v| v * own)
            });
            place.copy_from_slice(&words.unwrap_or([0.0, 0.0, -1e6, -1e6]));
        }
        let share = GRADES[tools.grade].share;
        let calm = (CALM as f32 * share).round() as usize;
        v.keep = calm.min(faint) as i32;
        v.spare = if self.extra { 1.0 - smooth(THIN[0], THIN[1], since) } else { 0.0 };
        v.share = 1450.0 / (v.keep as f32 + v.spare * (faint as f32 - v.keep as f32));
    }

    fn faint(&self, tools: &Tools) -> usize {
        let most = if self.extra { FULL } else { CALM };
        ((most as f32 * GRADES[tools.grade].share).round() as usize).min(tools.store.stored)
    }

    unsafe fn draw_stars(&mut self, gl: &glow::Context, tools: &mut Tools) {
        unsafe {
            let query = if tools.timer && tools.asked.len() < 4 { gl.create_query().ok() } else { None };
            if let Some(query) = query {
                gl.begin_query(TIME_ELAPSED, query);
            }
            let faint = self.faint(tools) as i32;
            tools.paint_into(gl, 0);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func(glow::ONE, glow::ONE);
            tools.start(gl, 0, &self.values);
            gl.bind_vertex_array(Some(tools.store.few));
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, FEW as i32);
            gl.bind_vertex_array(Some(tools.store.faint));
            for side in 0..2 {
                gl.uniform_1_i32(tools.at(0, "first"), (FEW + side * FULL) as i32);
                gl.uniform_1_f32(tools.at(0, "facing"), if side == 1 { -1.0 } else { 1.0 });
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, faint);
            }
            gl.bind_vertex_array(Some(tools.none));
            tools.start(gl, 1, &self.values);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.disable(glow::BLEND);
            for level in 1..tools.targets.len() {
                tools.pass(gl, 2, level - 1, level, &mut self.values);
            }
            gl.enable(glow::BLEND);
            for level in (2..tools.targets.len()).rev() {
                tools.pass(gl, 3, level, level - 1, &mut self.values);
            }
            gl.disable(glow::BLEND);
            if let Some(query) = query {
                gl.end_query(TIME_ELAPSED);
                tools.asked.push(query);
            }
        }
    }
}

fn tint(values: &mut Values, look: &Look) {
    let linear = |color: Color32| {
        [color.r(), color.g(), color.b()].map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        })
    };
    let [ground, bright, warm, cold] = [look.base, look.ink, look.accent, look.deep].map(linear);
    let mix = |make: &dyn Fn(usize) -> f32| [make(0), make(1), make(2)];
    let palette = if look.dark {
        [mix(&|i| cold[i] * 0.3), cold, warm, mix(&|i| bright[i] * 0.8 + 0.2)]
    } else {
        [
            mix(&|i| cold[i] * 0.55 + warm[i] * 0.45),
            mix(&|i| cold[i] * 0.2 + warm[i] * 0.8),
            mix(&|i| warm[i] * 0.8),
            mix(&|i| bright[i] * 0.6 + warm[i] * 0.12),
        ]
    };
    values.palette.copy_from_slice(palette.as_flattened());
    values.ground = ground;
    values.day = if look.dark { 0.0 } else { 1.0 };
}

unsafe fn compile(gl: &glow::Context) -> Vec<glow::Program> {
    unsafe {
        SOURCES
            .iter()
            .filter_map(|sources| {
                let program = gl.create_program().ok()?;
                for (kind, source) in [glow::VERTEX_SHADER, glow::FRAGMENT_SHADER].into_iter().zip(sources) {
                    let shader = gl.create_shader(kind).ok()?;
                    gl.shader_source(shader, source);
                    gl.compile_shader(shader);
                    gl.attach_shader(program, shader);
                    gl.delete_shader(shader);
                }
                gl.link_program(program);
                Some(program)
            })
            .collect()
    }
}

unsafe fn make_room(gl: &glow::Context, stored: usize) -> Result<Store, String> {
    unsafe {
        let buffer = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
        gl.buffer_data_size(glow::ARRAY_BUFFER, ((FEW + stored) * BYTES) as i32, glow::STATIC_DRAW);
        let list = |from: usize| -> Result<glow::VertexArray, String> {
            let list = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(list));
            for (index, kind, offset) in [(0, glow::SHORT, 0), (1, glow::UNSIGNED_BYTE, 8)] {
                gl.enable_vertex_attrib_array(index);
                gl.vertex_attrib_pointer_f32(index, 4, kind, true, BYTES as i32, (from + offset) as i32);
                gl.vertex_attrib_divisor(index, 1);
            }
            gl.bind_vertex_array(None);
            Ok(list)
        };
        Ok(Store { buffer, few: list(0)?, faint: list(FEW * BYTES)?, stored })
    }
}

impl Tools {
    fn at(&self, program: usize, name: &str) -> Option<&glow::UniformLocation> {
        self.programs[program].uniforms.iter().find(|(own, _)| own == name).map(|(_, at)| at)
    }

    unsafe fn start(&self, gl: &glow::Context, program: usize, values: &Values) {
        let program = &self.programs[program];
        unsafe {
            gl.use_program(Some(program.id));
            for (name, at) in &program.uniforms {
                values.send(gl, name, Some(at));
            }
        }
    }

    unsafe fn paint_into(&self, gl: &glow::Context, level: usize) {
        let target = &self.targets[level];
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.frame));
            gl.viewport(0, 0, target.width, target.height);
        }
    }

    unsafe fn pass(&self, gl: &glow::Context, program: usize, from: usize, to: usize, values: &mut Values) {
        let source = &self.targets[from];
        values.texel = [1.0 / source.width as f32, 1.0 / source.height as f32];
        unsafe {
            self.start(gl, program, values);
            gl.bind_texture(glow::TEXTURE_2D, Some(source.texture));
            self.paint_into(gl, to);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }

    unsafe fn make_targets(&mut self, gl: &glow::Context, width: i32, height: i32, scale: f32) -> bool {
        let Grade { pixels, detail, .. } = GRADES[self.grade];
        let detail = if scale >= 1.75 { detail.min(1.25) } else { detail };
        let fine = detail.min((pixels / (width as f32 * height as f32)).sqrt());
        let [w, h] = [width, height].map(|v| ((v as f32 * fine).round() as i32).max(1));
        if self.targets.first().is_some_and(|scene| scene.width == w && scene.height == h) {
            return false;
        }
        self.drop_targets(gl);
        let levels = (w.min(h).ilog2() as i32 - 3).clamp(1, 7);
        for level in 0..=levels {
            let [width, height] = [w, h].map(|v| (v as u32).div_ceil(1 << level).max(1) as i32);
            unsafe {
                let (Ok(texture), Ok(frame)) = (gl.create_texture(), gl.create_framebuffer()) else {
                    continue;
                };
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.tex_storage_2d(glow::TEXTURE_2D, 1, glow::RGBA16F, width, height);
                for (key, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
                }
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
                self.targets.push(Target { texture, frame, width, height });
            }
        }
        true
    }

    fn drop_targets(&mut self, gl: &glow::Context) {
        for target in self.targets.drain(..) {
            unsafe {
                gl.delete_framebuffer(target.frame);
                gl.delete_texture(target.texture);
            }
        }
    }

    unsafe fn slim(&mut self, gl: &glow::Context) {
        let calm = ((CALM as f32 * GRADES[self.grade].share).round() as usize).min(self.store.stored);
        unsafe {
            let Ok(store) = make_room(gl, calm) else {
                return;
            };
            gl.bind_buffer(glow::COPY_READ_BUFFER, Some(self.store.buffer));
            gl.copy_buffer_sub_data(glow::COPY_READ_BUFFER, glow::ARRAY_BUFFER, 0, 0, ((FEW + calm) * BYTES) as i32);
            gl.bind_buffer(glow::COPY_READ_BUFFER, None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            let old = std::mem::replace(&mut self.store, store);
            gl.delete_vertex_array(old.few);
            gl.delete_vertex_array(old.faint);
            gl.delete_buffer(old.buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::*;

    #[test]
    fn the_mark_stands_on_the_right_and_leaves_the_column_free() {
        let spot = spot_for(vec2(1310.0, 774.0), None);
        assert!(spot.center.x - spot.radius > 730.0 && spot.center.x + spot.radius < 1310.0);
        assert_eq!((spot.center.y, spot.dim), (387.0, 1.0));
        let narrow = spot_for(vec2(900.0, 700.0), None);
        assert!(narrow.dim < 0.5);
        let corner = Corner { left: 280.0, right: 800.0, bottom: 260.0 };
        let small = spot_for(vec2(820.0, 700.0), Some(corner));
        assert!(small.center.y + small.radius < 260.0 && small.dim == 1.0, "{small:?}");
    }

    #[test]
    fn cards_get_what_they_can_bear() {
        assert_eq!(grade_for("ANGLE (NVIDIA, NVIDIA GeForce GTX 1060 6GB Direct3D11)"), 0);
        assert_eq!(grade_for("ANGLE (AMD, AMD Radeon RX 6600 Direct3D11)"), 0);
        assert_eq!(grade_for("ANGLE (AMD, AMD Radeon(TM) Graphics Direct3D11)"), 3);
        assert_eq!(grade_for("ANGLE (AMD, AMD Radeon 780M Graphics Direct3D11)"), 2);
        assert_eq!(grade_for("ANGLE (Intel, Intel(R) UHD Graphics 630 Direct3D11)"), 3);
        assert_eq!(grade_for("ANGLE (Intel, Intel(R) Arc(TM) Graphics Direct3D11)"), 2);
        assert_eq!(grade_for("ANGLE (Intel, Intel(R) Arc(TM) A770 Graphics Direct3D11)"), 0);
    }
}
