//! Palette TIFFs, which Pillow opens and the `tiff` crate refuses (it decodes no RGBPalette image).
//!
//! The image's indices are decoded by the `tiff` crate itself, from a copy of the file whose first IFD says
//! BlackIsZero instead of RGBPalette, so every compression and predictor it supports still applies. Each index
//! is then looked up in the ColorMap the way Pillow builds its palette (`TiffImagePlugin`: each 16-bit entry
//! divided by 256).
use image::{DynamicImage, RgbImage};
use std::io::Cursor;
use tiff::decoder::{Decoder, DecodingResult};
use tiff::tags::Tag;
use tiff::ColorType;

const PHOTOMETRIC: u16 = 262;
const RGB_PALETTE: u16 = 3;
const BLACK_IS_ZERO: u16 = 1;

/// A raster image as Pillow would read it, with whether Pillow's mode is "P" (a palette TIFF here).
pub(crate) fn load(bytes: &[u8]) -> Option<(DynamicImage, bool)> {
    match image::load_from_memory(bytes) {
        Ok(img) => Some((img, false)),
        Err(_) => palette(bytes).map(|img| (img, true)),
    }
}

/// The offset of the first IFD's PhotometricInterpretation value when it says RGBPalette.
fn photometric_at(b: &[u8]) -> Option<(usize, bool)> {
    let le = match b.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let x: [u8; 2] = b.get(o..o + 2)?.try_into().ok()?;
        Some(if le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    };
    let x: [u8; 4] = b.get(4..8)?.try_into().ok()?;
    let ifd = if le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) } as usize;
    let count = u16_at(ifd)? as usize;
    (0..count).map(|i| ifd + 2 + 12 * i).find_map(|e| {
        // A SHORT with count 1 keeps its value in the entry itself.
        (u16_at(e)? == PHOTOMETRIC && u16_at(e + 2)? == 3 && u16_at(e + 8)? == RGB_PALETTE).then_some((e + 8, le))
    })
}

/// Decode a palette TIFF (1, 2, 4 or 8 bits per index) to RGB.
fn palette(bytes: &[u8]) -> Option<DynamicImage> {
    let (at, le) = photometric_at(bytes)?;
    let mut gray = bytes.to_vec();
    let v = if le { BLACK_IS_ZERO.to_le_bytes() } else { BLACK_IS_ZERO.to_be_bytes() };
    gray[at..at + 2].copy_from_slice(&v);
    let mut dec = Decoder::new(Cursor::new(gray)).ok()?;
    let bits = match dec.colortype().ok()? {
        ColorType::Gray(b @ (1 | 2 | 4 | 8)) => b as usize,
        _ => return None,
    };
    let map = dec.get_tag_u16_vec(Tag::ColorMap).ok()?;
    let n = 1usize << bits;
    if map.len() < 3 * n {
        return None;
    }
    let (w, h) = dec.dimensions().ok()?;
    let DecodingResult::U8(data) = dec.read_image().ok()? else { return None };
    let (w, h) = (w as usize, h as usize);
    let row = (w * bits).div_ceil(8);
    if data.len() < row * h {
        return None;
    }
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let line = &data[y * row..(y + 1) * row];
        for x in 0..w {
            let bit = x * bits;
            let i = (line[bit / 8] >> (8 - bits - bit % 8)) as usize & (n - 1);
            rgb.extend([map[i], map[n + i], map[2 * n + i]].map(|c| (c / 256) as u8));
        }
    }
    RgbImage::from_raw(w as u32, h as u32, rgb).map(DynamicImage::ImageRgb8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal uncompressed palette TIFF: 2x2 at 8 bits, or 4x1 at 2 bits, little or big endian.
    fn tiff(le: bool, bits: u16, w: u32, h: u32, pixels: &[u8]) -> Vec<u8> {
        let n = 1usize << bits;
        let map: Vec<u16> = (0..3 * n).map(|i| (i as u16).wrapping_mul(4111)).collect();
        let s = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let l = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let entries: Vec<(u16, u16, u32, u32)> = vec![
            (256, 4, 1, w),
            (257, 4, 1, h),
            (258, 3, 1, bits as u32),
            (259, 3, 1, 1),
            (262, 3, 1, 3),
            (273, 4, 1, 0), // strip offset, set below
            (277, 3, 1, 1),
            (278, 4, 1, h),
            (279, 4, 1, pixels.len() as u32),
            (320, 3, 3 * n as u32, 0), // colour map offset, set below
        ];
        let ifd = 8u32;
        let after = ifd + 2 + 12 * entries.len() as u32 + 4;
        let map_at = after;
        let strip_at = map_at + 2 * map.len() as u32;
        let mut b = if le { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        b.extend(l(ifd));
        b.extend(s(entries.len() as u16));
        for (tag, ty, count, value) in entries {
            b.extend(s(tag));
            b.extend(s(ty));
            b.extend(l(count));
            let value = match tag {
                273 => strip_at,
                320 => map_at,
                _ => value,
            };
            if ty == 3 && count == 1 {
                b.extend(s(value as u16));
                b.extend([0, 0]);
            } else {
                b.extend(l(value));
            }
        }
        b.extend(l(0));
        for v in &map {
            b.extend(s(*v));
        }
        b.extend(pixels);
        b
    }

    fn colour(bits: u16, i: usize) -> [u8; 3] {
        let n = 1usize << bits;
        [i, n + i, 2 * n + i].map(|k| ((k as u16).wrapping_mul(4111) / 256) as u8)
    }

    #[test]
    fn palette_tiffs_decode_as_pillow_reads_them() {
        assert!(image::load_from_memory(&tiff(true, 8, 2, 2, &[0, 1, 2, 255])).is_err());
        for le in [true, false] {
            let (img, p) = load(&tiff(le, 8, 2, 2, &[0, 1, 2, 255])).unwrap();
            assert!(p);
            let rgb = img.to_rgb8();
            assert_eq!(rgb.dimensions(), (2, 2));
            assert_eq!(rgb.get_pixel(0, 0).0, colour(8, 0));
            assert_eq!(rgb.get_pixel(1, 1).0, colour(8, 255));
            // 2 bits per index: 0b00_01_10_11 is indices 0, 1, 2, 3.
            let (img, _) = load(&tiff(le, 2, 4, 1, &[0b0001_1011])).unwrap();
            let rgb = img.to_rgb8();
            for x in 0..4 {
                assert_eq!(rgb.get_pixel(x, 0).0, colour(2, x as usize));
            }
        }
    }

    #[test]
    fn other_images_are_not_palette() {
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::new(3, 3)).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (img, p) = load(png.get_ref()).unwrap();
        assert!(!p);
        assert_eq!(img.width(), 3);
        assert!(load(b"not an image").is_none());
    }
}
