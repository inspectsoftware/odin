use std::io::Cursor;

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::package::Trouble;

const MAX_BYTES: usize = 5_000_000;
const MAX_PIXELS: u64 = 50_000_000;
const MAX_SIDE: u32 = 2560;
const QUALITY: u8 = 86;
const BASE64: GeneralPurpose =
    GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true));
const KINDS: [(&str, ImageFormat); 3] = [("png", ImageFormat::Png), ("jpeg", ImageFormat::Jpeg), ("webp", ImageFormat::WebP)];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    kind: &'static str,
    bytes: Vec<u8>,
}

impl Picture {
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() > MAX_BYTES {
            return None;
        }
        let format = image::guess_format(&bytes).ok()?;
        let (kind, _) = KINDS.into_iter().find(|(_, known)| *known == format)?;
        let (width, height) = ImageReader::with_format(Cursor::new(&bytes), format).into_dimensions().ok()?;
        let pixels = u64::from(width) * u64::from(height);
        (1..=MAX_PIXELS).contains(&pixels).then_some(Self { kind, bytes })
    }

    pub fn from_photo(bytes: &[u8]) -> Result<Self, Trouble> {
        let small = shrunk(bytes).ok_or(Trouble::Unreadable)?;
        let mut out = Vec::new();
        let written = if is_see_through(&small) {
            small.into_rgba8().write_to(&mut Cursor::new(&mut out), ImageFormat::WebP)
        } else {
            small.into_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut out, QUALITY))
        };
        written.map_err(|_| Trouble::Unreadable)?;
        Self::from_bytes(out).ok_or(Trouble::TooLarge)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn from_data_url(text: &str) -> Option<Self> {
        if text.len() > MAX_BYTES / 5 * 7 {
            return None;
        }
        let (kind, body) = text.strip_prefix("data:image/")?.split_once(";base64,")?;
        Self::from_bytes(BASE64.decode(body).ok()?).filter(|picture| picture.kind == kind)
    }

    pub(crate) fn data_url(&self) -> String {
        format!("data:image/{};base64,{}", self.kind, BASE64.encode(&self.bytes))
    }
}

fn shrunk(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS * 2 {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    if width.max(height) > MAX_SIDE {
        image = image.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle);
    }
    image.apply_orientation(orientation);
    Some(image)
}

fn is_see_through(image: &DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel[3] < 255)
}

#[cfg(test)]
pub(crate) mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    pub(crate) fn png(width: u32, height: u32, alpha: u8) -> Vec<u8> {
        let mut out = Vec::new();
        RgbaImage::from_pixel(width, height, Rgba([200, 120, 40, alpha])).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn a_picture_survives_the_way_through_text() {
        let picture = Picture::from_bytes(png(3, 2, 255)).unwrap();
        let text = picture.data_url();
        assert_eq!(Picture::from_data_url(&text), Some(picture));
        assert!(Picture::from_data_url(&text.replace("image/png", "image/jpeg")).is_none());
        assert!(Picture::from_data_url(&text.replace(";base64", "")).is_none());
        assert!(Picture::from_data_url(&text[..60]).is_none());
        assert!(Picture::from_data_url(&format!("data:image/png;base64,{}", "A".repeat(8_000_000))).is_none());
    }

    #[test]
    fn a_huge_canvas_in_a_small_file_is_refused() {
        let mut bytes = png(1, 1, 255);
        bytes[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
        assert!(Picture::from_bytes(bytes.clone()).is_none());
        assert_eq!(Picture::from_photo(&bytes), Err(Trouble::Unreadable));
        assert!(Picture::from_bytes(b"<svg onload=alert(1)></svg>".to_vec()).is_none());
        assert!(Picture::from_bytes(Vec::new()).is_none());
    }

    #[test]
    fn photos_get_smaller_and_keep_their_transparency() {
        let photo = Picture::from_photo(&png(2600, 100, 255)).unwrap();
        assert_eq!(photo.kind, "jpeg");
        assert_eq!(image::load_from_memory(photo.bytes()).unwrap().width(), 2560);
        let glass = Picture::from_photo(&png(8, 8, 90)).unwrap();
        assert_eq!(image::load_from_memory(glass.bytes()).unwrap().to_rgba8()[(0, 0)], Rgba([200, 120, 40, 90]));
    }

    #[test]
    fn hidden_data_of_a_photo_is_left_out() {
        let mut bytes = Vec::new();
        image::RgbImage::from_pixel(4, 2, image::Rgb([9, 9, 9])).write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg).unwrap();
        let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0SECRET PLACE";
        let mut tagged = bytes[..2].to_vec();
        tagged.extend([0xff, 0xe1]);
        tagged.extend((exif.len() as u16 + 2).to_be_bytes());
        tagged.extend(exif);
        tagged.extend(&bytes[2..]);
        let clean = Picture::from_photo(&tagged).unwrap();
        assert!(!clean.bytes().windows(6).any(|part| part == b"SECRET"));
        let turned = image::load_from_memory(clean.bytes()).unwrap();
        assert_eq!((turned.width(), turned.height()), (2, 4));
    }
}
