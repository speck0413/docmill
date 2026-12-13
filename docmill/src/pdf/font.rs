use super::*;
use lopdf::Encoding;
pub(super) struct Font<'a> {
    pub name: String,
    cmap: Option<Encoding<'a>>,
    base: Option<Encoding<'a>>,
    cid: bool,
    widths: HashMap<u32, f32>,
    default: f32,
}
impl<'a> Font<'a> {
    pub fn new(doc: &'a Pdf, f: &'a Dict) -> Self {
        let name = String::from_utf8_lossy(name(f, b"BaseFont")).into_owned();
        let cid = name_of(f) == b"Type0";
        // A ToUnicode map overrides the font's glyph encoding, including WinAnsi.
        let cmap = if f.has(b"ToUnicode") {
            let mut tmp = f.clone();
            tmp.remove(b"Encoding");
            tmp.set("Type", "Font");
            match tmp.get_font_encoding_with_limit(doc, 16 << 20) {
                Ok(Encoding::UnicodeMapEncoding(m)) => Some(Encoding::UnicodeMapEncoding(m)),
                _ => None,
            }
        } else {
            None
        };
        let base = if cid {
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
        Self {
            name,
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
        if let Some(Encoding::UnicodeMapEncoding(m)) = &self.cmap {
            let mut key = 0;
            for (i, &c) in b.iter().take(4).enumerate() {
                key = (key << 8) + u32::from(c);
                if let Some(s) = m.get(key, (i + 1) as u8) {
                    n = i + 1;
                    mapped = Some(String::from_utf16_lossy(&s));
                    break;
                }
            }
        }
        let bytes = &b[..n];
        let id = bytes.iter().fold(0u32, |v, x| (v << 8) + u32::from(*x));
        let s = mapped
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
