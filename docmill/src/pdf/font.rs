use super::*;
use hayro_cmap::{BfString, CMap};
use lopdf::Encoding;
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, Size},
};
use std::collections::HashSet;
const SUPERSCRIPT: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];

// A PDF can give a raised glyph and a baseline digit the same ToUnicode
// value, at the same font size and baseline. Check the ink in the embedded
// TrueType subset, only for fonts where a CID really is the glyph index.
fn raised_digits(
    doc: &Pdf,
    metrics: &Dict,
    cmap: &CMap,
    widths: &HashMap<u32, f32>,
) -> Option<HashSet<u32>> {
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
        0xb1 => Some('±'),
        0xb4 => Some('×'),
        0xb8 => Some('÷'),
        0xa3 => Some('≤'),
        0xb3 => Some('≥'),
        0xb9 => Some('≠'),
        0xa5 => Some('∞'),
        _ => None,
    }
}
pub(super) struct Font<'a> {
    pub name: String,
    cmap: Option<CMap>,
    raised: HashSet<u32>,
    base: Option<Encoding<'a>>,
    cid: bool,
    symbolic: bool,
    widths: HashMap<u32, f32>,
    default: f32,
}
impl<'a> Font<'a> {
    pub fn new(doc: &'a Pdf, f: &'a Dict) -> Self {
        let name = String::from_utf8_lossy(name(f, b"BaseFont")).into_owned();
        let cid = name_of(f) == b"Type0";
        // A ToUnicode map overrides the font's glyph encoding, including WinAnsi.
        // Read the forward map directly. Adjacent bfchar entries can map to
        // identical surrogate pairs. Coalescing them as a range increments
        // the second character, and expanding a range can exhaust memory.
        let cmap = get(doc, f, b"ToUnicode")
            .and_then(|o| o.as_stream().ok())
            .and_then(|st| st.get_plain_content_with_limit(16 << 20).ok())
            .and_then(|b| CMap::parse(&b, |_| None));
        let base = if cid || (!f.has(b"Encoding") && f.has(b"ToUnicode")) {
            None
        } else {
            f.get_font_encoding_with_limit(doc, 16 << 20).ok()
        };
        let metrics = get(doc, f, b"DescendantFonts")
            .and_then(|x| x.as_array().ok())
            .and_then(|a| a.first())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
            .unwrap_or(f);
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
        if let Some(arr) = array(doc, metrics, b"W") {
            let mut it = arr.iter();
            while let (Some(first), Some(next)) = (it.next(), it.next()) {
                let start = num(first) as u32;
                if let Ok(a) = next.as_array() {
                    for (k, w) in a.iter().enumerate() {
                        widths.insert(start.saturating_add(k as u32), num(w));
                    }
                } else if let Some(w) = it.next() {
                    for k in start..=(num(next) as u32).min(65535) {
                        widths.insert(k, num(w));
                    }
                }
            }
        }
        let raised = cmap
            .as_ref()
            .and_then(|m| raised_digits(doc, metrics, m, &widths))
            .unwrap_or_default();
        Self {
            // Subset fonts sometimes give Symbol letters numeric /cNN
            // glyph names, with WinAnsi as a placeholder base encoding.
            symbolic: name.rsplit('+').next() == Some("Symbol")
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
            raised,
            cmap,
            base,
            cid,
            widths,
            default,
        }
    }
    pub fn glyph(&self, b: &[u8]) -> (usize, String, f32) {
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
                    BfString::Char(c) => c.to_string(),
                });
                break;
            }
        }
        let bytes = &b[..n];
        let id = bytes.iter().fold(0u32, |v, x| (v << 8) + u32::from(*x));
        let s = mapped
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
