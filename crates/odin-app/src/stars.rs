use std::f64::consts::{PI, TAU};

const WING: (f64, f64, [[f64; 7]; 6]) = (
    41.83,
    96.02,
    [
        [45.5, 43.5, 102.0, 0.0, 1.0, 52.39, 5.72],
        [37.3, 32.3, 164.0, 0.0, 1.0, 79.79, 31.47],
        [40.3, 35.3, 164.0, 0.0, 0.0, 29.3, 38.05],
        [49.99, 49.99, 0.0, 0.0, 1.0, 64.9, 16.53],
        [50.36, 50.36, 0.0, 0.0, 0.0, 17.18, 60.66],
        [40.3, 35.3, 164.0, 0.0, 0.0, 41.83, 96.02],
    ],
);

const FAINT: u8 = 0;
const BRIGHT: u8 = 1;
const SKY: u8 = 2;
const TRAIL: u8 = 3;
const SPARK: u8 = 4;

const TRAILS: usize = 2600;
const SKIES: usize = 620;
const SPARKLING: usize = 150;
const MIDDLE: usize = 7000;
pub const FEW: usize = 1 + TRAILS + SKIES + SPARKLING + MIDDLE;
pub const BYTES: usize = 12;

const ROWS: usize = 32;
const CELL: f64 = 0.5;
const SIDE: usize = 200;

struct Random(u32);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }

    fn more(&mut self) -> f64 {
        -(1.0 - self.next() * 0.9999).ln()
    }
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Hills(Vec<f64>);

impl Hills {
    fn new(seed: u32) -> Self {
        let mut random = Random(seed);
        Self((0..4096).map(|_| random.next()).collect())
    }

    fn at(&self, x: f64, y: f64) -> f64 {
        let (i, j) = (x.floor() as i64, y.floor() as i64);
        let grid = |x: i64, y: i64| self.0[(((y & 63) << 6) | (x & 63)) as usize];
        let ease = |t: f64| t * t * (3.0 - 2.0 * t);
        let (u, v) = (ease(x - x.floor()), ease(y - y.floor()));
        (grid(i, j) * (1.0 - u) + grid(i + 1, j) * u) * (1.0 - v) + (grid(i, j + 1) * (1.0 - u) + grid(i + 1, j + 1) * u) * v
    }
}

fn outline() -> Vec<[f64; 2]> {
    let (x, y, arcs) = WING;
    let mut points = vec![[x, y]];
    for [rx, ry, tilt, large, sweep, x2, y2] in arcs {
        let [x1, y1] = points[points.len() - 1];
        let (s, c) = tilt.to_radians().sin_cos();
        let ux = (c * (x1 - x2) + s * (y1 - y2)) / 2.0 / rx;
        let uy = (-s * (x1 - x2) + c * (y1 - y2)) / 2.0 / ry;
        let d = ux * ux + uy * uy;
        let h = (1.0 / d - 1.0).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
        let (cx, cy) = (h * uy, -h * ux);
        let from = (uy - cy).atan2(ux - cx);
        let mut turn = (-uy - cy).atan2(-ux - cx) - from;
        if sweep == 1.0 && turn < 0.0 {
            turn += TAU;
        } else if sweep == 0.0 && turn > 0.0 {
            turn -= TAU;
        }
        let steps = (turn.abs() * 60.0).ceil() as usize;
        for step in 1..=steps {
            let a = from + turn * step as f64 / steps as f64;
            let (x, y) = ((a.cos() + cx) * rx, (a.sin() + cy) * ry);
            points.push([c * x - s * y + (x1 + x2) / 2.0, s * x + c * y + (y1 + y2) / 2.0]);
        }
    }
    points.into_iter().map(|[x, y]| [x - 50.0, y - 50.0]).collect()
}

fn heat_at(x: f64, y: f64) -> f64 {
    (1.0 - ((x - 48.0) * -80.0 + (y + 29.0) * 59.0) / 9881.0).clamp(0.0, 1.0)
}

struct Place {
    x: f64,
    y: f64,
    lit: f64,
    half: f64,
}

struct Plan {
    wing: Vec<Place>,
    around: Vec<Place>,
    rows: Vec<Vec<f64>>,
}

impl Plan {
    fn inside(rows: &[Vec<f64>], x: f64, y: f64) -> bool {
        let row = ((y + 50.0) * ROWS as f64 + 0.5).floor();
        row >= 0.0 && rows.get(row as usize).is_some_and(|row| row.chunks_exact(2).any(|edge| x > edge[0] && x < edge[1]))
    }

    fn new() -> Self {
        let points = outline();
        let scale = ROWS as f64;
        let mut rows = vec![Vec::new(); 100 * ROWS];
        let mut far = vec![99.0_f64; SIDE * SIDE];
        for (n, &[x, y]) in points.iter().enumerate() {
            let [x0, y0] = points[if n == 0 { points.len() - 1 } else { n - 1 }];
            let mut row = ((y.min(y0) + 50.0) * scale).ceil();
            while row < (y.max(y0) + 50.0) * scale {
                rows[row as usize].push(x0 + (row / scale - 50.0 - y0) / (y - y0) * (x - x0));
                row += 1.0;
            }
            let near = |v: f64| {
                let cell = ((v + 50.0) / CELL).floor() as usize;
                cell.saturating_sub(7)..(cell + 8).min(SIDE)
            };
            for j in near(y) {
                for i in near(x) {
                    let d = ((i as f64 + 0.5) * CELL - 50.0 - x).hypot((j as f64 + 0.5) * CELL - 50.0 - y);
                    let cell = &mut far[j * SIDE + i];
                    *cell = cell.min(d);
                }
            }
        }
        rows.iter_mut().for_each(|row| row.sort_by(f64::total_cmp));

        let hills = Hills::new(5);
        let (mut wing, mut around) = (Vec::new(), Vec::new());
        let (mut sum, mut dust) = (0.0, 0.0);
        for j in 0..SIDE {
            for i in 0..SIDE {
                let (x, y) = ((i as f64 + 0.5) * CELL - 50.0, (j as f64 + 0.5) * CELL - 50.0);
                let d = far[j * SIDE + i];
                if !Self::inside(&rows, x, y) {
                    if d > 3.2 {
                        continue;
                    }
                    dust += (-d * 1.1).exp() * (0.2 + heat_at(x, y));
                    around.push([x, y, dust]);
                    if d > CELL {
                        continue;
                    }
                }
                let (r, a) = (x.hypot(y), y.atan2(x));
                let lit = heat_at(x, y);
                let (u, v) = ((a + PI) * 1.7, r * 0.3 - a * 2.4);
                let cloud = 0.6 * hills.at(u, v) + 0.28 * hills.at(u * 2.3 + 9.0, v * 2.1) + 0.12 * hills.at(u * 5.0 + 3.0, v * 4.3);
                sum += (0.18 + 1.1 * lit.powf(1.5)) * (0.5 + 1.05 * smooth(0.2, 0.85, cloud) + 0.95 * (-d * 1.5).exp());
                wing.push([x, y, sum]);
            }
        }
        Self { wing: lots(&wing, sum, 1 << 17), around: lots(&around, dust, 1 << 13), rows }
    }
}

fn lots(list: &[[f64; 3]], total: f64, size: usize) -> Vec<Place> {
    let mut k = 0;
    (0..size)
        .map(|i| {
            while k < list.len() - 1 && list[k][2] < (i as f64 + 0.5) / size as f64 * total {
                k += 1;
            }
            let [x, y, _] = list[k];
            let half = y.atan2(x) - 0.633 + PI;
            Place { x, y, lit: heat_at(x, y), half: half.sin().atan2(half.cos()) / PI }
        })
        .collect()
}

struct Star {
    at: [f64; 3],
    half: f64,
    light: f64,
    size: f64,
    heat: f64,
    kind: u8,
}

fn put(list: &mut Vec<u8>, star: Star) {
    let [x, y, z] = star.at.map(|v| (v * 655.34) as i16);
    for v in [x, y, z, (star.half * 32767.0) as i16] {
        list.extend_from_slice(&v.to_le_bytes());
    }
    list.extend([star.light, star.size, star.heat].map(|v| (v * 255.0) as u8));
    list.push(star.kind);
}

pub fn lay_out(faint: usize) -> Vec<u8> {
    let total = FEW + faint;
    let plan = Plan::new();
    let mut random = Random(77);
    let mut list = Vec::with_capacity(total * BYTES);
    let still = |light, size, heat, kind| Star { at: [0.0; 3], half: 0.0, light, size, heat, kind };
    put(&mut list, still(1.0, 1.0, 1.0, SPARK));
    for _ in 0..TRAILS {
        put(&mut list, still(1.0, 0.0, 1.0, TRAIL));
    }
    for _ in 0..SKIES {
        let light = 0.1 + 0.13 * random.more().powf(1.25);
        let size = random.next();
        put(&mut list, still(light, size, 0.45 + 0.5 * random.next(), SKY));
    }
    let mut n = 1 + TRAILS + SKIES;
    let mut lot = 0.5;
    while n < total {
        if n >= FEW && n.is_multiple_of(36) {
            let r = 16.0 * random.next().powf(1.9);
            let a = random.next() * TAU;
            let at = [a.cos() * r, a.sin() * r, (random.next() - 0.5) * r];
            let half = random.next() - 0.5;
            put(&mut list, Star { at, half, light: 0.3 * (1.0 - r / 16.0).powf(1.6), size: 0.0, heat: 0.8 - r * 0.045, kind: FAINT });
            n += 1;
            continue;
        }
        lot += 0.618_033_988_749_894_9;
        if lot >= 1.0 {
            lot -= 1.0;
        }
        let dust = n >= FEW && n.is_multiple_of(29);
        let (places, chosen) = if dust { (&plan.around, random.next()) } else { (&plan.wing, lot) };
        let place = &places[(chosen * places.len() as f64) as usize];
        let x = place.x + (random.next() - 0.5) * CELL;
        let y = place.y + (random.next() - 0.5) * CELL;
        if !dust && !Plan::inside(&plan.rows, x, y) {
            continue;
        }
        let (lit, half) = (place.lit, place.half);
        let z = (lit - 0.5) * 9.0 + (random.next() - 0.5) * 3.0;
        let heat = 0.17 + 0.72 * lit * (0.45 + 0.55 * lit);
        if n >= FEW {
            let light = (0.45 + 0.6 * lit) * if dust { 0.07 } else { 0.25 };
            put(&mut list, Star { at: [x, y, z], half, light, size: 0.0, heat, kind: FAINT });
        } else {
            let star = n >= FEW - SPARKLING;
            let side = if n % 2 == 1 { -1.0 } else { 1.0 };
            let light = if star { 0.4 + 0.1 * random.more() } else { 0.13 + 0.05 * random.more() };
            let size = if star { 0.3 + 0.3 * random.next() } else { 0.1 + 0.2 * random.next() };
            put(&mut list, Star { at: [x * side, y * side, z], half, light, size, heat: heat + 0.1, kind: BRIGHT });
        }
        n += 1;
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stars_make_the_mark() {
        let stars = lay_out(20_000);
        assert_eq!(stars.len(), (FEW + 20_000) * BYTES);
        let kinds = |kind| stars.chunks_exact(BYTES).filter(|star| star[11] == kind).count();
        assert_eq!([SPARK, TRAIL, SKY, BRIGHT, FAINT].map(kinds), [1, TRAILS, SKIES, MIDDLE + SPARKLING, 20_000]);
        let furthest = stars
            .chunks_exact(BYTES)
            .map(|star| {
                let at = |i| f64::from(i16::from_le_bytes([star[i], star[i + 1]])) / 655.34;
                at(0).hypot(at(2))
            })
            .fold(0.0, f64::max);
        assert!((45.0..50.0).contains(&furthest), "{furthest}");
    }

    #[test]
    fn more_stars_only_add_to_the_mark() {
        let few = lay_out(5_000);
        assert!(lay_out(9_000).starts_with(&few));
    }
}
