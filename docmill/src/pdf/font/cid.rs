//! PDF character codes, CIDs, glyph indices and Unicode are different domains.
//! A ToUnicode map translates the original code. The encoding CMap determines
//! its length and the CID used for widths and character-collection fallback.
use super::*;
use hayro_cmap::{CMapName, CidFamily, load_embedded};
use std::{cell::OnceCell, rc::Rc};

#[derive(Default)]
pub(in crate::pdf) struct Cache(HashMap<Vec<u8>, Rc<CMap>>);

impl Cache {
    fn named(&mut self, name: CMapName<'_>) -> Option<Rc<CMap>> {
        if let Some(m) = self.0.get(name.to_bytes()) {
            return Some(m.clone());
        }
        let m = Rc::new(predefined(name)?);
        self.0.insert(name.to_bytes().to_vec(), m.clone());
        Some(m)
    }
}

fn predefined(name: CMapName<'_>) -> Option<CMap> {
    match name {
        CMapName::IdentityH => Some(CMap::identity_h()),
        CMapName::IdentityV => Some(CMap::identity_v()),
        _ => CMap::parse(load_embedded(name)?, load_embedded),
    }
}

pub(super) fn read(doc: &Pdf, obj: &Obj) -> Option<CMap> {
    fn inner(doc: &Pdf, obj: &Obj, depth: u8, budget: usize) -> Option<CMap> {
        if depth == 0 || budget == 0 {
            return None;
        }
        if let Ok(name) = obj.as_name() {
            return predefined(CMapName::from_bytes(name));
        }
        let stream = obj.as_stream().ok()?;
        let bytes = stream.get_plain_content_with_limit(budget).ok()?;
        if let Some(base) = get(doc, &stream.dict, b"UseCMap")
            .and_then(|b| inner(doc, b, depth - 1, budget.checked_sub(bytes.len())?))
        {
            return CMap::parse_with_base(&bytes, base);
        }
        // Some producers refer to a non-standard parent by name. Keep local
        // bfchar/bfrange definitions even if that parent is unavailable.
        CMap::parse(&bytes, |name| {
            load_embedded(name).or(Some(b"begincmap endcmap"))
        })
    }
    inner(doc, obj, 8, 16 << 20)
}

fn collection(doc: &Pdf, desc: &Dict) -> Option<CidFamily> {
    let d = get(doc, desc, b"CIDSystemInfo")?.as_dict().ok()?;
    let string = |key: &[u8]| {
        let obj = get(doc, d, key)?;
        obj.as_str().or_else(|_| obj.as_name()).ok()
    };
    Some(CidFamily::from_registry_ordering(
        string(b"Registry")?,
        string(b"Ordering")?,
    ))
}

pub(super) struct Decoder<'a> {
    encoding: Option<Rc<CMap>>,
    collection: Option<Rc<CMap>>,
    unknown: bool,
    doc: &'a Pdf,
    metrics: &'a Dict,
    glyphs: OnceCell<HashMap<u32, char>>,
}

impl<'a> Decoder<'a> {
    pub(super) fn new(doc: &'a Pdf, font: &Dict, metrics: &'a Dict, cache: &mut Cache) -> Self {
        let mut unknown = false;
        let encoding = get(doc, font, b"Encoding").and_then(|o| {
            if let Ok(n) = o.as_name() {
                if matches!(n, b"Identity-H" | b"Identity-V") {
                    return None;
                }
                let map = cache.named(CMapName::from_bytes(n));
                unknown = map.is_none();
                map
            } else {
                let map = read(doc, o).map(Rc::new);
                unknown = map.is_none();
                map
            }
        });
        let family = collection(doc, metrics)
            .and_then(|c| c.ucs2_cmap())
            .or_else(|| {
                encoding
                    .as_ref()?
                    .metadata()
                    .character_collection
                    .as_ref()?
                    .family
                    .ucs2_cmap()
            });
        Self {
            encoding,
            // Without the encoding CMap a code is not a CID. Guessing one
            // through the collection would print plausible wrong characters,
            // so such glyphs count as undecoded unless ToUnicode maps them.
            collection: family
                .filter(|_| !unknown)
                .and_then(|name| cache.named(name)),
            unknown,
            glyphs: OnceCell::new(),
            doc,
            metrics,
        }
    }

    pub(super) fn code(&self, bytes: &[u8]) -> (usize, u32, u32) {
        if let Some(map) = &self.encoding {
            let prefix = |len: usize| {
                bytes[..len]
                    .iter()
                    .fold(0, |code, &b| code << 8 | u32::from(b))
            };
            // The codespace decides the code length (PDF 32000 9.7.6.2):
            // the shortest prefix whose every byte lies inside a declared
            // range. Compare bytes, not integers: <8140> <9ffc> excludes
            // 0x8200. A 4-byte UTF-32 code can start with bytes that also
            // form a mapped 2-byte code in a base map.
            let ranges = std::iter::successors(Some(map.as_ref()), |m| m.base())
                .flat_map(CMap::codespace_ranges)
                .collect::<Vec<_>>();
            for len in 1..=bytes.len().min(4) {
                let inside = ranges.iter().any(|r| {
                    usize::from(r.byte_len()) == len
                        && (0..len).all(|k| {
                            let shift = 8 * (len - 1 - k);
                            let lo = (r.low() >> shift) & 0xff;
                            let hi = (r.high() >> shift) & 0xff;
                            (lo..=hi).contains(&u32::from(bytes[k]))
                        })
                });
                if inside {
                    let code = prefix(len);
                    let cid = map.lookup_cid_code(code, len as u8).unwrap_or(0);
                    return (len, code, cid);
                }
            }
            // A damaged codespace: take the shortest code the map resolves.
            for len in 1..=bytes.len().min(4) {
                let code = prefix(len);
                if let Some(cid) = map.lookup_cid_code(code, len as u8) {
                    return (len, code, cid);
                }
            }
            return (1, bytes[0].into(), 0);
        }
        let n = bytes.len().min(2);
        let code = bytes[..n].iter().fold(0, |k, &b| k << 8 | u32::from(b));
        (n, code, code)
    }

    pub(super) fn fallback(&self, id: u32) -> Option<BfString> {
        if id == 0 || self.unknown {
            return None;
        }
        if let Some(s) = self
            .collection
            .as_ref()
            .and_then(|m| m.lookup_bf_string(id))
        {
            return Some(s);
        }
        self.glyphs
            .get_or_init(|| self.reverse_map().unwrap_or_default())
            .get(&id)
            .copied()
            .map(BfString::Char)
    }

    fn reverse_map(&self) -> Option<HashMap<u32, char>> {
        if name_of(self.metrics) != b"CIDFontType2" {
            return None;
        }
        let bytes = truetype(self.doc, self.metrics)?;
        let face = FontRef::new(&bytes).ok()?;
        let mut inverse = HashMap::new();
        for (cp, gid) in face.charmap().mappings().take(0x110000) {
            if let Some(ch) = char::from_u32(cp)
                && !ch.is_control()
                && ch != char::REPLACEMENT_CHARACTER
                && gid.to_u32() != 0
            {
                inverse.entry(gid.to_u32()).or_insert(ch);
            }
        }
        signs::supplement(&face, &mut inverse);
        match get(self.doc, self.metrics, b"CIDToGIDMap") {
            None | Some(Obj::Name(_)) => Some(inverse),
            Some(mapping) => {
                let buf = mapping
                    .as_stream()
                    .ok()?
                    .get_plain_content_with_limit(131072)
                    .ok()?;
                Some(
                    buf.as_chunks::<2>()
                        .0
                        .iter()
                        .enumerate()
                        .filter_map(|(cid, pair)| {
                            let glyph = u32::from(u16::from_be_bytes(*pair));
                            Some((cid as u32, *inverse.get(&glyph)?))
                        })
                        .collect(),
                )
            }
        }
    }
}
