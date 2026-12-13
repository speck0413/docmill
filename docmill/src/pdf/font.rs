use super::*;
pub(super) mod bitmap;
use hayro_cmap::{BfString, CMap};
use lopdf::Encoding;
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, Size},
};
use std::collections::HashSet;
const SUPERSCRIPT: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];

fn unicode_map(doc: &Pdf, f: &Dict) -> Option<CMap> {
    get(doc, f, b"ToUnicode")
        .and_then(|o| o.as_stream().ok())
        .and_then(|st| st.get_plain_content_with_limit(16 << 20).ok())
        .and_then(|b| CMap::parse(&b, |_| None))
}
fn descendant<'a>(doc: &'a Pdf, f: &'a Dict) -> Option<&'a Dict> {
    get(doc, f, b"DescendantFonts")
        .and_then(|x| x.as_array().ok())
        .and_then(|a| a.first())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
}
fn identity_font(doc: &Pdf, metrics: &Dict) -> Option<Vec<u8>> {
    if name_of(metrics) != b"CIDFontType2"
        || get(doc, metrics, b"CIDToGIDMap").is_some_and(|o| o.as_name().ok() != Some(b"Identity"))
    {
        return None;
    }
    let font = get(doc, metrics, b"FontDescriptor")?.as_dict().ok()?;
    let bytes = get(doc, font, b"FontFile2")?
        .as_stream()
        .ok()?
        .get_plain_content_with_limit(16 << 20)
        .ok()?;
    Some(bytes)
}

// A PDF can give a raised glyph and a baseline digit the same ToUnicode
// value, at the same font size and baseline. Check the ink in the embedded
// TrueType subset, only for fonts where a CID really is the glyph index.
fn raised_digits(
    doc: &Pdf,
    metrics: &Dict,
    cmap: &CMap,
    widths: &HashMap<u32, f32>,
) -> Option<HashSet<u32>> {
    let bytes = identity_font(doc, metrics)?;
    let face = FontRef::new(&bytes).ok()?;
    let glyphs = face.glyph_metrics(Size::new(1.), LocationRef::default());
    let mut raised = HashSet::new();
    let mut normal = false;
    for &id in widths.keys() {
        if matches!(cmap.lookup_bf_string(id), Some(BfString::Char('0'..='9')))
            && let Some(b) = glyphs.bounds(GlyphId::new(id))
        {
            normal |= b.y_min < 0.1 && b.y_max > 0.55;
            if b.y_min > 0.2 && b.y_max > 0.55 && b.y_max - b.y_min < 0.55 {
                raised.insert(id);
            }
        }
    }
    normal.then_some(raised)
}

// The standard Symbol font has its own built-in encoding. A producer
// can omit both /ToUnicode and /Encoding for these non-Latin glyphs.
fn symbol(byte: u8) -> Option<char> {
    match byte {
        b'A'..=b'Z' => "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ"
            .chars()
            .nth((byte - b'A') as usize),
        b'a'..=b'z' => "αβχδεφγηιϕκλμνοπθρστυϖωξψζ"
            .chars()
            .nth((byte - b'a') as usize),
        b'-' => Some('−'),
        0xb0 => Some('°'),
        0xb1 => Some('±'),
        0xb4 => Some('×'),
        0xb8 => Some('÷'),
        0xa3 => Some('≤'),
        0xb3 => Some('≥'),
        0xb9 => Some('≠'),
        0xbc => Some('…'),
        0xa5 => Some('∞'),
        _ => None,
    }
}
// Some producers subset the Windows Symbol face by glyph ID. In that
// encoding even the negative sign is a control code. Require both the
// glyph ID and its advance in a matching, otherwise unmapped font.
fn symbol_id(id: u32, width: f32) -> Option<char> {
    match (id, width.round() as u32) {
        (16, 549) => Some('−'),
        (58, 768) => Some('Ω'),
        (80, 576) => Some('µ'),
        (86, 603) => Some('σ'),
        (113, 400) => Some('°'),
        _ => None,
    }
}
pub(super) struct Font<'a> {
    pub name: String,
    pub masks: HashMap<u32, bitmap::Glyph>,
    cmap: Option<CMap>,
    raised: HashSet<u32>,
    base: Option<Encoding<'a>>,
    cid: bool,
    symbolic: bool,
    symbol_ids: bool,
    widths: HashMap<u32, f32>,
    default: f32,
}
impl<'a> Font<'a> {
    pub fn new(doc: &'a Pdf, f: &'a Dict, cache: &bitmap::Cache) -> Self {
        let name = String::from_utf8_lossy(name(f, b"BaseFont")).into_owned();
        let cid = name_of(f) == b"Type0";
        // A ToUnicode map overrides the font's glyph encoding, including WinAnsi.
        // Read the forward map directly. Adjacent bfchar entries can map to
        // identical surrogate pairs. Coalescing them as a range increments
        // the second character, and expanding a range can exhaust memory.
        let cmap = unicode_map(doc, f);
        let base = if cid || (!f.has(b"Encoding") && f.has(b"ToUnicode")) {
            None
        } else {
            f.get_font_encoding_with_limit(doc, 16 << 20).ok()
        };
        let metrics = descendant(doc, f).unwrap_or(f);
        let default = if cid {
            number(metrics, b"DW", 1000.)
        } else {
            get(doc, f, b"FontDescriptor")
                .and_then(|x| x.as_dict().ok())
                .map_or(500., |m| number(m, b"MissingWidth", 500.))
        };
        let mut widths = HashMap::new();
        if let Some(arr) = array(doc, f, b"Widths") {
            let start = number(f, b"FirstChar", 0.) as u32;
            for (k, v) in arr.iter().enumerate() {
                widths.insert(start.saturating_add(k as u32), num(v));
            }
        }
        // A CID width range can be repeated with the same endpoints.
        // Bound work independently of how many distinct keys survive.
        let mut remaining = 1_000_000usize;
        if let Some(arr) = array(doc, metrics, b"W") {
            let mut it = arr.iter();
            while let (Some(first), Some(next)) = (it.next(), it.next()) {
                if remaining == 0 {
                    break;
                }
                let start = num(first) as u32;
                if let Ok(a) = next.as_array() {
                    for (k, w) in a.iter().enumerate() {
                        widths.insert(start.saturating_add(k as u32), num(w));
                    }
                } else if let Some(w) = it.next() {
                    for k in (start..=(num(next) as u32).min(65535)).take(remaining) {
                        remaining -= 1;
                        widths.insert(k, num(w));
                    }
                }
            }
        }
        let mut masks = HashMap::new();
        if name_of(f) == b"Type3"
            && cmap.is_none()
            && let Some(m) = array(doc, f, b"FontMatrix")
            && m.len() == 6
            && num(&m[0]) > 0.
            && num(&m[3]) > 0.
            && num(&m[1]) == 0.
            && num(&m[2]) == 0.
        {
            let matrix = Matrix::read(m);
            for w in widths.values_mut() {
                *w *= num(&m[0]) * 1000.;
            }
            masks = bitmap::glyphs(doc, f, cache).unwrap_or_default();
            for g in masks.values_mut() {
                let [l, b, r, t] = g.bounds;
                g.bounds = matrix.rect(l, b, r - l, t - b);
            }
        }
        let raised = cmap
            .as_ref()
            .and_then(|m| raised_digits(doc, metrics, m, &widths))
            .unwrap_or_default();
        Self {
            // Subset fonts sometimes give Symbol letters numeric /cNN
            // glyph names, with WinAnsi as a placeholder base encoding.
            symbol_ids: name.ends_with("_Symbol_00")
                && !f.has(b"Encoding")
                && !f.has(b"ToUnicode")
                && name_of(f) == b"TrueType",
            symbolic: matches!(name.rsplit('+').next(), Some("Symbol" | "SymbolMT"))
                && !f.has(b"ToUnicode")
                && (!f.has(b"Encoding")
                    || get(doc, f, b"Encoding")
                        .and_then(|o| o.as_dict().ok())
                        .and_then(|enc| array(doc, enc, b"Differences"))
                        .is_some_and(|diff| {
                            diff.iter().all(|v| {
                                v.as_i64().is_ok()
                                    || v.as_name().is_ok_and(|s| {
                                        s.starts_with(b"c") && s[1..].iter().all(u8::is_ascii_digit)
                                    })
                            })
                        })),
            name,
            masks,
            raised,
            cmap,
            base,
            cid,
            widths,
            default,
        }
    }
    pub fn glyph(&self, b: &[u8], reflected: bool) -> (usize, String, f32) {
        let mut n = if self.cid { 2.min(b.len()) } else { 1 };
        let mut mapped = None;
        if let Some(m) = &self.cmap {
            let mut key = 0;
            for (i, &c) in b.iter().take(4).enumerate() {
                key = (key << 8) + u32::from(c);
                let len = (i + 1) as u8;
                let ranges = m.codespace_ranges();
                if !(ranges.is_empty() && i + 1 == n
                    || ranges
                        .iter()
                        .any(|r| r.byte_len() == len && (r.low()..=r.high()).contains(&key)))
                {
                    continue;
                }
                n = i + 1;
                mapped = m.lookup_bf_string(key).map(|s| match s {
                    BfString::String(s) => s,
                    BfString::Char(c @ '0'..='9') if self.raised.contains(&key) => {
                        SUPERSCRIPT[c as usize - '0' as usize].to_string()
                    }
                    // Some Identity-H subsets copy the ANSI code into
                    // ToUnicode. Check the Symbol glyph and width too.
                    BfString::Char('¼')
                        if key == 125
                            && self.name.ends_with("SymbolMT")
                            && self.widths.get(&key) == Some(&1000.) =>
                    {
                        "…".into()
                    }
                    BfString::Char('-')
                        if key == 16
                            && self.name.ends_with("SymbolMT")
                            && self.widths.get(&key) == Some(&549.) =>
                    {
                        "−".into()
                    }
                    // Windows Symbol often uses a private-use mapping
                    // even with ToUnicode. Other fonts keep their PUA.
                    BfString::Char(c @ '\u{f020}'..='\u{f0ff}')
                        if self.name.ends_with("SymbolMT") =>
                    {
                        match c {
                            '\u{f06d}' => 'µ',
                            _ => symbol(c as u8).unwrap_or(c),
                        }
                        .to_string()
                    }
                    BfString::Char(c) => c.to_string(),
                });
                break;
            }
        }
        let bytes = &b[..n];
        let id = bytes.iter().fold(0u32, |v, x| (v << 8) + u32::from(*x));
        let s = mapped
            .or_else(|| {
                if self.symbol_ids {
                    symbol_id(id, *self.widths.get(&id)?).map(|v| v.to_string())
                } else {
                    None
                }
            })
            .or_else(|| self.masks.get(&id)?.values[usize::from(reflected)].map(|v| v.to_string()))
            .or_else(|| {
                self.symbolic
                    .then(|| symbol(bytes[0]))?
                    .map(|c| c.to_string())
            })
            .or_else(|| {
                self.base
                    .as_ref()?
                    .bytes_to_string(bytes)
                    .ok()
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| {
                if self.cid {
                    "�".into()
                } else {
                    encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
                }
            });
        let width = self.widths.get(&id).copied().unwrap_or_else(|| {
            if self.cid || !self.widths.is_empty() {
                return self.default;
            }
            if self.name.contains("Courier") {
                return 600.;
            }
            match s.as_str() {
                " " | "," | "." | "i" | "l" | "!" => 278.,
                "W" | "M" => 889.,
                _ => self.default,
            }
        });
        (n, s, width)
    }
}
