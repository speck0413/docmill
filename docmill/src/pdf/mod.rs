use super::*;
use anyhow::Result;
use lopdf::{Dictionary as Dict, Document as Pdf, Object as Obj, Stream, content::Content};
use std::collections::HashMap;
mod figures;
mod font;
#[cfg(feature = "full")]
mod heron;
mod ink;
mod layout;
#[derive(Debug)]
pub(crate) struct FigureText {
    pub rows: Vec<Vec<(String, [f32; 4])>>,
    pub associations: Vec<Association>,
}
#[cfg(feature = "full")]
mod post;
#[cfg(feature = "full")]
mod tableformer;
mod text;
use font::Font;
fn get<'a>(d: &'a Pdf, r: &'a Dict, k: &[u8]) -> Option<&'a Obj> {
    r.get_deref(k, d).ok()
}
fn array<'a>(d: &'a Pdf, r: &'a Dict, k: &[u8]) -> Option<&'a Vec<Obj>> {
    get(d, r, k)?.as_array().ok()
}
fn name<'a>(r: &'a Dict, k: &[u8]) -> &'a [u8] {
    r.get(k).and_then(Obj::as_name).unwrap_or_default()
}
fn name_of(r: &Dict) -> &[u8] {
    name(r, b"Subtype")
}
fn num(v: &Obj) -> f32 {
    v.as_float().unwrap_or_default()
}
fn number(d: &Dict, k: &[u8], default: f32) -> f32 {
    d.get(k).and_then(Obj::as_float).unwrap_or(default)
}
fn inherited<'a>(d: &'a Pdf, mut node: &'a Dict, key: &[u8]) -> Option<&'a Obj> {
    for _ in 0..64 {
        if let Some(o) = get(d, node, key) {
            return Some(o);
        }
        node = get(d, node, b"Parent")?.as_dict().ok()?
    }
    None
}
#[derive(Clone, Copy)]
struct Matrix([f32; 6]);
const ID: Matrix = Matrix([1., 0., 0., 1., 0., 0.]);
impl Matrix {
    fn read(v: &[Obj]) -> Self {
        Self(std::array::from_fn(|i| num(&v[i])))
    }
    fn point(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }
    fn concat(self, m: Self) -> Self {
        let [a, b, c, d, _, _] = self.0;
        let [i, j, k, l, x, y] = m.0;
        let [u, v] = self.point(x, y);
        Self([
            a * i + c * j,
            b * i + d * j,
            a * k + c * l,
            b * k + d * l,
            u,
            v,
        ])
    }
    fn shift(&mut self, x: f32, y: f32) {
        let [u, v] = self.point(x, y);
        self.0[4] = u;
        self.0[5] = v
    }
    fn rect(self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for [a, b] in [
            self.point(x, y),
            self.point(x + w, y),
            self.point(x, y + h),
            self.point(x + w, y + h),
        ] {
            r = [r[0].min(a), r[1].min(b), r[2].max(a), r[3].max(b)]
        }
        r
    }
}
#[derive(Clone, Copy)]
struct State {
    ctm: Matrix,
    pen: ink::Pen,
    font: usize,
    size: f32,
    lead: f32,
    scale: f32,
    word: f32,
    spacing: f32,
    rise: f32,
}
struct Engine<'a> {
    doc: &'a Pdf,
    fonts: HashMap<usize, Font<'a>>,
    references: font::bitmap::Cache,
    maps: font::cid::Cache,
    output: &'a mut Document,
}
#[derive(Default)]
struct Canvas {
    #[cfg(feature = "full")]
    detected: Vec<heron::Region>,
    #[cfg(feature = "full")]
    tables: Vec<([f32; 4], Vec<Vec<String>>)>,
    page: Page,
    rules: Vec<[f32; 4]>,
    pics: Vec<([f32; 4], Block)>,
    regions: Vec<[f32; 4]>,
    /// Raster pictures whose text came from OCR; it stays with them.
    recognized: Vec<[f32; 4]>,
    /// Words OCR found in those pictures. They join the page's cells only
    /// after the figures are found, so they never move a figure's bounds.
    words: Vec<Cell>,
    diagonals: Vec<[f32; 4]>,
    marks: Vec<[f32; 4]>,
    /// Images that read as a matrix code, such as a QR code.
    codes: Vec<[f32; 4]>,
    strokes: Vec<ink::Segment>,
    last_rotation: i8,
    calls: usize,
    decoded: usize,
    unmapped: usize,
    glyphs: usize,
}
fn resource<'a>(d: &'a Pdf, r: &'a Dict, kind: &[u8], id: &Obj) -> Option<&'a Obj> {
    get(d, get(d, r, kind)?.as_dict().ok()?, id.as_name().ok()?)
}
impl<'a> Engine<'a> {
    fn show(&self, c: &mut Canvas, s: State, tm: &mut Matrix, bytes: &[u8]) {
        // A producer can put a complete row in one Tj by setting Tw or
        // Tc to the distance between cells. Keep each origin. A multibyte
        // character code may itself contain 0x20 and must not be split.
        if (s.word + s.spacing).abs() > s.size.abs() * 0.42
            && self.fonts.get(&s.font).is_some_and(Font::simple)
        {
            for chunk in bytes.chunk_by(|a, b| (*a == b' ') == (*b == b' ')) {
                if c.page.cells.len() > 100_000 {
                    break;
                }
                self.show_run(c, s, tm, chunk);
            }
        } else {
            self.show_run(c, s, tm, bytes)
        }
    }
    fn show_run(&self, c: &mut Canvas, s: State, tm: &mut Matrix, mut bytes: &[u8]) {
        let Some(f) = self.fonts.get(&s.font) else {
            c.glyphs += bytes.len();
            c.unmapped += bytes.len();
            return;
        };
        let tr = s.ctm.concat(*tm);
        let size = tr.0[2].hypot(tr.0[3]) * s.size.abs();
        let [a, b, x, y, ..] = tr.0;
        // Canvas coordinates have a downward y-axis.
        let reflected = a * y - b * x > 0.;
        let mut width = 0.;
        let mut mask = None;
        let mut t = String::new();
        while !bytes.is_empty() {
            let (n, v, w) = f.glyph(bytes, reflected);
            if let Some(g) = f.masks.get(&u32::from(bytes[0]))
                && g.values[usize::from(reflected)].is_some()
            {
                let [l, b, r, top] = g.bounds;
                let rect = tr.rect(
                    width + l * s.size * s.scale,
                    s.rise + b * s.size,
                    (r - l) * s.size * s.scale,
                    (top - b) * s.size,
                );
                mask = Some(mask.map_or(rect, |p| figures::union(p, rect)));
            }
            let space = if n == 1 && bytes[0] == 32 { s.word } else { 0. };
            width += (w * s.size / 1000. + s.spacing + space) * s.scale;
            c.glyphs += 1;
            if v.contains(char::REPLACEMENT_CHARACTER) {
                c.unmapped += 1;
                // Keep an explicit gap. Deleting an unknown sign or point
                // between two digits could otherwise invent a different value.
                if !t.ends_with("[?]") {
                    t.push_str("[?]");
                }
            } else {
                t += &v;
            }
            bytes = &bytes[n..]
        }
        t.retain(|c| !c.is_control() || c.is_whitespace());
        let mut ink_width = width;
        if s.spacing.abs() > s.size.abs() * 0.3 {
            ink_width -= s.spacing * s.scale
        }
        if t.ends_with(' ') && s.word.abs() > s.size.abs() * 0.3 {
            ink_width -= s.word * s.scale
        }
        let bbox = mask.unwrap_or_else(|| tr.rect(0., s.rise - s.size * 0.18, ink_width, s.size));
        let size = mask.map_or(size, |r| (r[3] - r[1]) / 0.72);
        if !t.is_empty() && size > 0. && bbox.iter().all(|v| v.is_finite()) {
            // Rotate the baseline, not the text. Group adjacent glyphs
            // in drawing order before horizontal line detection can
            // mistake the top of a y-axis legend for its first letter.
            let rotation = if tr.0[0].abs() < tr.0[1].abs() * 0.01 {
                tr.0[1].signum() as i8
            } else {
                0
            };
            let previous = std::mem::replace(&mut c.last_rotation, rotation);
            if rotation == previous
                && let Some(last) = c.page.cells.last_mut()
            {
                let [l, top, r, b] = last.bbox;
                // Some producers simulate a heavier face by painting the
                // same glyph twice, offset by a fraction of a point. Drop
                // only a matching overprint at the same end of a run.
                if rotation == 0
                    && last.font == f.name
                    && (last.size - size).abs() < 0.01
                    && (top - bbox[1]).abs() < size * 0.035
                    && (r - bbox[2]).abs() < size * 0.035
                    && bbox[2] - bbox[0] > size * 0.1
                    && l <= bbox[0] + size * 0.035
                    && last.text.ends_with(&t)
                {
                    tm.shift(width, 0.);
                    return;
                }
                if rotation != 0 {
                    let gap = if rotation < 0 {
                        top - bbox[3]
                    } else {
                        bbox[1] - b
                    };
                    let em = size.max(last.size);
                    let offset = (bbox[0] + bbox[2] - l - r) / 2.;
                    if (-0.14 * em..0.4 * em).contains(&gap)
                        && offset.abs() < em * 0.55
                        && size.min(last.size) > em * 0.55
                    {
                        if gap > em * 0.14 && !last.text.ends_with(' ') && !t.starts_with(' ') {
                            last.text.push(' ');
                        }
                        last.text += &t;
                        last.bbox = figures::union(last.bbox, bbox);
                        last.size = em;
                        tm.shift(width, 0.);
                        return;
                    }
                } else if last.font == f.name
                    && (last.size - size).abs() < 0.01
                    && (top - bbox[1]).abs() < 0.1
                    && (r - bbox[0]).abs() < size * 0.13
                    && !((s.word + s.spacing).abs() > s.size.abs() * 0.42 && t.trim().is_empty())
                {
                    last.text += &t;
                    last.bbox[2] = bbox[2];
                    tm.shift(width, 0.);
                    return;
                }
            }
            c.page.cells.push(Cell {
                text: t,
                font: f.name.clone(),
                hyperlink: None,
                size,
                bbox,
            })
        }
        tm.shift(width, 0.)
    }
    fn run(
        &mut self,
        c: &mut Canvas,
        r: &'a Dict,
        mut s: State,
        bytes: &[u8],
        depth: u8,
    ) -> Result<()> {
        c.calls += 1;
        c.decoded = c.decoded.saturating_add(bytes.len());
        limits::check(Limit::ExpandedBytes, c.decoded, limits::TEXT_LIMIT)?;
        anyhow::ensure!(
            depth < 32 && c.calls < 10000,
            "excessive Form nesting or reuse"
        );
        let (mut tm, mut line) = (ID, ID);
        let mut stack = vec![];
        let mut path = vec![];
        let mut last = [0., 0.];
        let mut ink = vec![];
        let mut diagonals = vec![];
        let mut draft = ink::Path::default();
        for op in Content::decode_iter(bytes) {
            anyhow::ensure!(
                c.page.cells.len() <= 100_000
                    && c.marks.len() + ink.len() <= 1_000_000
                    && stack.len() <= 64_000
                    && c.pics.len() <= 10_000,
                "excessive PDF page complexity"
            );
            let op = op?;
            let v = &op.operands;
            let n = |i| v.get(i).map_or(0., num);
            match op.operator.as_str() {
                "w" | "d" | "G" | "g" | "RG" | "rg" | "K" | "k" | "SC" | "sc" | "SCN" | "scn" => {
                    s.pen.set(&op.operator, v)
                }
                "q" => stack.push(s),
                "Q" => s = stack.pop().unwrap_or(s),
                "cm" if v.len() == 6 => s.ctm = s.ctm.concat(Matrix::read(v)),
                "BT" => {
                    tm = ID;
                    line = ID
                }
                "Tf" if v.len() == 2 => {
                    s.size = n(1);
                    s.font = 0;
                    if let Some(f) =
                        resource(self.doc, r, b"Font", &v[0]).and_then(|o| o.as_dict().ok())
                    {
                        s.font = std::ptr::from_ref(f) as usize;
                        self.fonts.entry(s.font).or_insert_with(|| {
                            Font::new(self.doc, f, &self.references, &mut self.maps)
                        });
                    }
                }
                "Tm" if v.len() == 6 => {
                    line = Matrix::read(v);
                    tm = line
                }
                "Td" | "TD" => {
                    if op.operator == "TD" {
                        s.lead = -n(1)
                    }
                    line.shift(n(0), n(1));
                    tm = line
                }
                "T*" => {
                    line.shift(0., -s.lead);
                    tm = line
                }
                "TL" => s.lead = n(0),
                "Tc" => s.spacing = n(0),
                "Tw" => s.word = n(0),
                "Ts" => s.rise = n(0),
                "Tz" => s.scale = n(0) / 100.,
                "Tj" | "'" | "\"" => {
                    if op.operator != "Tj" {
                        line.shift(0., -s.lead);
                        tm = line
                    }
                    if op.operator == "\"" {
                        s.word = n(0);
                        s.spacing = n(1)
                    }
                    if let Some(Obj::String(b, _)) = v.last() {
                        self.show(c, s, &mut tm, b)
                    }
                }
                "TJ" => {
                    if let Some(Obj::Array(arr)) = v.first() {
                        for item in arr {
                            if let Ok(b) = item.as_str() {
                                self.show(c, s, &mut tm, b)
                            } else {
                                tm.shift(-num(item) * s.size * s.scale / 1000., 0.)
                            }
                        }
                    }
                }
                "re" => {
                    let [x, y, a, b] = s.ctm.rect(n(0), n(1), n(2), n(3));
                    ink.push([x, y, a, b]);
                    path.extend([[x, y, a, y], [x, b, a, b], [x, y, x, b], [a, y, a, b]])
                }
                "m" => {
                    last = s.ctm.point(n(0), n(1));
                    draft.start(last)
                }
                "h" => last = draft.close(last),
                "l" => {
                    let [x, y] = last;
                    let [a, b] = s.ctm.point(n(0), n(1));
                    draft.line(last, [a, b]);
                    last = [a, b];
                    ink.push([x.min(a), y.min(b), x.max(a), y.max(b)]);
                    if (x - a).abs() >= 0.6 && (y - b).abs() >= 0.6 {
                        diagonals.push([x.min(a), y.min(b), x.max(a), y.max(b)])
                    }
                    if (x - a).abs() < 0.6 || (y - b).abs() < 0.6 {
                        path.push([x.min(a), y.min(b), x.max(a), y.max(b)])
                    }
                }
                "c" | "v" | "y" => {
                    draft.cubic(last, s.ctm, &op.operator, v);
                    for pair in v.as_chunks::<2>().0 {
                        let [x, y] = last;
                        let [a, b] = s.ctm.point(num(&pair[0]), num(&pair[1]));
                        ink.push([x.min(a), y.min(b), x.max(a), y.max(b)]);
                        if (x - a).abs() >= 0.6 && (y - b).abs() >= 0.6 {
                            diagonals.push([x.min(a), y.min(b), x.max(a), y.max(b)])
                        }
                        last = [a, b];
                    }
                }
                "n" => {
                    draft.clear();
                    path.clear();
                    diagonals.clear();
                    ink.clear()
                }
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                    let fill = matches!(op.operator.as_str(), "f" | "F" | "f*");
                    if fill || matches!(op.operator.as_str(), "s" | "b" | "b*") {
                        draft.close(last);
                    }
                    draft.paint(&mut c.strokes, s.pen, s.ctm, fill);
                    c.diagonals.append(&mut diagonals);
                    c.rules.append(&mut path);
                    c.marks.append(&mut ink)
                }
                "BI" => {
                    let img = v
                        .first()
                        .and_then(|v| v.as_stream().ok())
                        .and_then(|st| decode_image(self.doc, st));
                    c.pics
                        .push((s.ctm.rect(0., 0., 1., 1.), self.output.image(img)))
                }
                "Do" if !v.is_empty() => {
                    if let Some(stream) =
                        resource(self.doc, r, b"XObject", &v[0]).and_then(|o| o.as_stream().ok())
                    {
                        let dict = &stream.dict;
                        match name_of(dict) {
                            b"Form" => {
                                let mut sub = s;
                                if let Some(a) = array(self.doc, dict, b"Matrix")
                                    && a.len() == 6
                                {
                                    sub.ctm = sub.ctm.concat(Matrix::read(a))
                                }
                                let res = get(self.doc, dict, b"Resources")
                                    .and_then(|o| o.as_dict().ok())
                                    .unwrap_or(r);
                                self.run(
                                    c,
                                    res,
                                    sub,
                                    &stream.get_plain_content_with_limit(64 << 20)?,
                                    depth + 1,
                                )?
                            }
                            b"Image"
                                if !dict
                                    .get(b"ImageMask")
                                    .and_then(Obj::as_bool)
                                    .unwrap_or(false) =>
                            {
                                let img = decode_image(self.doc, stream);
                                let rect = s.ctm.rect(0., 0., 1., 1.);
                                if img.as_ref().is_some_and(figures::images::code) {
                                    c.codes.push(rect)
                                }
                                c.pics.push((rect, self.output.image(img)));
                            }
                            // A stencil mask paints glyphs and symbols, but a
                            // QR code is often one too.
                            b"Image" => {
                                if let Some(img) =
                                    decode_mask(self.doc, stream).filter(figures::images::code)
                                {
                                    let rect = s.ctm.rect(0., 0., 1., 1.);
                                    c.codes.push(rect);
                                    c.pics.push((rect, self.output.image(Some(img))));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
/// One bit per sample; samples of 0 are painted unless Decode is [1 0].
fn decode_mask(doc: &Pdf, st: &Stream) -> Option<image::DynamicImage> {
    let d = &st.dict;
    let w = number(d, b"Width", 0.) as u32;
    let h = number(d, b"Height", 0.) as u32;
    if !(21..=4096).contains(&w) || !(21..=4096).contains(&h) {
        return None;
    }
    if name(d, b"Filter") == b"CCITTFaxDecode" {
        return decode_pixels(doc, st);
    }
    let paint = if array(doc, d, b"Decode")
        .and_then(|a| a.first())
        .is_some_and(|v| num(v) == 1.)
    {
        1
    } else {
        0
    };
    let b = st.get_plain_content_with_limit(8 << 20).ok()?;
    let stride = (w as usize).div_ceil(8);
    if b.len() < stride * h as usize {
        return None;
    }
    let mut v = Vec::with_capacity((w * h) as usize);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let bit = (b[y * stride + x / 8] >> (7 - x % 8)) & 1;
            v.push(if bit == paint { 0 } else { 255 });
        }
    }
    image::GrayImage::from_raw(w, h, v).map(Into::into)
}
fn decode_image(doc: &Pdf, st: &Stream) -> Option<image::DynamicImage> {
    let img = decode_pixels(doc, st)?;
    if let Some(mask) = get(doc, &st.dict, b"SMask")
        .and_then(|v| v.as_stream().ok())
        .and_then(|m| decode_pixels(doc, m))
        && mask.width() == img.width()
        && mask.height() == img.height()
    {
        let mut rgba = img.into_rgba8();
        for (pixel, a) in rgba.pixels_mut().zip(mask.to_luma8().pixels()) {
            pixel.0[3] = a.0[0]
        }
        return Some(rgba.into());
    }
    Some(img)
}
fn decode_pixels(doc: &Pdf, st: &Stream) -> Option<image::DynamicImage> {
    let d = &st.dict;
    if st.content.starts_with(&[0xff, 0xd8]) {
        return image::load_from_memory(&st.content).ok();
    }
    let w = number(d, b"Width", number(d, b"W", 0.)) as u32;
    let h = number(d, b"Height", number(d, b"H", 0.)) as u32;
    if w == 0 || h == 0 || w as u64 * h as u64 > 50_000_000 {
        return None;
    }
    if name(d, b"Filter") == b"CCITTFaxDecode" {
        let params = get(doc, d, b"DecodeParms")?.as_dict().ok()?;
        if number(params, b"K", 0.) >= 0. {
            return None;
        }
        let invert = params
            .get(b"BlackIs1")
            .and_then(Obj::as_bool)
            .unwrap_or(false)
            ^ array(doc, d, b"Decode")
                .and_then(|a| a.first())
                .is_some_and(|v| num(v) == 1.);
        let mut v = Vec::with_capacity((w * h) as usize);
        let width = u16::try_from(w).ok()?;
        fax::decoder::decode_g4(
            st.content.iter().copied(),
            width,
            Some(u16::try_from(h).ok()?),
            |row| {
                v.extend(fax::decoder::pels(row, width).map(|p| {
                    if (p == fax::Color::White) ^ invert {
                        255
                    } else {
                        0
                    }
                }));
            },
        )?;
        return image::GrayImage::from_raw(w, h, v).map(Into::into);
    }
    let b = st.get_plain_content_with_limit(200 << 20).ok()?;
    let cs = get(doc, d, b"ColorSpace").or_else(|| get(doc, d, b"CS"))?;
    let size = w as usize * h as usize;
    let bits = number(d, b"BitsPerComponent", number(d, b"BPC", 8.)) as usize;
    if let Ok(palette) = cs.as_array()
        && palette.len() == 4
        && matches!(palette[0].as_name(), Ok(b"Indexed" | b"I"))
    {
        if !matches!(bits, 1 | 2 | 4 | 8)
            || !matches!(palette[1].as_name(), Ok(b"DeviceRGB" | b"RGB"))
        {
            return None;
        }
        let lookup = doc.dereference(&palette[3]).ok()?.1;
        let colors = match lookup {
            Obj::String(s, _) => s.clone(),
            Obj::Stream(s) => s.get_plain_content_with_limit(4096).ok()?,
            _ => return None,
        };
        let mut rgb = Vec::with_capacity(size * 3);
        let stride = (w as usize * bits).div_ceil(8);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let offset = x * bits;
                let value =
                    usize::from(*b.get(y * stride + offset / 8)?) >> (8 - bits - offset % 8);
                let i = (value & ((1 << bits) - 1)) * 3;
                rgb.extend_from_slice(colors.get(i..i + 3)?)
            }
        }
        return image::RgbImage::from_raw(w, h, rgb).map(Into::into);
    }
    // Approximate ICC CMYK using the number of components. No color management.
    let cmyk = matches!(cs.as_name(), Ok(b"DeviceCMYK" | b"CMYK"))
        || cs.as_array().is_ok_and(|arr| {
            arr.len() == 2
                && arr[0].as_name().ok() == Some(b"ICCBased")
                && doc
                    .dereference(&arr[1])
                    .ok()
                    .and_then(|(_, x)| x.as_stream().ok())
                    .is_some_and(|s| number(&s.dict, b"N", 0.) == 4.)
        });
    match bits {
        1 => {
            let stride = (w as usize).div_ceil(8);
            if b.len() < stride * h as usize {
                return None;
            }
            let v = (0..size)
                .map(|i| {
                    let x = i % w as usize;
                    let row = i / w as usize;
                    255 * ((b[row * stride + x / 8] >> (7 - x % 8)) & 1)
                })
                .collect();
            image::GrayImage::from_raw(w, h, v).map(Into::into)
        }
        8 if b.len() == size => image::GrayImage::from_raw(w, h, b).map(Into::into),
        8 if b.len() == size * 3 => image::RgbImage::from_raw(w, h, b).map(Into::into),
        8 if cmyk && b.len() == size * 4 => {
            let rgb = b
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [0, 1, 2].map(|i| 255 - p[i].saturating_add(p[3])))
                .collect();
            image::RgbImage::from_raw(w, h, rgb).map(Into::into)
        }
        _ => None,
    }
}
pub fn read(out: &mut Document, data: &[u8], options: &Options) -> Result<()> {
    let doc = match Pdf::load_mem(data) {
        // An empty user password only restricts permissions: every reader
        // opens such a file, and the loader has already decrypted it. Any
        // other encryption needs a password the caller cannot supply.
        Ok(doc) if doc.is_encrypted() && doc.encryption_state.is_none() => {
            return Err(Error::EncryptedPdf.into());
        }
        Ok(doc) => doc,
        Err(
            lopdf::Error::Decryption(_)
            | lopdf::Error::InvalidPassword
            | lopdf::Error::UnsupportedSecurityHandler(_),
        ) => return Err(Error::EncryptedPdf.into()),
        Err(e) => return Err(e.into()),
    };
    let pages = doc.get_pages();
    options.check(Limit::Pages, pages.len() as u64)?;
    anyhow::ensure!(!pages.is_empty(), "PDF contains no readable pages");
    let empty = Dict::new();
    let mut engine = Engine {
        doc: &doc,
        fonts: HashMap::new(),
        references: Default::default(),
        maps: Default::default(),
        output: out,
    };
    let mut canvases = vec![];
    let mut pending = vec![];
    let mut skipped = 0;
    // Reading (text, then OCR) fills the first half of the page count and
    // layout the second, so `done` rises steadily and never goes back.
    let total = pages.len();
    let mut reported = 0;
    let later = options.ocr != OcrMode::Off && ocr::unavailable().is_none();
    let share = if later { 0.3 } else { 1.0 };
    for (page_no, id) in pages {
        options.reading(
            canvases.len() as f64 / total as f64 * share,
            total,
            &mut reported,
        )?;
        let p = doc.get_dictionary(id)?;
        let prop = |k: &[u8]| inherited(&doc, p, k);
        let r = prop(b"Resources")
            .and_then(|o| o.as_dict().ok())
            .unwrap_or(&empty);
        let [x, y, a, b] = prop(b"CropBox")
            .or_else(|| prop(b"MediaBox"))
            .and_then(|v| v.as_array().ok())
            .filter(|v| v.len() == 4)
            .map(|v| std::array::from_fn(|i| num(&v[i])))
            .unwrap_or([0., 0., 612., 792.]);
        let (ctm, width, height) = match prop(b"Rotate").map_or(0., num).rem_euclid(360.) as i32 {
            90 => (Matrix([0., 1., 1., 0., -y, -x]), b - y, a - x),
            180 => (Matrix([-1., 0., 0., 1., a, -y]), a - x, b - y),
            270 => (Matrix([0., -1., -1., 0., b, a]), b - y, a - x),
            _ => (Matrix([1., 0., 0., -1., -x, b]), a - x, b - y),
        };
        anyhow::ensure!(
            width.is_finite() && height.is_finite() && width > 0. && height > 0.,
            "invalid page size on page {page_no}"
        );
        let s = State {
            ctm,
            pen: Default::default(),
            font: 0,
            size: 0.,
            scale: 1.,
            word: 0.,
            spacing: 0.,
            rise: 0.,
            lead: 0.,
        };
        let mut c = Canvas {
            page: Page {
                number: Some(page_no as usize),
                width,
                height,
                ..Default::default()
            },
            ..Default::default()
        };
        engine
            .run(
                &mut c,
                r,
                s,
                &doc.get_page_content_with_limit(id, 64 << 20)?,
                0,
            )
            .with_context(|| format!("page {page_no}"))?;
        figures::join_labels(&mut c.page.cells);
        for a in doc.get_page_annotations(id).unwrap_or_default() {
            if name_of(a) != b"Link" {
                continue;
            }
            if let Some(rect) = array(&doc, a, b"Rect")
                && rect.len() == 4
                && let Some(action) = get(&doc, a, b"A").and_then(|o| o.as_dict().ok())
                && let Some(uri) =
                    get(&doc, action, b"URI").and_then(|o| lopdf::decode_text_string(o).ok())
                && (uri.starts_with("https://")
                    || uri.starts_with("http://")
                    || uri.starts_with("mailto:"))
            {
                let [l, t, r, b] = ctm.rect(
                    num(&rect[0]),
                    num(&rect[1]),
                    num(&rect[2]) - num(&rect[0]),
                    num(&rect[3]) - num(&rect[1]),
                );
                for cell in &mut c.page.cells {
                    let [x, y, x2, y2] = cell.bbox;
                    if (l..=r).contains(&((x + x2) * 0.5)) && (t..=b).contains(&((y + y2) * 0.5)) {
                        cell.hyperlink = Some(uri.clone())
                    }
                }
            }
        }
        let undecodable = c.unmapped > 0 && c.unmapped * 2 >= c.glyphs;
        c.page.no_text = c.page.cells.iter().all(|v| v.text.trim().is_empty());
        let unusable = c.page.no_text || undecodable || garbled(&c.page.cells);
        let ocr = match options.ocr {
            OcrMode::Force => true,
            OcrMode::Auto => unusable,
            OcrMode::Off => false,
        } && ocr::unavailable().is_none();
        if undecodable && !ocr {
            return Err(Error::UndecodablePage {
                page: page_no as usize,
                unmapped: c.unmapped,
                total: c.glyphs,
            }
            .into());
        }
        if ocr {
            pending.push((canvases.len(), unusable, undecodable));
        } else {
            if c.unmapped > 0 {
                engine.output.warnings.push(format!(
                    "page {page_no}: {} of {} glyphs could not be decoded, check the original page",
                    c.unmapped, c.glyphs,
                ));
            }
            if c.page.no_text {
                engine.output.warnings.push(format!(
                    "page {page_no}: no extractable text (no text layer; possibly scanned, outlined or blank)"
                ))
            }
            if options.ocr == OcrMode::Force || unusable && options.ocr == OcrMode::Auto {
                skipped += 1;
            }
        }
        canvases.push(c)
    }
    if skipped > 0
        && let Some(why) = ocr::unavailable()
    {
        engine
            .output
            .warnings
            .push(format!("OCR skipped on {skipped} page(s): {why}"));
    }
    options.reading(share, total, &mut reported)?;
    let pdf = RenderPdf::new(data.to_vec()).ok();
    // Page OCR and picture OCR work, in pages, still ahead.
    let steps = pending.len()
        + if options.ocr == OcrMode::Auto {
            canvases.len() - pending.len()
        } else {
            0
        };
    let mut stepped = 0;
    if let Some(pdf) = &pdf {
        for batch in pending.chunks(BATCH) {
            let mut jobs = vec![];
            let mut failed = vec![];
            for &(i, ..) in batch {
                options.check_cancelled()?;
                let c = &canvases[i];
                let scale = ocr_scale(c);
                match raster(pdf, c.page.number.expect("PDF page"), scale) {
                    Ok(img) => jobs.push(Crop {
                        rect: None,
                        scale,
                        img: image::DynamicImage::from(img).to_luma8(),
                    }),
                    Err(e) => failed.push((i, e)),
                }
            }
            let mut found = recognize_all(&jobs).into_iter();
            for &(i, unusable, undecodable) in batch {
                let c = &mut canvases[i];
                let n = c.page.number.expect("PDF page");
                let result = match failed.iter().position(|f| f.0 == i) {
                    Some(k) => Err(failed.swap_remove(k).1),
                    None => found.next().expect("one result per page"),
                };
                match result {
                    Ok(cells) => recognize_page(c, cells, engine.output, !unusable),
                    Err(e) => engine
                        .output
                        .warnings
                        .push(format!("page {n}: OCR failed: {e}")),
                }
                // OCR could not stand in for the glyphs, or read only a part
                // of them: do not lose the page silently.
                let read = c
                    .page
                    .cells
                    .iter()
                    .chain(&c.words)
                    .flat_map(|v| v.text.chars())
                    .filter(|v| !v.is_whitespace())
                    .count();
                if undecodable && (!c.page.ocr || read * 2 < c.glyphs) {
                    return Err(Error::UndecodablePage {
                        page: n,
                        unmapped: c.unmapped,
                        total: c.glyphs,
                    }
                    .into());
                }
            }
            stepped += batch.len();
            options.reading(
                share + (1. - share) * stepped as f64 / steps as f64,
                total,
                &mut reported,
            )?;
        }
        if options.ocr == OcrMode::Auto {
            let others = (0..canvases.len())
                .filter(|i| !pending.iter().any(|p| p.0 == *i))
                .collect::<Vec<_>>();
            let mut next = others.into_iter().peekable();
            while next.peek().is_some() {
                let mut jobs: Vec<(usize, Crop)> = vec![];
                let mut taken = 0;
                while jobs.len() < BATCH
                    && let Some(i) = next.next()
                {
                    taken += 1;
                    options.check_cancelled()?;
                    match picture_crops(&canvases[i], pdf) {
                        Ok(v) => jobs.extend(v.into_iter().map(|j| (i, j))),
                        Err(e) => {
                            let n = canvases[i].page.number.expect("PDF page");
                            engine
                                .output
                                .warnings
                                .push(format!("page {n}: picture OCR failed: {e}"))
                        }
                    }
                }
                let (pages, crops): (Vec<_>, Vec<_>) = jobs.into_iter().unzip();
                for ((i, crop), found) in pages.into_iter().zip(&crops).zip(recognize_all(&crops)) {
                    let c = &mut canvases[i];
                    match found {
                        Ok(cells) => recognize_picture(c, crop.rect.expect("picture"), cells),
                        Err(e) => {
                            let n = c.page.number.expect("PDF page");
                            engine
                                .output
                                .warnings
                                .push(format!("page {n}: picture OCR failed: {e}"))
                        }
                    }
                }
                stepped += taken;
                options.reading(
                    share + (1. - share) * stepped as f64 / steps as f64,
                    total,
                    &mut reported,
                )?;
            }
        }
    } else if !pending.is_empty() {
        engine
            .output
            .warnings
            .push("OCR skipped: cannot open page renderer".into());
    }
    // Keep native glyph strings intact for callers. Only layout sees these boundaries.
    let mut restore = vec![];
    if options.docling_spacing {
        for (n, c) in canvases.iter_mut().enumerate() {
            let cells = &mut c.page.cells;
            for i in 1..cells.len().saturating_sub(1) {
                let (a, b, z) = (&cells[i - 1], &cells[i], &cells[i + 1]);
                if b.text.chars().all(|v| v.is_ascii_digit())
                    && b.size < a.size * 0.9
                    && b.size < z.size * 0.9
                    && b.bbox[3] < a.bbox[3]
                    && b.bbox[3] > a.bbox[1]
                    && (b.bbox[0] - a.bbox[2]).abs() < a.size * 0.2
                    && (z.bbox[0] - b.bbox[2]).abs() < z.size * 0.2
                    && a.text.ends_with(char::is_alphabetic)
                    && z.text.starts_with(char::is_alphabetic)
                {
                    restore.push((n, i, b.text.clone()));
                    cells[i].text = format!(" {} ", b.text);
                }
            }
        }
    }
    let mut originals = vec![];
    for (i, c) in canvases.iter_mut().enumerate() {
        let math = c
            .page
            .cells
            .iter()
            .any(|c| c.font.to_ascii_lowercase().contains("math"));
        let equation = c.page.cells.iter().any(|c| c.text == "=");
        if math || equation {
            originals.push((i, c.page.cells.clone()));
            if equation {
                layout::equation_fractions(&mut c.page.cells, &c.rules);
            }
            if math {
                text::fractions(&mut c.page.cells, &c.rules);
            }
        }
    }
    #[cfg(feature = "full")]
    if pdf.is_none() {
        out.warnings
            .push("layout unavailable: cannot open page renderer".into());
    }
    layout::assemble(out, canvases, pdf.as_ref(), options)?;
    for (n, cells) in originals {
        out.pages[n].cells = cells;
    }
    for (n, i, t) in restore {
        out.pages[n].cells[i].text = t
    }
    Ok(())
}

use hayro::hayro_syntax::Pdf as RenderPdf;

/// Most of the page's text is private-use or replacement glyphs: a font
/// without a usable mapping, not readable text.
fn garbled(cells: &[Cell]) -> bool {
    let (mut bad, mut all) = (0, 0);
    for c in cells.iter().flat_map(|c| c.text.chars()) {
        if c.is_whitespace() {
            continue;
        }
        all += 1;
        if matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fffd}') {
            bad += 1
        }
    }
    all >= 20 && bad * 2 >= all
}

/// Pixels per point for OCR, as Docling renders for its OCR: 216 dpi,
/// reduced where a large page would exceed the renderer's limits.
fn ocr_scale(c: &Canvas) -> f32 {
    let (w, h) = (c.page.width, c.page.height);
    3f32.min((30e6 / (w * h)).sqrt()).min(15_000. / w.max(h))
}

fn ocr_cells(img: &image::GrayImage, scale: f32, offset: [f32; 2]) -> Result<Vec<Cell>> {
    Ok(ocr::words(img)?
        .into_iter()
        .map(|w| {
            let [l, t, r, b] = w.rect.map(|v| v / scale);
            let top = t + offset[1];
            let size = (w.line / scale).max(b - t);
            Cell {
                // Separate boxes are separate words, however close.
                text: w.text + " ",
                font: "OCR".into(),
                hyperlink: None,
                size,
                bbox: [l + offset[0], top, r + offset[0], top + size],
            }
        })
        .collect())
}

/// Characters per square point below which a scanned page reads as a
/// drawing: about 190 characters on a Letter page. Scanned text pages run
/// at twice that or more, drawing sheets at a third of it.
const SPARSE: f32 = 4e-4;

/// Replace a page's text layer with recognized text. On a page without a
/// usable text layer the scanned image itself is the page, not a picture
/// on it. `forced` pages had a usable text layer.
fn recognize_page(c: &mut Canvas, cells: Vec<Cell>, d: &mut Document, forced: bool) {
    let n = c.page.number.expect("PDF page");
    c.page.no_text = cells.iter().all(|v| v.text.trim().is_empty());
    c.page.ocr = !c.page.no_text;
    let area = c.page.width * c.page.height;
    let chars = cells
        .iter()
        .map(|v| v.text.trim().chars().count())
        .sum::<usize>();
    // A scanned drawing holds a few labels, not paragraphs: its words go
    // with the picture, as on any other raster picture, and the page still
    // counts as one without text.
    let sheet = c
        .pics
        .iter()
        .map(|p| p.0)
        .find(|r| (r[2] - r[0]) * (r[3] - r[1]) >= area * 0.6)
        .filter(|_| !forced && !c.page.no_text && (chars as f32) < area * SPARSE);
    d.warnings.push(if c.page.no_text {
        format!("page {n}: no extractable text (no text layer; OCR found no text either)")
    } else if sheet.is_some() {
        format!(
            "page {n}: no extractable text (no text layer; OCR read a few words in its picture)"
        )
    } else if forced {
        format!("page {n}: text layer replaced by OCR")
    } else {
        format!("page {n}: no usable text layer, text recognized by OCR")
    });
    if let Some(r) = sheet {
        c.page.no_text = true;
        c.page.cells.clear();
        c.words = cells;
        c.recognized.push(r);
    } else if !c.page.no_text || forced {
        // The scan itself stays a picture of the page; its text joins the
        // body.
        c.page.cells = cells;
    }
}

/// Raster pictures large enough to hold text, cut from the page rendered
/// for OCR. Nothing renders when there are none or OCR cannot run.
fn picture_crops(c: &Canvas, pdf: &RenderPdf) -> Result<Vec<Crop>> {
    let area = c.page.width * c.page.height;
    let rects = c
        .pics
        .iter()
        .map(|p| p.0)
        .filter(|r| {
            let a = (r[2] - r[0]) * (r[3] - r[1]);
            a > area * 0.05 && a < area * 0.95
        })
        .collect::<Vec<_>>();
    if rects.is_empty() || ocr::unavailable().is_some() {
        return Ok(vec![]);
    }
    let scale = ocr_scale(c);
    let page = raster(pdf, c.page.number.expect("PDF page"), scale)?;
    let page = image::DynamicImage::from(page).to_luma8();
    let mut out = vec![];
    for r in rects {
        let [l, t, rr, b] = r.map(|v| (v.max(0.) * scale) as u32);
        let (w, h) = (
            rr.min(page.width()).saturating_sub(l),
            b.min(page.height()).saturating_sub(t),
        );
        if w >= 32 && h >= 32 {
            out.push(Crop {
                rect: Some(r),
                scale,
                img: image::imageops::crop_imm(&page, l, t, w, h).to_image(),
            });
        }
    }
    Ok(out)
}

/// Keep a picture's recognized words where the text layer has none there.
fn recognize_picture(c: &mut Canvas, r: [f32; 4], found: Vec<Cell>) {
    let fresh = found
        .into_iter()
        .filter(|w| {
            !c.page.cells.iter().any(|n| {
                !n.text.trim().is_empty()
                    && n.bbox[0] < w.bbox[2]
                    && n.bbox[2] > w.bbox[0]
                    && n.bbox[1] < w.bbox[3]
                    && n.bbox[3] > w.bbox[1]
            })
        })
        .collect::<Vec<_>>();
    if !fresh.is_empty() {
        c.words.extend(fresh);
        c.recognized.push(r);
    }
}

/// An image waiting for OCR: a whole page, or a picture on it.
struct Crop {
    rect: Option<[f32; 4]>,
    scale: f32,
    img: image::GrayImage,
}

/// Recognize several images at once; one image alone leaves most cores
/// idle.
fn recognize_all(jobs: &[Crop]) -> Vec<Result<Vec<Cell>>> {
    use rayon::prelude::*;
    jobs.par_iter()
        .map(|j| {
            let [l, t, ..] = j.rect.unwrap_or_default();
            ocr_cells(&j.img, j.scale, [l.max(0.), t.max(0.)])
        })
        .collect()
}

/// Pages or pictures rendered for OCR at a time: enough to keep the cores
/// busy, few enough to bound memory.
const BATCH: usize = 8;

/// Render a one-based page at the requested pixels per PDF point, on white.
pub fn render_page(bytes: &[u8], number: usize, scale: f32) -> Result<image::RgbImage> {
    raster(
        &RenderPdf::new(bytes.to_vec()).map_err(|e| anyhow::anyhow!("{e:?}"))?,
        number,
        scale,
    )
}
fn raster(pdf: &RenderPdf, number: usize, scale: f32) -> Result<image::RgbImage> {
    let page = pdf
        .pages()
        .get(number.checked_sub(1).context("pages start at one")?)
        .context("missing page")?;
    let (w, h) = page.render_dimensions();
    anyhow::ensure!(
        (1.0..=16000.).contains(&(w * scale))
            && (1.0..=16000.).contains(&(h * scale))
            && w * h * scale * scale <= 32e6,
        "invalid or excessive page size"
    );
    let p = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    let rgb = p
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|x| [x[0], x[1], x[2]])
        .collect();
    image::RgbImage::from_raw(p.width().into(), p.height().into(), rgb).context("page buffer")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;
    #[test]
    fn fax_scan() {
        let mut writer = fax::encoder::Encoder::new(fax::VecWriter::new());
        writer
            .encode_line([fax::Color::Black, fax::Color::White].into_iter(), 2)
            .unwrap();
        let data = writer.finish().unwrap().finish();
        let s = Stream::new(
            dictionary! {"Width"=>2,"Height"=>1,"ColorSpace"=>"DeviceGray","Filter"=>"CCITTFaxDecode","DecodeParms"=>dictionary!{"K"=>-1,"Columns"=>2}},
            data,
        );
        assert_eq!(
            decode_image(&Pdf::new(), &s).unwrap().to_luma8().as_raw(),
            &[0, 255]
        )
    }
    #[test]
    fn four_channel_profile() {
        let mut doc = Pdf::new();
        let icc = doc.add_object(Stream::new(dictionary! {"N"=>4}, vec![]));
        let s = Stream::new(
            dictionary! {"Width"=>1,"Height"=>1,"ColorSpace"=>vec!["ICCBased".into(),icc.into()]},
            vec![255, 0, 0, 0],
        );
        assert_eq!(
            decode_image(&doc, &s).unwrap().to_rgb8().as_raw(),
            &[0, 255, 255]
        )
    }
}
