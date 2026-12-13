//! Raster and vector content share displayed coordinates. Render a crop
//! once from the page so masks, clipping, overlays and /Rotate are applied.
use super::*;

pub(in crate::pdf) struct Crops<'a> {
    source: Option<&'a RenderPdf>,
    number: usize,
    image: Option<image::RgbImage>,
}
impl<'a> Crops<'a> {
    pub(in crate::pdf) fn new(source: Option<&'a RenderPdf>, page: &Page) -> Self {
        Self {
            source,
            number: page.number.unwrap(),
            image: None,
        }
    }

    pub(in crate::pdf) fn paint(&mut self, d: &mut Document, rect: Rect) -> Option<(Block, Rect)> {
        if self.image.is_none() {
            match raster(self.source.take()?, self.number, 2.) {
                Ok(img) => self.image = Some(img),
                Err(err) => {
                    d.warnings.push(err.to_string());
                    return None;
                }
            }
        }
        let img = self.image.as_ref()?;
        let [x, y, u, v] = rect;
        let (l, w) = window(x, u, img.width())?;
        let (t, h) = window(y, v, img.height())?;
        let image = image::imageops::crop_imm(img, l, t, w, h).to_image();
        // The bitmap keeps legible context around shallow drawings, but the
        // provenance is the drawing itself on the displayed page. A padded
        // box would grow small figures by up to 48 points per side pair.
        let (pw, ph) = (img.width() as f32 * 0.5, img.height() as f32 * 0.5);
        let rect = [x.max(0.), y.max(0.), u.min(pw), v.min(ph)];
        Some((d.image(Some(image.into())), rect))
    }

    pub(in crate::pdf) fn remaining(&mut self, d: &mut Document, c: &mut Canvas) {
        for (r, b) in &mut c.pics {
            // Retain source swatches and tiny decorative glyphs as is.
            if (r[2] - r[0]).max(r[3] - r[1]) >= 8.
                && let Some((block, rect)) = self.paint(d, *r)
            {
                *r = rect;
                *b = block;
            }
        }
    }
}

// Centre shallow charts in at least 96 pixels of context, shifting
// inwards at the sheet boundary. The padding is not part of provenance.
fn window(start: f32, end: f32, limit: u32) -> Option<(u32, u32)> {
    if !start.is_finite()
        || !end.is_finite()
        || start >= end
        || end <= 0.
        || start * 2. >= limit as f32
    {
        return None;
    }
    let lo = (start * 2. - 3.).floor() as u32;
    let hi = limit.min((end * 2. + 3.).ceil() as u32);
    let length = (hi - lo).max(96).min(limit);
    let first = lo
        .saturating_sub((length - (hi - lo)) / 2)
        .min(limit - length);
    Some((first, length))
}

#[test]
fn clip_or_pad_shallow_figures() {
    assert_eq!(window(0., 10., 500), Some((0, 96)));
    assert_eq!(window(232., 265., 500), Some((404, 96)));
    assert_eq!(window(120., 130., 500), Some((202, 96)));
    assert_eq!(window(1., 17., 73), Some((0, 73)));
    assert_eq!(window(-20., -10., 500), None);
    assert_eq!(window(f32::NAN, 30., 500), None);
}

pub(in crate::pdf) fn ornament(c: &Canvas, r: Rect) -> bool {
    let (w, h) = (c.page.width, c.page.height);
    let [x, y, u, v] = r;
    let small = (u - x).max(v - y) >= 8. && (u - x) < w * 0.24 && (v - y) < h * 0.1;
    let corner = (x > w * 0.64 || u < w * 0.36) && (v < h * 0.16 || y > h * 0.90);
    let body = c
        .page
        .cells
        .iter()
        .any(|p| !p.text.trim().is_empty() && p.bbox[1] > h * 0.09 && p.bbox[3] < h * 0.9);
    // A contact sheet or scan can have image tiles in the margins too.
    small
        && corner
        && body
        && !c.pics.iter().any(|(q, _)| tile(*q, r))
        && !c
            .page
            .cells
            .iter()
            .any(|p| caption(p) && touches(p.bbox, r, 14.))
}

fn tile(a: Rect, b: Rect) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() <= 1.35;
    let parallel = |i: usize, j: usize| {
        close(a[i], b[i])
            && close(a[i + 2], b[i + 2])
            && (close(a[j + 2], b[j]) || close(a[j], b[j + 2]))
            && a[j + 2] - a[j] >= 2.
            && b[j + 2] - b[j] >= 2.
    };
    parallel(0, 1) || parallel(1, 0)
}

pub(in crate::pdf) fn consolidate(c: &mut Canvas) {
    let mut pics = std::mem::take(&mut c.pics);
    if pics.len() <= 512 {
        // Keep groups rectangular. Repeating after row joins also joins
        // multi-row photographs independent of the source paint order.
        loop {
            let mut any = false;
            for i in 0..pics.len() {
                if i >= pics.len() {
                    break;
                }
                let mut j = i + 1;
                while j < pics.len() {
                    let a = pics[i].0;
                    let b = pics[j].0;
                    if tile(a, b) {
                        pics[i].0 = union(a, b);
                        pics.remove(j);
                        any = true;
                    } else {
                        j += 1
                    }
                }
            }
            if !any {
                break;
            }
        }
    }
    pics.retain(|(r, _)| !ornament(c, *r));
    c.pics = pics;
}

#[test]
fn tiles_have_common_edges() {
    let a = [3., 5., 103., 85.];
    assert!(tile(a, [102.7, 5., 145., 85.]));
    assert!(!tile(a, [110., 5., 145., 85.]));
    assert!(!tile(a, [103., 50., 145., 85.]));
}
