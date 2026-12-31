use crate::RATE;

const LONGEST: usize = 3 * RATE as usize;
const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xfffe;

struct Format {
    kind: u16,
    channels: usize,
    rate: u32,
    sample: usize,
}

fn number(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

impl Format {
    fn read(part: &[u8]) -> Option<Self> {
        let kind = match number(part, 0)? {
            EXTENSIBLE => number(part, 24)?,
            kind => kind,
        };
        let format = Self { kind, channels: number(part, 2)?.into(), rate: long(part, 4)?, sample: usize::from(number(part, 14)?) / 8 };
        let known = matches!((kind, format.sample), (PCM, 1..=4) | (FLOAT, 4));
        (known && (1..=8).contains(&format.channels) && (8_000..=192_000).contains(&format.rate)).then_some(format)
    }

    fn value(&self, bytes: &[u8]) -> f32 {
        match (self.kind, bytes) {
            (FLOAT, [a, b, c, d]) => Some(f32::from_le_bytes([*a, *b, *c, *d])).filter(|value| value.is_finite()).unwrap_or(0.0),
            (_, [a]) => (f32::from(*a) - 128.0) / 128.0,
            _ => {
                let mut whole = [0; 4];
                whole[4 - bytes.len()..].copy_from_slice(bytes);
                i32::from_le_bytes(whole) as f32 / 2_147_483_648.0
            }
        }
    }
}

pub fn read_wav(file: &[u8]) -> Option<Vec<f32>> {
    if file.get(..4)? != b"RIFF" || file.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut format) = (12, None);
    loop {
        let (name, length) = (file.get(at..at + 4)?, long(file, at + 4)? as usize);
        let rest = file.get(at + 8..)?;
        let part = &rest[..length.min(rest.len())];
        match name {
            b"fmt " => format = Some(Format::read(part)?),
            b"data" => return mono(format.as_ref()?, part),
            _ => {}
        }
        at = at.checked_add(8 + length + length % 2)?;
    }
}

fn mono(format: &Format, data: &[u8]) -> Option<Vec<f32>> {
    let frame = format.sample * format.channels;
    let step = f64::from(format.rate) / f64::from(RATE);
    let most = (LONGEST as f64 * step).ceil() as usize + 1;
    let sound: Vec<f32> = data
        .chunks_exact(frame)
        .take(most)
        .map(|frame| frame.chunks_exact(format.sample).map(|sample| format.value(sample)).sum::<f32>() / format.channels as f32)
        .collect();
    let last = sound.len().checked_sub(1)?;
    let length = ((sound.len() as f64 / step) as usize).min(LONGEST);
    let fade = length.min(RATE as usize / 200);
    let made = (0..length).map(|place| {
        let from = place as f64 * step;
        let (left, part) = ((from as usize).min(last), from.fract() as f32);
        let value = sound[left] + (sound[(left + 1).min(last)] - sound[left]) * part;
        value.clamp(-1.0, 1.0) * ((length - place) as f32 / fade as f32).min(1.0)
    });
    Some(made.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(kind: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        out.extend(kind.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend([0; 6]);
        out.extend(bits.to_le_bytes());
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    #[test]
    fn sounds_of_every_kind_become_the_same() {
        let near = |file: Vec<u8>, frames: usize| {
            let sound = read_wav(&file).unwrap();
            assert_eq!(sound.len(), frames);
            assert!((sound[100] - 0.5).abs() < 0.01, "{}", sound[100]);
        };
        near(wav(PCM, 1, RATE, 16, &0x4000_i16.to_le_bytes().repeat(1000)), 1000);
        near(wav(PCM, 2, RATE / 2, 24, &[0, 0, 0x40].repeat(2000)), 2000);
        near(wav(PCM, 1, RATE * 2, 8, &[192].repeat(2000)), 1000);
        near(wav(FLOAT, 1, RATE, 32, &0.5_f32.to_le_bytes().repeat(1000)), 1000);
    }

    #[test]
    fn long_sounds_are_cut_and_end_softly() {
        let sound = read_wav(&wav(PCM, 1, 8_000, 8, &[255].repeat(80_000))).unwrap();
        assert_eq!(sound.len(), LONGEST);
        assert!(sound[LONGEST - 1] < 0.01 && sound[LONGEST / 2] > 0.9);
    }

    #[test]
    fn strange_files_are_refused() {
        let good = wav(PCM, 1, RATE, 16, &[0; 100]);
        for end in 0..good.len() - 100 {
            assert!(read_wav(&good[..end]).is_none(), "{end}");
        }
        for file in [wav(2, 1, RATE, 16, &[0; 8]), wav(PCM, 0, RATE, 16, &[0; 8]), wav(PCM, 1, 0, 16, &[0; 8]), wav(PCM, 1, RATE, 64, &[0; 8]), wav(PCM, 1, RATE, 16, &[]), b"ID3".to_vec()] {
            assert!(read_wav(&file).is_none());
        }
    }
}
