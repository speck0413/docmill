//! Some PDF producers use an anonymous Type 3 bitmap for a symbol even
//! when the same glyph occurs in an embedded, Unicode-mapped outline font.
//! Only accept a close, unambiguous shape match *in this document*.
use super::*;
use ab_glyph_rasterizer::{Rasterizer, point};
use skrifa::outline::{DrawSettings, pen::PathElement::*};
use std::cell::OnceCell;

const SIDE: usize = 32;
type Shape = [u32; SIDE];
type Candidates = Vec<(char, Shape)>;
pub(in crate::pdf) type Cache = OnceCell<Candidates>;

pub(in crate::pdf) struct Glyph {
    pub values: [Option<char>; 2],
    pub bounds: [f32; 4],
}

fn outline(face: &FontRef<'_>, id: GlyphId) -> Option<Shape> {
    let size = Size::new(64.);
    let location = LocationRef::default();
    let b = face.glyph_metrics(size, location).bounds(id)?;
    let (w, h) = (b.x_max - b.x_min, b.y_max - b.y_min);
    if w < 2. || h < 2. || !(0.3..2.0).contains(&(w / h)) {
        return None;
    }
    let glyph = face.outline_glyphs().get(id)?;
    let mut path = vec![];
    glyph
        .draw(DrawSettings::unhinted(size, location), &mut path)
        .ok()?;
    if path.len() > 1024 {
        return None;
    }
    let p = |x: f32, y: f32| {
        point(
            ((x - b.x_min) / w).clamp(-1., 2.) * SIDE as f32,
            ((b.y_max - y) / h).clamp(-1., 2.) * SIDE as f32,
        )
    };
    let mut raster = Rasterizer::new(SIDE, SIDE);
    let mut start = point(0., 0.);
    let mut last = start;
    for op in path {
        last = match op {
            MoveTo { x, y } => {
                start = p(x, y);
                start
            }
            LineTo { x, y } => {
                raster.draw_line(last, p(x, y));
                p(x, y)
            }
            QuadTo { cx0, cy0, x, y } => {
                raster.draw_quad(last, p(cx0, cy0), p(x, y));
                p(x, y)
            }
            CurveTo {
                cx0,
                cy0,
                cx1,
                cy1,
                x,
                y,
            } => {
                raster.draw_cubic(last, p(cx0, cy0), p(cx1, cy1), p(x, y));
                p(x, y)
            }
            Close => {
                raster.draw_line(last, start);
                start
            }
        }
    }
    let mut shape = [0; SIDE];
    raster.for_each_pixel(|i, a| {
        if a >= 0.5 {
            shape[i / SIDE] |= 1 << (i % SIDE)
        }
    });
    Some(shape)
}

fn candidates(doc: &Pdf) -> Candidates {
    let mut out = Vec::new();
    for f in doc
        .objects
        .values()
        .filter_map(|v| v.as_dict().ok())
        .filter(|d| name_of(d) == b"Type0" && d.has(b"ToUnicode"))
        .take(32)
    {
        let Some(metrics) = descendant(doc, f) else {
            continue;
        };
        let Some(bytes) = identity_font(doc, metrics) else {
            continue;
        };
        let (Ok(face), Some(map)) = (FontRef::new(&bytes), unicode_map(doc, f)) else {
            continue;
        };
        for i in 0..face
            .metrics(Size::unscaled(), LocationRef::default())
            .glyph_count
            .min(4096)
        {
            if let Some(BfString::Char(ch)) = map.lookup_bf_string(i)
                && !ch.is_control()
                && !ch.is_whitespace()
                && let Some(shape) = outline(&face, GlyphId::new(i))
            {
                // These code points are distinct text but equivalent
                // printed symbols. Count their outlines as one candidate.
                let ch = match ch {
                    'μ' => 'µ',
                    'Ω' => 'Ω',
                    v => v,
                };
                out.push((ch, shape));
                if out.len() >= 2048 {
                    return out;
                }
            }
        }
    }
    out
}

// Support a single image mask in a d1 character procedure, without
// interpreting arbitrary nested drawing programs or applying OCR to pages.
fn mask(st: &Stream) -> Option<([f32; 4], Shape)> {
    let bytes = st.get_plain_content_with_limit(64 * 1024).ok()?;
    let mut ops = Content::decode_iter(&bytes);
    let op = ops.next()?.ok()?;
    if op.operator != "d1" || op.operands.len() != 6 {
        return None;
    }
    let bbox: [f32; 4] = std::array::from_fn(|i| num(&op.operands[i + 2]));
    let cm = ops.next()?.ok()?;
    if cm.operator != "cm" || cm.operands.len() != 6 || ops.next()?.ok()?.operator != "BI" {
        return None;
    }
    if num(&cm.operands[0]) <= 0.
        || num(&cm.operands[3]) <= 0.
        || num(&cm.operands[1]) != 0.
        || num(&cm.operands[2]) != 0.
        || bbox[2] <= bbox[0]
        || bbox[3] <= bbox[1]
    {
        return None;
    }
    let start = bytes.windows(2).position(|s| s == b"ID")?;
    let header = std::str::from_utf8(&bytes[..start])
        .ok()?
        .replace(['/', '<', '>', '[', ']'], " ");
    let value = |key: &str| header.split_whitespace().skip_while(|&k| k != key).nth(1);
    if value("IM")? != "true" || value("F")? != "CCF" || value("K")? != "-1" {
        return None;
    }
    let w: u16 = value("W")?.parse().ok()?;
    let h: u16 = value("H")?.parse().ok()?;
    if !(16..=256).contains(&w)
        || !(16..=256).contains(&h)
        || value("Columns")?.parse::<u16>().ok()? != w
    {
        return None;
    }
    let inverse = value("D") == Some("1");
    let mut bits = Vec::with_capacity(usize::from(w) * usize::from(h));
    let begin = if bytes.get(start + 2..start + 4) == Some(b"\r\n") {
        start + 4
    } else {
        start + 3
    };
    fax::decoder::decode_g4(bytes.get(begin..)?.iter().copied(), w, Some(h), |row| {
        bits.extend(fax::decoder::pels(row, w).map(|p| (p == fax::Color::Black) ^ inverse));
    })?;
    let (w, h) = (usize::from(w), usize::from(h));
    if bits.len() != w * h {
        return None;
    }
    let mut l = w;
    let mut r = 0;
    let mut t = h;
    let mut b = 0;
    for (i, &ink) in bits.iter().enumerate() {
        if ink {
            l = l.min(i % w);
            r = r.max(i % w + 1);
            t = t.min(i / w);
            b = b.max(i / w + 1);
        }
    }
    if l + 8 > r || t + 8 > b {
        return None;
    }
    let mut shape = [0u32; SIDE];
    for (i, row) in shape.iter_mut().enumerate() {
        let y = t + (2 * i + 1) * (b - t) / (2 * SIDE);
        for j in 0..SIDE {
            let x = l + (2 * j + 1) * (r - l) / (2 * SIDE);
            if bits[y * w + x] {
                *row |= 1 << j
            }
        }
    }
    Some((bbox, shape))
}

fn identify(shape: &Shape, reference: &Candidates) -> Option<char> {
    let pixels = |s: &Shape| s.iter().map(|r| r.count_ones()).sum::<u32>();
    let n = pixels(shape);
    // Reject blank, solid or near-solid boxes. Keep an explicit margin
    // between the two best distinct Unicode values, including font variants.
    if !(64..768).contains(&n) {
        return None;
    }
    let mut best = (0., ' ');
    let mut runner = 0f32;
    for (ch, other) in reference {
        let overlap: u32 = shape
            .iter()
            .zip(other)
            .map(|(x, y)| (x & y).count_ones())
            .sum();
        let score = 2. * overlap as f32 / (n + pixels(other)) as f32;
        if score > best.0 {
            if *ch != best.1 {
                runner = best.0;
            }
            best = (score, *ch);
        } else if *ch != best.1 {
            runner = runner.max(score)
        }
    }
    (best.0 >= 0.8 && best.0 - runner > 0.10).then_some(best.1)
}

pub(super) fn glyphs(doc: &Pdf, f: &Dict, cache: &Cache) -> Option<HashMap<u32, Glyph>> {
    let procs = get(doc, f, b"CharProcs")?.as_dict().ok()?;
    let enc = get(doc, f, b"Encoding")?.as_dict().ok()?;
    let mut id = 0;
    let mut out = HashMap::new();
    for obj in array(doc, enc, b"Differences")?.iter().take(512) {
        if let Ok(i) = obj.as_i64() {
            id = u32::try_from(i).ok()?;
            continue;
        }
        let name = obj.as_name().ok()?;
        if id < 32
            && name
                .strip_prefix(b"a")
                .is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
            && let Some(st) = get(doc, procs, name).and_then(|v| v.as_stream().ok())
            && let Some((bounds, shape)) = mask(st)
        {
            let refs = cache.get_or_init(|| candidates(doc));
            // A descender can cross the origin in either orientation.
            // Select the correct one at paint time from the text matrix.
            let mut opposite = shape;
            opposite.reverse();
            let values = [identify(&shape, refs), identify(&opposite, refs)];
            if values.iter().any(Option::is_some) {
                out.insert(id, Glyph { values, bounds });
            }
        }
        id = id.checked_add(1)?;
    }
    Some(out)
}

#[test]
fn reject_ambiguous_or_blank_matches() {
    let shape = [0b1111; SIDE];
    assert_eq!(identify(&shape, &vec![('I', shape), ('l', shape)]), None);
    assert_eq!(
        identify(&shape, &vec![('I', shape), ('I', shape)]),
        Some('I')
    );
    assert_eq!(identify(&shape, &vec![('X', [0xFF00; SIDE])]), None);
    assert_eq!(identify(&[0; SIDE], &vec![('X', [0; SIDE])]), None);
}
