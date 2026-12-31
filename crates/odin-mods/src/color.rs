pub type Rgb = [u8; 3];

pub const WHITE: Rgb = [255; 3];
pub const BLACK: Rgb = [0; 3];

const DARK_BELOW: f64 = 0.18;

pub const fn hex(value: u32) -> Rgb {
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

pub fn parse_color(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().map(hex)
}

pub fn color_text([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    std::array::from_fn(|i| {
        let (from, to) = (f64::from(a[i]), f64::from(b[i]));
        (from + (to - from) * t).round() as u8
    })
}

fn to_linear(value: u8) -> f64 {
    let v = f64::from(value) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let encoded = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0).round() as u8
}

fn luminance(color: Rgb) -> f64 {
    let [r, g, b] = color.map(to_linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn is_dark(color: Rgb) -> bool {
    luminance(color) < DARK_BELOW
}

pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn readable(color: Rgb, on: Rgb, ratio: f64) -> Rgb {
    let target = if is_dark(on) { WHITE } else { BLACK };
    let mut out = color;
    let mut t = 0.1;
    while contrast(out, on) < ratio && t <= 1.0 {
        out = mix(color, target, t);
        t += 0.1;
    }
    out
}

fn to_oklab(color: Rgb) -> [f64; 3] {
    let [r, g, b] = color.map(to_linear);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn from_oklab([l, a, b]: [f64; 3]) -> Rgb {
    let x = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let y = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let z = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z,
        -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z,
        -0.0041960863 * x - 0.7034186147 * y + 1.7076147010 * z,
    ]
    .map(from_linear)
}

pub fn mix_oklab(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let (a, b) = (to_oklab(a), to_oklab(b));
    from_oklab(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_six_digits_are_a_color() {
        assert_eq!(parse_color("#ABCDEF"), Some([0xab, 0xcd, 0xef]));
        for bad in ["", "#", "abcdef", "#abcde", "#abcdefa", "#+12345", "#ééé", "red", "#12 456"] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
        assert_eq!(color_text([1, 0xab, 255]), "#01abff");
    }

    #[test]
    fn oklab_keeps_its_ends_and_greys() {
        for color in [WHITE, BLACK, [0x6a, 0x56, 0x36], [0xff, 0x00, 0x00]] {
            assert_eq!(mix_oklab(color, WHITE, 0.0), color);
            assert_eq!(mix_oklab(BLACK, color, 1.0), color);
        }
        let [r, g, b] = mix_oklab(BLACK, WHITE, 0.5);
        assert_eq!([r, g, b], [99; 3]);
    }

    #[test]
    fn every_color_becomes_readable() {
        for on in [BLACK, [90, 90, 90], [118, 118, 118], [200, 180, 40], WHITE] {
            for color in [BLACK, on, WHITE, [229, 72, 77]] {
                assert!(contrast(readable(color, on, 4.5), on) >= 4.5, "{color:?} on {on:?}");
            }
        }
    }
}
