use std::f64::consts::TAU;

use crate::{Kind, Pack};

pub const RATE: u32 = 48_000;

const ATTACK: f64 = 0.0008;
const FADED: f64 = 0.001;
const SAMPLE: [(Kind, f64); 9] = [
    (Kind::Click, 0.12),
    (Kind::Key, 0.36),
    (Kind::Key, 0.47),
    (Kind::Key, 0.56),
    (Kind::Key, 0.69),
    (Kind::Space, 0.8),
    (Kind::Enter, 0.98),
    (Kind::TabOpen, 1.35),
    (Kind::TabClose, 1.8),
];

#[derive(Clone, Copy)]
enum Source {
    Tone { to: f64 },
    Noise { q: f64 },
}

#[derive(Clone, Copy)]
struct Layer {
    source: Source,
    pitch: f64,
    seconds: f64,
    level: f64,
    at: f64,
    attack: f64,
}

fn tone(pitch: f64, seconds: f64, level: f64, at: f64) -> Layer {
    Layer { source: Source::Tone { to: pitch }, pitch, seconds, level, at, attack: ATTACK }
}

fn slide(pitch: f64, to: f64, seconds: f64, level: f64, at: f64) -> Layer {
    Layer { source: Source::Tone { to }, ..tone(pitch, seconds, level, at) }
}

fn noise(pitch: f64, seconds: f64, level: f64, q: f64, at: f64) -> Layer {
    Layer { source: Source::Noise { q }, ..tone(pitch, seconds, level, at) }
}

fn wood(pitch: f64, level: f64, at: f64) -> Vec<Layer> {
    vec![
        slide(pitch, pitch * 0.72, 0.055, level, at),
        tone(pitch * 2.4, 0.025, level * 0.3, at),
        noise(pitch * 3.2, 0.018, level * 1.2, 1.4, at),
    ]
}

fn stone(pitch: f64, level: f64, at: f64) -> Vec<Layer> {
    vec![noise(pitch, 0.03, level * 2.4, 5.0, at), tone(pitch * 0.9, 0.018, level * 0.3, at)]
}

fn metal(pitch: f64, level: f64, seconds: f64, at: f64) -> Vec<Layer> {
    vec![
        tone(pitch, seconds, level, at),
        tone(pitch * 2.76, seconds * 0.55, level * 0.45, at),
        tone(pitch * 5.4, seconds * 0.25, level * 0.2, at),
        noise(6500.0, 0.012, level * 0.8, 0.8, at),
    ]
}

fn press(pitch: f64, level: f64, release: f64, at: f64) -> Vec<Layer> {
    vec![
        slide(pitch, pitch * 0.65, 0.06, level, at),
        noise(1500.0, 0.024, level * 1.1, 0.8, at),
        noise(2900.0, 0.013, level * 0.45, 1.2, at + release),
    ]
}

fn felt(pitch: f64, level: f64, at: f64) -> Vec<Layer> {
    vec![
        Layer { attack: 0.004, ..tone(pitch, 0.09, level, at) },
        Layer { attack: 0.003, ..noise(pitch * 2.0, 0.045, level * 0.9, 0.7, at) },
    ]
}

fn raven(kind: Kind) -> Vec<Layer> {
    match kind {
        Kind::Click => stone(2600.0, 0.5, 0.0),
        Kind::Key => wood(640.0, 0.26, 0.0),
        Kind::Space => wood(400.0, 0.34, 0.0),
        Kind::Enter => [wood(470.0, 0.32, 0.0), stone(2100.0, 0.22, 0.04)].concat(),
        Kind::Back => stone(1650.0, 0.3, 0.0),
        Kind::TabOpen => [wood(520.0, 0.32, 0.0), wood(780.0, 0.32, 0.07)].concat(),
        Kind::TabClose => [wood(700.0, 0.32, 0.0), wood(430.0, 0.32, 0.07)].concat(),
        Kind::On => [wood(560.0, 0.3, 0.0), stone(3000.0, 0.24, 0.04)].concat(),
        Kind::Off => [wood(400.0, 0.3, 0.0), stone(1800.0, 0.24, 0.04)].concat(),
        Kind::Start => {
            [wood(390.0, 0.36, 0.0), wood(520.0, 0.36, 0.13), wood(780.0, 0.36, 0.26), stone(2400.0, 0.2, 0.42)].concat()
        }
        Kind::Download => [wood(620.0, 0.34, 0.0), wood(930.0, 0.34, 0.1), stone(2700.0, 0.2, 0.2)].concat(),
    }
}

fn forge(kind: Kind) -> Vec<Layer> {
    match kind {
        Kind::Click => metal(2300.0, 0.16, 0.07, 0.0),
        Kind::Key => metal(1700.0, 0.13, 0.05, 0.0),
        Kind::Space => metal(980.0, 0.17, 0.08, 0.0),
        Kind::Enter => metal(1240.0, 0.18, 0.16, 0.0),
        Kind::Back => metal(2050.0, 0.12, 0.045, 0.0),
        Kind::TabOpen => [metal(1180.0, 0.18, 0.12, 0.0), metal(1570.0, 0.2, 0.34, 0.07)].concat(),
        Kind::TabClose => [metal(1570.0, 0.17, 0.1, 0.0), metal(1050.0, 0.2, 0.24, 0.07)].concat(),
        Kind::On => metal(1760.0, 0.19, 0.22, 0.0),
        Kind::Off => metal(1180.0, 0.19, 0.14, 0.0),
        Kind::Start => [metal(590.0, 0.22, 0.5, 0.0), metal(885.0, 0.22, 1.1, 0.19)].concat(),
        Kind::Download => [metal(1320.0, 0.18, 0.24, 0.0), metal(1980.0, 0.18, 0.5, 0.11)].concat(),
    }
}

fn keys(kind: Kind) -> Vec<Layer> {
    match kind {
        Kind::Click => [stone(3100.0, 0.5, 0.0), stone(2300.0, 0.25, 0.05)].concat(),
        Kind::Key => press(210.0, 0.32, 0.06, 0.0),
        Kind::Space => [press(135.0, 0.42, 0.08, 0.0), vec![noise(900.0, 0.04, 0.24, 0.9, 0.0)]].concat(),
        Kind::Enter => [press(165.0, 0.42, 0.075, 0.0), vec![noise(2100.0, 0.02, 0.22, 1.0, 0.012)]].concat(),
        Kind::Back => press(250.0, 0.3, 0.05, 0.0),
        Kind::TabOpen => [press(190.0, 0.34, 0.05, 0.0), press(260.0, 0.32, 0.05, 0.08)].concat(),
        Kind::TabClose => [press(260.0, 0.32, 0.05, 0.0), press(170.0, 0.36, 0.05, 0.08)].concat(),
        Kind::On => press(290.0, 0.36, 0.035, 0.0),
        Kind::Off => press(180.0, 0.36, 0.035, 0.0),
        Kind::Start => [
            press(170.0, 0.38, 0.06, 0.0),
            press(210.0, 0.34, 0.06, 0.1),
            press(250.0, 0.34, 0.06, 0.19),
            press(140.0, 0.42, 0.08, 0.34),
        ]
        .concat(),
        Kind::Download => {
            [press(210.0, 0.34, 0.05, 0.0), press(260.0, 0.34, 0.05, 0.09), press(320.0, 0.34, 0.05, 0.18)].concat()
        }
    }
}

fn quiet(kind: Kind) -> Vec<Layer> {
    match kind {
        Kind::Click => felt(420.0, 0.12, 0.0),
        Kind::Key => felt(330.0, 0.1, 0.0),
        Kind::Space => felt(230.0, 0.13, 0.0),
        Kind::Enter => felt(270.0, 0.13, 0.0),
        Kind::Back => felt(380.0, 0.09, 0.0),
        Kind::TabOpen => [felt(300.0, 0.12, 0.0), felt(400.0, 0.12, 0.08)].concat(),
        Kind::TabClose => [felt(400.0, 0.12, 0.0), felt(280.0, 0.12, 0.08)].concat(),
        Kind::On => felt(440.0, 0.13, 0.0),
        Kind::Off => felt(300.0, 0.13, 0.0),
        Kind::Start => [felt(220.0, 0.14, 0.0), felt(330.0, 0.14, 0.16)].concat(),
        Kind::Download => [felt(330.0, 0.13, 0.0), felt(495.0, 0.13, 0.12)].concat(),
    }
}

struct Random(u64);

impl Random {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((bits ^ (bits >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn swing(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }

    fn vary(&mut self, by: f64) -> f64 {
        1.0 + self.swing() * by
    }
}

struct BandPass {
    gain: f64,
    near: f64,
    far: f64,
    inputs: [f64; 2],
    outputs: [f64; 2],
}

impl BandPass {
    fn new(pitch: f64, q: f64) -> Self {
        let angle = TAU * pitch / f64::from(RATE);
        let alpha = angle.sin() / (2.0 * q);
        let whole = 1.0 + alpha;
        Self {
            gain: alpha / whole,
            near: -2.0 * angle.cos() / whole,
            far: (1.0 - alpha) / whole,
            inputs: [0.0; 2],
            outputs: [0.0; 2],
        }
    }

    fn pass(&mut self, input: f64) -> f64 {
        let output = self.gain * (input - self.inputs[1]) - self.near * self.outputs[0] - self.far * self.outputs[1];
        self.inputs = [input, self.inputs[0]];
        self.outputs = [output, self.outputs[0]];
        output
    }
}

fn frames(seconds: f64) -> usize {
    (seconds * f64::from(RATE)).round() as usize
}

impl Layer {
    fn length(&self) -> f64 {
        self.attack + self.seconds
    }

    fn loudness(&self, time: f64) -> f64 {
        if time < self.attack { time / self.attack } else { FADED.powf((time - self.attack) / self.seconds) }
    }

    fn add_to(&self, out: &mut [f32], pitch: f64, force: f64, random: &mut Random) {
        let rate = f64::from(RATE);
        let place = out.iter_mut().skip(frames(self.at)).take(frames(self.length()));
        let times = (0..).map(|frame| f64::from(frame) / rate);
        let level = self.level * force;
        match self.source {
            Source::Tone { to } => {
                let mut phase = 0.0;
                for (slot, time) in place.zip(times) {
                    *slot += (sine(phase) * level * self.loudness(time)) as f32;
                    phase += self.pitch * pitch * (to / self.pitch).powf(time / self.length()) / rate;
                }
            }
            Source::Noise { q } => {
                let mut filter = BandPass::new(self.pitch * pitch, q);
                for (slot, time) in place.zip(times) {
                    *slot += (filter.pass(random.swing()) * level * self.loudness(time)) as f32;
                }
            }
        }
    }
}

fn sine(phase: f64) -> f64 {
    (phase * TAU).sin()
}

fn mix(layers: &[Layer], pitch: f64, force: f64, random: &mut Random) -> Vec<f32> {
    let end = layers.iter().map(|layer| frames(layer.at) + frames(layer.length())).max();
    let mut out = vec![0.0; end.unwrap_or(0)];
    for layer in layers {
        layer.add_to(&mut out, pitch, force, random);
    }
    out
}

fn layers(pack: Pack, kind: Kind) -> Vec<Layer> {
    match pack {
        Pack::Raven => raven(kind),
        Pack::Forge => forge(kind),
        Pack::Keys => keys(kind),
        Pack::Quiet => quiet(kind),
    }
}

pub fn render(pack: Pack, kind: Kind, seed: u64) -> Vec<f32> {
    let mut random = Random(seed);
    let (pitch, force) = match kind {
        Kind::Key | Kind::Space | Kind::Enter | Kind::Back => (random.vary(0.07), random.vary(0.18)),
        _ => (random.vary(0.015), 1.0),
    };
    mix(&layers(pack, kind), pitch, force, &mut random)
}

pub fn render_sample(pack: Pack, seed: u64) -> Vec<f32> {
    let mut out = Vec::new();
    for (step, (kind, at)) in (0..).zip(SAMPLE) {
        let part = render(pack, kind, seed.wrapping_add(step));
        let from = frames(at);
        out.resize(out.len().max(from + part.len()), 0.0);
        for (slot, value) in out[from..].iter_mut().zip(part) {
            *slot += value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |peak, value| peak.max(value.abs()))
    }

    #[test]
    fn every_sound_is_audible_short_and_clean() {
        for pack in Pack::ALL {
            for kind in Kind::ALL {
                for seed in 0..20 {
                    let sound = render(pack, kind, seed);
                    let name = format!("{pack:?} {kind:?} {seed}");
                    assert!(sound.iter().all(|value| value.is_finite()), "{name}");
                    assert!((0.03..0.95).contains(&peak(&sound)), "{name} peak {}", peak(&sound));
                    assert!(sound.len() > 1000 && sound.len() < RATE as usize * 3 / 2, "{name} length {}", sound.len());
                    let first = sound.iter().position(|value| value.abs() > 0.005).unwrap();
                    assert!(first < RATE as usize / 200, "{name} begins at {first}");
                    assert!(peak(&sound[sound.len() - 24..]) < 0.002, "{name} is cut off");
                    assert_eq!(sound[0], 0.0, "{name} begins with a crack");
                }
            }
        }
    }

    #[test]
    fn packs_and_kinds_have_their_own_character() {
        let energy = |sound: &mut dyn Iterator<Item = f32>| sound.map(|value| value * value).sum::<f32>();
        for kind in Kind::ALL {
            for (index, pack) in Pack::ALL.into_iter().enumerate() {
                for other in &Pack::ALL[index + 1..] {
                    let (one, two) = (render(pack, kind, 1), render(*other, kind, 1));
                    let whole = energy(&mut one.iter().copied()) + energy(&mut two.iter().copied());
                    let apart = energy(&mut one.iter().zip(&two).map(|(one, two)| one - two));
                    assert!(apart > whole * 0.3, "{pack:?} {other:?} {kind:?} {}", apart / whole);
                }
            }
        }
        assert!(peak(&render(Pack::Quiet, Kind::Key, 1)) < peak(&render(Pack::Raven, Kind::Key, 1)) / 1.5);
    }

    #[test]
    fn a_seed_repeats_a_sound_and_another_varies_it() {
        for pack in Pack::ALL {
            assert_eq!(render(pack, Kind::Key, 7), render(pack, Kind::Key, 7));
            assert_ne!(render(pack, Kind::Key, 7), render(pack, Kind::Key, 8));
        }
    }

    #[test]
    fn a_tone_has_the_pitch_and_the_fading_of_its_recipe() {
        let sound = mix(&[tone(1000.0, 0.5, 0.5, 0.0)], 1.0, 1.0, &mut Random(0));
        let crossings = sound[..24_000].windows(2).filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0).count();
        assert!((499..=501).contains(&crossings), "{crossings}");
        let half = peak(&sound[frames(0.2508)..frames(0.2528)]);
        assert!((half - 0.5 * 0.001_f32.sqrt()).abs() < 0.001, "{half}");
    }

    #[test]
    fn the_filter_lets_its_own_pitch_through() {
        let gain = |pitch: f64| {
            let mut filter = BandPass::new(2000.0, 5.0);
            let out: Vec<f32> =
                (0..9600).map(|frame| filter.pass(sine(f64::from(frame) * pitch / f64::from(RATE))) as f32).collect();
            peak(&out[4800..])
        };
        assert!((gain(2000.0) - 1.0).abs() < 0.01);
        assert!(gain(500.0) < 0.1 && gain(8000.0) < 0.1);
    }

    #[test]
    fn the_sample_of_a_pack_plays_all_its_parts() {
        for pack in Pack::ALL {
            let sound = render_sample(pack, 3);
            assert!(sound.len() > frames(1.8) && sound.len() < frames(2.6));
            assert!(peak(&sound) < 0.95 && peak(&sound[..frames(0.119)]) == 0.0);
            for (_, at) in SAMPLE {
                assert!(peak(&sound[frames(at)..frames(at + 0.03)]) > 0.02);
            }
        }
    }
}
