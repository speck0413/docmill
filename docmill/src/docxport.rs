//! Word (.docx) to a DoclingDocument, ported from Docling 2.157's
//! `MsWordDocumentBackend` (docling/backend/msword_backend.py, MIT, see NOTICE)
//! for its default options, with python-docx's reading rules where Docling
//! relies on them (styles, run properties, sections, hyperlinks).
//! Function names follow the Python ones.
//!
//! It follows Docling running without LibreOffice: EMF/WMF pictures and
//! pictures the decoder cannot read become pictures without an image, and
//! shapes and SmartArt outside text boxes are skipped. Not ported: reviewer
//! comments and XML comments (both in the notes layer), .doc/.rtf.
use crate::{Asset, Document, Limit, limits, omml};
use anyhow::{Context, Result};
use roxmltree::{Document as Xml, Node};
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const VML: &str = "urn:schemas-microsoft-com:vml";
const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const W10: &str = "urn:schemas-microsoft-com:office:word";
const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const SUPPORTED_NS: &[&str] = &[
    A,
    C,
    R,
    W,
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    MC,
    VML,
    WPS,
    W10,
    "http://schemas.microsoft.com/office/drawing/2010/main",
    W14,
];
const STRICT_PREFIX: &str = "http://purl.oclc.org/ooxml/";
const MAX_HEADING_LEVEL: i64 = 9;
const SPACER_AREA: u64 = 25;
const MAX_START_OVERRIDE: i64 = 32767;
const MAX_STYLE_DEPTH: usize = 10;
const MAX_CHART_TABLE_CELLS: usize = 100_000;

include!("docxsym.rs");

// ---------------------------------------------------------------- Python helpers

fn py_space(c: char) -> bool {
    crate::pyhtml::py_space(c)
}
fn py_strip(s: &str) -> &str {
    crate::pyhtml::py_strip(s)
}
fn lstrip(s: &str) -> &str {
    s.trim_start_matches(py_space)
}
fn rstrip(s: &str) -> &str {
    s.trim_end_matches(py_space)
}
/// Python's `int(s)` for a decimal string; None for its ValueError.
fn py_int(s: &str) -> Option<i64> {
    let t = py_strip(s);
    let (neg, digits) = match t.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    let v: i64 = digits.replace('_', "").parse().ok()?;
    Some(if neg { -v } else { v })
}
/// `str(float)` as Python writes it (repr: shortest round trip).
fn py_float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let sci = format!("{f:e}");
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if neg { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let n = digits.len() as i32;
        let point = exp + 1;
        let s = if point <= 0 {
            format!("0.{}{}", "0".repeat((-point) as usize), digits)
        } else if point >= n {
            format!("{}{}.0", digits, "0".repeat((point - n) as usize))
        } else {
            format!(
                "{}.{}",
                &digits[..point as usize],
                &digits[point as usize..]
            )
        };
        format!("{sign}{s}")
    } else {
        let m = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits
        };
        let es = if exp < 0 { "-" } else { "+" };
        format!("{sign}{m}e{es}{:02}", exp.abs())
    }
}
/// Python's `float(s)`.
fn py_float(s: &str) -> Option<f64> {
    let t = py_strip(s).replace('_', "");
    match t.to_ascii_lowercase().trim_start_matches(['+', '-']) {
        "inf" | "infinity" | "nan" => {}
        x if x.is_empty() || !x.chars().all(|c| c.is_ascii_digit() || ".eE+-".contains(c)) => {
            return None;
        }
        _ => {}
    }
    t.parse::<f64>().ok()
}

// ---------------------------------------------------------------- XML helpers

fn is(n: Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
}
fn local<'a>(n: Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}
/// The tag in Clark notation, `{ns}local`.
fn clark(n: Node) -> String {
    match n.tag_name().namespace() {
        Some(ns) => format!("{{{ns}}}{}", n.tag_name().name()),
        None => n.tag_name().name().to_owned(),
    }
}
fn kids<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(Node::is_element)
}
fn child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    kids(n).find(|c| is(*c, ns, name))
}
fn desc<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.descendants().skip(1).filter(Node::is_element)
}
fn find_desc<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    desc(n).find(|c| is(*c, ns, name))
}
fn wattr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attribute((W, name))
}
fn wval<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    wattr(n, "val")
}
/// A strict ancestor of `n` below `stop` matches.
fn anc_between(n: Node, stop: Node, ns: &str, name: &str) -> bool {
    for a in n.ancestors().skip(1) {
        if a == stop {
            return false;
        }
        if is(a, ns, name) {
            return true;
        }
    }
    false
}
fn key(n: Node) -> (usize, usize) {
    (n.document() as *const _ as usize, n.id().get_usize())
}
/// ST_OnOff with a default of true.
fn on_off(n: Node) -> bool {
    !matches!(wval(n), Some("0" | "false" | "off"))
}
fn opt_on_off(n: Option<Node>) -> Option<bool> {
    n.map(on_off)
}

// ---------------------------------------------------------------- package

#[derive(Clone, Debug)]
struct Rel {
    id: String,
    reltype: String,
    target_ref: String,
    external: bool,
    target: String,
}

struct Pkg {
    files: HashMap<String, Vec<u8>>,
    strict: bool,
}
impl Pkg {
    fn open(data: &[u8]) -> Result<Pkg> {
        let mut z = zip::ZipArchive::new(Cursor::new(data))?;
        let mut files = HashMap::new();
        let mut total = 0usize;
        anyhow::ensure!(z.len() <= 10_000, "too many members in the Word package");
        for i in 0..z.len() {
            let f = z.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            let name = f.name().to_owned();
            let limit = 128 << 20;
            limits::check(
                Limit::ExpandedBytes,
                usize::try_from(f.size()).unwrap_or(usize::MAX),
                limit,
            )?;
            let mut b = vec![];
            f.take((limit + 1) as u64).read_to_end(&mut b)?;
            limits::check(Limit::ExpandedBytes, b.len(), limit)?;
            total += b.len();
            limits::check(Limit::ExpandedBytes, total, 512 << 20)?;
            files.insert(name, b);
        }
        let strict = files
            .get("_rels/.rels")
            .is_some_and(|b| b.windows(19).any(|w| w == b"purl.oclc.org/ooxml"));
        Ok(Pkg { files, strict })
    }
    /// The text of an XML part, with Strict namespaces made Transitional.
    fn text(&self, name: &str) -> Option<String> {
        let b = self.files.get(name)?;
        let s = String::from_utf8_lossy(b);
        let s = s.trim_start_matches('\u{feff}');
        if self.strict && s.contains("purl.oclc.org/ooxml") {
            Some(strict_to_transitional(s))
        } else {
            Some(s.to_owned())
        }
    }
    fn rels(&self, part: &str) -> Vec<Rel> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = if part.is_empty() {
            "_rels/.rels".to_owned()
        } else if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let mut out = vec![];
        let Some(s) = self.text(&name) else {
            return out;
        };
        let Ok(doc) = Xml::parse_with_options(&s, opts()) else {
            return out;
        };
        for rel in doc
            .descendants()
            .filter(|n| n.is_element() && local(*n) == "Relationship")
        {
            let target = rel.attribute("Target").unwrap_or("");
            if target.starts_with('#') {
                continue;
            }
            let external = rel.attribute("TargetMode") == Some("External");
            let mut resolved = String::new();
            if !external {
                let mut pieces: Vec<&str> = if target.starts_with('/') || dir.is_empty() {
                    vec![]
                } else {
                    dir.split('/').collect()
                };
                for p in target.split('/') {
                    match p {
                        ".." => {
                            pieces.pop();
                        }
                        "" | "." => {}
                        _ => pieces.push(p),
                    }
                }
                resolved = pieces.join("/");
            }
            out.push(Rel {
                id: rel.attribute("Id").unwrap_or("").to_owned(),
                reltype: rel.attribute("Type").unwrap_or("").to_owned(),
                target_ref: target.to_owned(),
                external,
                target: resolved,
            });
        }
        out
    }
    /// python-docx's `iter_parts`: every part reachable through relationships.
    fn iter_parts(&self) -> Vec<String> {
        let mut visited: Vec<String> = vec![];
        let mut seen = HashSet::new();
        fn walk(p: &Pkg, src: &str, visited: &mut Vec<String>, seen: &mut HashSet<String>) {
            for rel in p.rels(src) {
                if rel.external || seen.contains(&rel.target) {
                    continue;
                }
                seen.insert(rel.target.clone());
                visited.push(rel.target.clone());
                if visited.len() > 100_000 {
                    return;
                }
                walk(p, &rel.target, visited, seen);
            }
        }
        walk(self, "", &mut visited, &mut seen);
        visited
    }
}
fn opts<'x>() -> roxmltree::ParsingOptions<'x> {
    roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    }
}
fn strict_to_transitional(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(STRICT_PREFIX) {
        out += &rest[..i];
        let tail = &rest[i + STRICT_PREFIX.len()..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || "_./-".contains(c)))
            .unwrap_or(tail.len());
        if end == 0 {
            out += STRICT_PREFIX;
            rest = tail;
            continue;
        }
        let uri = &rest[i..i + STRICT_PREFIX.len() + end];
        let mapped = match uri {
            "http://purl.oclc.org/ooxml/descriptions/base" => {
                "http://descriptions.openxmlformats.org/description/base".to_owned()
            }
            "http://purl.oclc.org/ooxml/descriptions/full" => {
                "http://descriptions.openxmlformats.org/description/full".to_owned()
            }
            "http://purl.oclc.org/ooxml/officeDocument/relationships/customXml" => {
                "http://schemas.openxmlformats.org/officeDocument/2006/customXml".to_owned()
            }
            "http://purl.oclc.org/ooxml/officeDocument/relationships/metadata/thumbnail" => {
                "http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"
                    .to_owned()
            }
            _ => {
                let r = tail[..end]
                    .replace("extendedProperties", "extended-properties")
                    .replace("customProperties", "custom-properties");
                match r.split_once('/') {
                    None => format!("http://schemas.openxmlformats.org/{r}/2006"),
                    Some((seg, t)) => {
                        format!("http://schemas.openxmlformats.org/{seg}/2006/{t}")
                    }
                }
            }
        };
        out += &mapped;
        rest = &tail[end..];
    }
    out + rest
}

// ---------------------------------------------------------------- numbering formats

fn letter_marker(v: i64) -> String {
    if v <= 0 {
        return v.to_string();
    }
    let c = (b'a' + ((v - 1) % 26) as u8) as char;
    c.to_string().repeat(((v - 1) / 26 + 1) as usize)
}
fn roman_marker(v: i64) -> String {
    if v <= 0 {
        return v.to_string();
    }
    const R: &[(i64, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut rem = v;
    let mut s = String::new();
    for (amount, numeral) in R {
        let n = rem / amount;
        rem %= amount;
        s += &numeral.repeat(n as usize);
    }
    s
}
const CJK_DIGITS: &str = "一二三四五六七八九";
fn nth(s: &str, i: usize) -> char {
    s.chars().nth(i).unwrap()
}
fn positional(v: i64, digits: &str) -> String {
    if v < 0 {
        return v.to_string();
    }
    v.to_string()
        .chars()
        .map(|c| nth(digits, c.to_digit(10).unwrap() as usize))
        .collect()
}
fn sequence(v: i64, symbols: &str) -> String {
    let n = symbols.chars().count() as i64;
    if (1..=n).contains(&v) {
        nth(symbols, (v - 1) as usize).to_string()
    } else {
        v.to_string()
    }
}
fn chinese_grouped(v: i64, digits: &str, units: [&str; 4], myriad: &str, zero: &str) -> String {
    let mut parts = String::new();
    let mut pending = false;
    let text = v.to_string();
    let len = text.len();
    for (i, ch) in text.chars().enumerate() {
        let power = len - 1 - i;
        let d = ch.to_digit(10).unwrap() as usize;
        if d == 0 {
            pending = !parts.is_empty();
        } else {
            if pending {
                parts += zero;
                pending = false;
            }
            parts.push(nth(digits, d - 1));
            parts += units[power % 4];
        }
        if power == 4 {
            parts += myriad;
        }
    }
    parts
}
fn chinese_counting(v: i64) -> String {
    if v < 0 {
        return v.to_string();
    }
    if v >= 100 || v == 0 {
        return positional(v, "\u{25cb}一二三四五六七八九");
    }
    let (tens, ones) = (v / 10, v % 10);
    let mut t = String::new();
    if tens > 0 {
        if tens != 1 {
            t.push(nth(CJK_DIGITS, (tens - 1) as usize));
        }
        t += "十";
    }
    if ones > 0 {
        t.push(nth(CJK_DIGITS, (ones - 1) as usize));
    }
    t
}
fn chinese_counting_thousand(v: i64) -> String {
    if v < 0 {
        return v.to_string();
    }
    if v == 0 {
        return "\u{3007}".into();
    }
    if v >= 1_000_000 {
        return String::new();
    }
    if (10..=19).contains(&v) {
        let mut s = "十".to_owned();
        if v > 10 {
            s.push(nth(CJK_DIGITS, (v - 11) as usize));
        }
        return s;
    }
    chinese_grouped(v, CJK_DIGITS, ["", "十", "百", "千"], "万", "\u{3007}")
}
fn chinese_legal(v: i64) -> String {
    if v < 0 {
        return v.to_string();
    }
    if v == 0 {
        return "零".into();
    }
    if v >= 1_000_000 {
        return String::new();
    }
    chinese_grouped(v, "壹贰叁肆伍陆柒捌玖", ["", "拾", "佰", "仟"], "萬", "零")
}
fn japanese_group(mut v: i64, explicit_one_thousand: bool) -> String {
    let mut s = String::new();
    for (unit_value, unit) in [(1000, "千"), (100, "百"), (10, "十")] {
        let d = v / unit_value;
        v %= unit_value;
        if d == 0 {
            continue;
        }
        if d > 1 || (unit == "千" && explicit_one_thousand) {
            s.push(nth(CJK_DIGITS, (d - 1) as usize));
        }
        s += unit;
    }
    if v > 0 {
        s.push(nth(CJK_DIGITS, (v - 1) as usize));
    }
    s
}
fn japanese_counting(v: i64) -> String {
    if v < 0 {
        return v.to_string();
    }
    if v == 0 {
        return "\u{3007}".into();
    }
    if v >= 1_000_000 {
        return String::new();
    }
    let (my, rest) = (v / 10_000, v % 10_000);
    let mut t = String::new();
    if my > 0 {
        if my == 1 {
            t.push(nth(CJK_DIGITS, 0));
        } else {
            t += &japanese_group(my, false);
        }
        t += "万";
    }
    if rest > 0 {
        t += &japanese_group(rest, my > 0);
    }
    t
}
fn format_enum_counter(counter: i64, num_fmt: Option<&str>) -> String {
    if counter >= 0 {
        let cjk = match num_fmt {
            Some("chineseCounting") => Some(chinese_counting(counter)),
            Some("chineseCountingThousand") => Some(chinese_counting_thousand(counter)),
            Some("chineseLegalSimplified") => Some(chinese_legal(counter)),
            Some("ideographDigital") => Some(positional(counter, "\u{3007}一二三四五六七八九")),
            Some("ideographTraditional") => Some(sequence(counter, "甲乙丙丁戊己庚辛壬癸")),
            Some("ideographZodiac") => Some(sequence(counter, "子丑寅卯辰巳午未申酉戌亥")),
            Some("japaneseCounting") => Some(japanese_counting(counter)),
            Some("decimalFullWidth") => Some(positional(
                counter,
                "\u{ff10}\u{ff11}\u{ff12}\u{ff13}\u{ff14}\u{ff15}\u{ff16}\u{ff17}\u{ff18}\u{ff19}",
            )),
            Some("decimalEnclosedCircle") => Some(sequence(
                counter,
                &(0x2460..0x2474)
                    .filter_map(char::from_u32)
                    .collect::<String>(),
            )),
            _ => None,
        };
        if let Some(s) = cjk {
            return s;
        }
    }
    match num_fmt {
        Some("lowerLetter") => letter_marker(counter),
        Some("upperLetter") => letter_marker(counter).to_uppercase(),
        Some("lowerRoman") => roman_marker(counter).to_lowercase(),
        Some("upperRoman") => roman_marker(counter),
        Some("decimalZero") => {
            if counter < 0 {
                format!("-{:02}", -counter)
            } else {
                format!("{counter:02}")
            }
        }
        _ => counter.to_string(),
    }
}
const VISIBLE_FORMATS: &[&str] = &[
    "decimal",
    "lowerRoman",
    "upperRoman",
    "lowerLetter",
    "upperLetter",
    "decimalZero",
    "chineseCounting",
    "chineseCountingThousand",
    "chineseLegalSimplified",
    "ideographDigital",
    "ideographTraditional",
    "ideographZodiac",
    "japaneseCounting",
    "decimalFullWidth",
    "decimalEnclosedCircle",
];
fn non_decimal(f: Option<&str>) -> bool {
    f.is_some_and(|f| f != "decimal" && VISIBLE_FORMATS.contains(&f))
}
/// `%N` placeholders with one digit 1-9, as `_LEVEL_PLACEHOLDER`.
fn level_placeholders(t: &str) -> Vec<(usize, usize, i64)> {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'%' && (b'1'..=b'9').contains(&b[i + 1]) {
            out.push((i, i + 2, (b[i + 1] - b'0') as i64));
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}
/// `%\d+` placeholders (any number of ASCII digits; Python's \d is Unicode, but
/// numbering templates hold ASCII digits).
fn any_placeholders(t: &str) -> Vec<(usize, usize, i64)> {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 {
                out.push((i, j, t[i + 1..j].parse::<i64>().unwrap_or(i64::MAX)));
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}
fn replace_spans(t: &str, spans: &[(usize, usize, i64)], f: impl Fn(i64) -> String) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (s, e, n) in spans {
        out += &t[last..*s];
        out += &f(*n);
        last = *e;
    }
    out + &t[last..]
}
fn strip_chars<'a>(s: &'a str, chars: &str) -> &'a str {
    s.trim_matches(|c| chars.contains(c))
}

// ---------------------------------------------------------------- the document under construction

#[derive(Debug, Clone, PartialEq, Default)]
struct Fmt {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    script: u8,
}
impl Fmt {
    fn json(&self) -> V {
        json!({"bold":self.bold,"italic":self.italic,"underline":self.underline,"strikethrough":self.strike,"script":(["baseline","sub","super"][self.script as usize])})
    }
}
type Seg = (String, Option<Fmt>, Option<String>);
type Ref = String;
/// Text box paragraphs by container, with each one's position among its siblings.
type Container<'a, 'i> = ((usize, usize), Vec<(Node<'a, 'i>, usize)>);

#[derive(Default)]
struct Doc {
    texts: Vec<V>,
    groups: Vec<V>,
    tables: Vec<V>,
    pictures: Vec<V>,
    body: Vec<V>,
}
fn coll_of(r: &str) -> (&str, usize) {
    let (c, i) = r
        .trim_start_matches("#/")
        .split_once('/')
        .unwrap_or(("body", "0"));
    (c, i.parse().unwrap_or(0))
}
impl Doc {
    fn get(&self, r: &str) -> &V {
        let (c, i) = coll_of(r);
        match c {
            "texts" => &self.texts[i],
            "groups" => &self.groups[i],
            "tables" => &self.tables[i],
            _ => &self.pictures[i],
        }
    }
    fn node(&mut self, r: &str) -> &mut V {
        let (c, i) = coll_of(r);
        match c {
            "texts" => &mut self.texts[i],
            "groups" => &mut self.groups[i],
            "tables" => &mut self.tables[i],
            _ => &mut self.pictures[i],
        }
    }
    fn children(&self, parent: Option<&str>) -> Vec<String> {
        let list = match parent {
            None => &self.body,
            Some(p) => self.get(p)["children"].as_array().unwrap(),
        };
        list.iter()
            .map(|c| c["$ref"].as_str().unwrap_or("").to_owned())
            .collect()
    }
    fn children_mut(&mut self, parent: Option<&str>) -> &mut Vec<V> {
        match parent {
            None => &mut self.body,
            Some(p) => self.node(p)["children"].as_array_mut().unwrap(),
        }
    }
    fn add(&mut self, coll: &str, parent: Option<&str>, mut item: V, layer: Option<&str>) -> Ref {
        let len = match coll {
            "texts" => self.texts.len(),
            "groups" => self.groups.len(),
            "tables" => self.tables.len(),
            _ => self.pictures.len(),
        };
        let r = format!("#/{coll}/{len}");
        item["self_ref"] = json!(r);
        item["parent"] = json!({"$ref": parent.unwrap_or("#/body")});
        item["children"] = json!([]);
        item["content_layer"] = json!(layer.unwrap_or("body"));
        match coll {
            "texts" => self.texts.push(item),
            "groups" => self.groups.push(item),
            "tables" => self.tables.push(item),
            _ => self.pictures.push(item),
        }
        self.children_mut(parent).push(json!({"$ref": r}));
        r
    }
    fn label(&self, r: &str) -> &str {
        self.get(r)["label"].as_str().unwrap_or("")
    }
    fn is_list(&self, r: Option<&str>) -> bool {
        r.is_some_and(|r| r.starts_with("#/groups/") && self.label(r) == "list")
    }
    fn group(&mut self, parent: Option<&str>, label: &str, name: &str, layer: Option<&str>) -> Ref {
        self.add(
            "groups",
            parent,
            json!({"name": name, "label": label}),
            layer,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        parent: Option<&str>,
        label: &str,
        text: &str,
        fmt: Option<&Fmt>,
        link: Option<&str>,
        layer: Option<&str>,
    ) -> Ref {
        let mut v = json!({"label": label, "prov": [], "orig": text, "text": text,
            "formatting": fmt.map(Fmt::json), "hyperlink": link});
        match label {
            "section_header" => v["level"] = json!(1),
            "code" => {
                v["captions"] = json!([]);
                v["references"] = json!([]);
                v["footnotes"] = json!([]);
                v["code_language"] = json!("unknown");
            }
            _ => {}
        }
        self.add("texts", parent, v, layer)
    }
    #[allow(clippy::too_many_arguments)]
    fn list_item(
        &mut self,
        parent: Option<&str>,
        text: &str,
        enumerated: bool,
        marker: &str,
        fmt: Option<&Fmt>,
        link: Option<&str>,
        layer: Option<&str>,
    ) -> Ref {
        let r = self.text(parent, "list_item", text, fmt, link, layer);
        let v = self.node(&r);
        v["enumerated"] = json!(enumerated);
        v["marker"] = json!(marker);
        r
    }
    fn item_text(&self, r: &str) -> &str {
        self.get(r)["text"].as_str().unwrap_or("")
    }
    /// Remove text items with no children, renumbering the references.
    fn delete_texts(&mut self, refs: &[String]) {
        if refs.is_empty() {
            return;
        }
        let removed: HashSet<&str> = refs.iter().map(String::as_str).collect();
        for r in refs {
            let parent = self.get(r)["parent"]["$ref"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let p = if parent == "#/body" {
                None
            } else {
                Some(parent.as_str())
            };
            let kids = self.children_mut(p);
            if let Some(i) = kids.iter().position(|c| c["$ref"] == json!(r)) {
                kids.remove(i);
            }
        }
        let mut moved = HashMap::new();
        let mut next = 0;
        let mut kept = vec![];
        for (i, t) in std::mem::take(&mut self.texts).into_iter().enumerate() {
            let r = format!("#/texts/{i}");
            if removed.contains(r.as_str()) {
                continue;
            }
            if next != i {
                moved.insert(r, format!("#/texts/{next}"));
            }
            kept.push(t);
            next += 1;
        }
        self.texts = kept;
        fn update(v: &mut V, moved: &HashMap<String, String>) {
            match v {
                V::Array(a) => a.iter_mut().for_each(|x| update(x, moved)),
                V::Object(o) => {
                    for (k, x) in o.iter_mut() {
                        if (k == "$ref" || k == "self_ref")
                            && let Some(to) = x.as_str().and_then(|s| moved.get(s))
                        {
                            *x = V::String(to.clone());
                        } else {
                            update(x, moved);
                        }
                    }
                }
                _ => {}
            }
        }
        for coll in [
            &mut self.texts,
            &mut self.groups,
            &mut self.tables,
            &mut self.pictures,
            &mut self.body,
        ] {
            for v in coll.iter_mut() {
                update(v, &moved);
            }
        }
    }
}

fn table_cell(text: &str, r: usize, c: usize, cs: usize, header: bool, row_header: bool) -> V {
    json!({"text": text, "row_span": 1, "col_span": cs, "start_row_offset_idx": r,
        "end_row_offset_idx": r + 1, "start_col_offset_idx": c, "end_col_offset_idx": c + cs,
        "column_header": header, "row_header": row_header, "row_section": false})
}

// ---------------------------------------------------------------- the backend

#[derive(Clone)]
struct NestedList {
    slot: i64,
    start_ilevel: i64,
    outer_numid: i64,
    outer_ilevel: Option<i64>,
    outer_left_indent: i64,
}

#[derive(Clone, Default)]
struct History {
    names: Vec<Option<String>>,
    levels: Vec<Option<i64>>,
    numids: Vec<Option<i64>>,
    indents: Vec<Option<i64>>,
}

/// Python's `self.parents` dict: insertion-ordered keys.
#[derive(Clone, Default)]
struct Parents(Vec<(i64, Option<Ref>)>);
impl Parents {
    fn get(&self, k: i64) -> Option<Ref> {
        self.0.iter().find(|e| e.0 == k).and_then(|e| e.1.clone())
    }
    fn has(&self, k: i64) -> bool {
        self.0.iter().any(|e| e.0 == k)
    }
    fn set(&mut self, k: i64, v: Option<Ref>) {
        match self.0.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k, v)),
        }
    }
    fn keys(&self) -> Vec<i64> {
        self.0.iter().map(|e| e.0).collect()
    }
    fn len(&self) -> i64 {
        self.0.len() as i64
    }
    /// `for key in range(len(parents)): if key >= from: parents[key] = None`.
    fn clear_from(&mut self, from: i64) {
        for k in 0..self.len() {
            if k >= from {
                self.set(k, None)
            }
        }
    }
}

struct Backend<'a, 'i> {
    pkg: &'a Pkg,
    parts: &'a HashMap<String, Xml<'i>>,
    doc_part: String,
    current_part: String,
    styles: Option<Node<'a, 'i>>,
    numbering: Option<Node<'a, 'i>>,
    default_par_style: Option<Node<'a, 'i>>,
    uses_hidden: bool,
    name: String,
    doc: Doc,
    assets: Vec<Asset>,
    max_levels: i64,
    level_at_new_list: Option<i64>,
    level_start_ilevel: i64,
    parents: Parents,
    numbered_headers: HashMap<i64, i64>,
    heading_counters: HashMap<(i64, i64), i64>,
    processed: HashSet<(usize, usize)>,
    level: i64,
    list_counters: HashMap<(i64, i64), i64>,
    started_numids: HashSet<i64>,
    last_numid: Option<i64>,
    last_list_group: Option<Ref>,
    last_list_group_numid: Option<i64>,
    last_list_group_parent: Option<Option<Ref>>,
    deferred_empty: Vec<Ref>,
    nested_lists: Vec<NestedList>,
    last_list_left_indent: i64,
    content_layer: &'static str,
    history: History,
    prev_sibling_is_code: bool,
    force_new_code_block: bool,
    pending_code_blank_lines: usize,
    layer_around_hidden: Option<&'static str>,
}

impl<'a, 'i> Backend<'a, 'i> {
    // ------------------------------------------------------------ parts
    fn root(&self, part: &str) -> Option<Node<'a, 'i>> {
        self.parts.get(part).map(|d| d.root_element())
    }
    fn rel(&self, part: &str, id: &str) -> Option<Rel> {
        self.pkg.rels(part).into_iter().find(|r| r.id == id)
    }
    fn rel_by_type(&self, part: &str, kind: &str) -> Option<Rel> {
        self.pkg
            .rels(part)
            .into_iter()
            .find(|r| !r.external && r.reltype.rsplit('/').next() == Some(kind))
    }

    // ------------------------------------------------------------ styles
    fn style_by_id(&self, id: &str) -> Option<Node<'a, 'i>> {
        kids(self.styles?).find(|s| is(*s, W, "style") && wattr(*s, "styleId") == Some(id))
    }
    fn style_type<'n>(s: Node<'n, '_>) -> Option<&'n str> {
        wattr(s, "type").map(|t| if t == "list" { "numbering" } else { t })
    }
    fn default_style(&self, kind: &str) -> Option<Node<'a, 'i>> {
        kids(self.styles?)
            .filter(|s| {
                is(*s, W, "style")
                    && Self::style_type(*s) == Some(kind)
                    && wattr(*s, "default").is_some_and(|v| matches!(v, "1" | "true" | "on"))
            })
            .last()
    }
    fn get_style(&self, id: Option<&str>, kind: &str) -> Option<Node<'a, 'i>> {
        match id {
            None => self.default_style(kind),
            Some(id) => match self.style_by_id(id) {
                Some(s) if Self::style_type(s) == Some(kind) => Some(s),
                _ => self.default_style(kind),
            },
        }
    }
    fn par_style(&self, p: Node) -> Option<Node<'a, 'i>> {
        let id = child(p, W, "pPr")
            .and_then(|ppr| child(ppr, W, "pStyle"))
            .and_then(wval);
        self.get_style(id, "paragraph")
    }
    fn run_style(&self, r: Node) -> Option<Node<'a, 'i>> {
        let id = child(r, W, "rPr")
            .and_then(|rpr| child(rpr, W, "rStyle"))
            .and_then(wval);
        self.get_style(id, "character")
    }
    /// `_get_style_chain`: the style and its `basedOn` ancestors, while they
    /// are character, paragraph or table styles.
    fn chain(&self, style: Option<Node<'a, 'i>>) -> Vec<Node<'a, 'i>> {
        let mut out = vec![];
        let mut s = style;
        while let Some(st) = s
            && matches!(
                Self::style_type(st),
                Some("paragraph" | "character" | "table")
            )
            && out.len() < MAX_STYLE_DEPTH
        {
            out.push(st);
            s = child(st, W, "basedOn")
                .and_then(wval)
                .and_then(|id| self.style_by_id(id));
        }
        out
    }
    fn style_name(s: Node) -> Option<String> {
        let n = child(s, W, "name").and_then(wval)?;
        Some(match n {
            "caption" => "Caption".into(),
            "footer" => "Footer".into(),
            "header" => "Header".into(),
            x if x.starts_with("heading ")
                && x.len() == 9
                && (b'1'..=b'9').contains(&x.as_bytes()[8]) =>
            {
                format!("Heading {}", &x[8..])
            }
            x => x.to_owned(),
        })
    }
    fn style_id<'n>(s: Node<'n, '_>) -> Option<&'n str> {
        wattr(s, "styleId")
    }

    // ------------------------------------------------------------ run properties
    fn rpr<'n, 'm>(el: Node<'n, 'm>) -> Option<Node<'n, 'm>> {
        child(el, W, "rPr")
    }
    fn rpr_bool(el: Node, name: &str) -> Option<bool> {
        Self::rpr(el).and_then(|r| opt_on_off(child(r, W, name)))
    }
    fn font_name<'n>(el: Node<'n, '_>) -> Option<&'n str> {
        Self::rpr(el)
            .and_then(|r| child(r, W, "rFonts"))
            .and_then(|f| wattr(f, "ascii"))
    }
    /// `_get_format_from_run`. `parent` is the element the run belongs to
    /// (python-docx's `run._parent._element`), `chain` the paragraph style chain.
    fn run_format(&self, r: Node, parent: Option<Node>, chain: Option<&[Node]>) -> Fmt {
        let mut bold = Self::rpr_bool(r, "b") == Some(true);
        let not_off = |b: Node| !matches!(wval(b), Some("0" | "false"));
        if !bold {
            bold = desc(r).any(|b| is(b, W, "b") && not_off(b));
            if !bold && let Some(p) = parent {
                bold = child(p, W, "pPr")
                    .and_then(|x| child(x, W, "rPr"))
                    .map(|x| kids(x).any(|b| is(b, W, "b") && not_off(b)))
                    .unwrap_or(false);
            }
            if !bold && let Some(chain) = chain {
                bold = chain.iter().any(|s| Self::rpr_bool(*s, "b") == Some(true));
            }
        }
        let rpr = Self::rpr(r);
        let underline = rpr
            .and_then(|x| child(x, W, "u"))
            .and_then(wval)
            .is_some_and(|v| v != "none");
        let va = rpr.and_then(|x| child(x, W, "vertAlign")).and_then(wval);
        Fmt {
            bold,
            italic: Self::rpr_bool(r, "i") == Some(true),
            underline,
            strike: Self::rpr_bool(r, "strike") == Some(true),
            script: match va {
                Some("subscript") => 1,
                Some("superscript") => 2,
                _ => 0,
            },
        }
    }
    fn is_hidden_run(&self, r: Node, par_chain: &[Node]) -> bool {
        if let Some(h) = Self::rpr_bool(r, "vanish") {
            return h;
        }
        for s in self.chain(self.run_style(r)).iter().chain(par_chain) {
            if let Some(h) = Self::rpr_bool(*s, "vanish") {
                return h;
            }
        }
        false
    }
    fn is_hidden_paragraph(&self, p: Node) -> bool {
        if !self.uses_hidden || find_desc(p, omml::NS, "oMath").is_some() {
            return false;
        }
        let chain = self.chain(self.par_style(p));
        let runs: Vec<Node> = p
            .descendants()
            .filter(|r| is(*r, W, "r") && child(*r, W, "t").is_some())
            .collect();
        !runs.is_empty() && runs.iter().all(|r| self.is_hidden_run(*r, &chain))
    }

    // ------------------------------------------------------------ text
    fn sym_text(sym: Node) -> String {
        let Some(c) = u32::from_str_radix(wattr(sym, "char").unwrap_or(""), 16)
            .ok()
            .and_then(char::from_u32)
        else {
            return String::new();
        };
        if wattr(sym, "font").is_some_and(|f| py_strip(f).to_lowercase() == "symbol") {
            map_symbol(c).to_string()
        } else {
            c.to_string()
        }
    }
    fn inner_text(e: Node) -> String {
        match local(e) {
            "t" => omml::elem_text(e),
            "br" => match wattr(e, "type") {
                None | Some("textWrapping") => "\n".into(),
                _ => String::new(),
            },
            "cr" => "\n".into(),
            "noBreakHyphen" => "-".into(),
            "ptab" | "tab" => "\t".into(),
            _ => String::new(),
        }
    }
    /// `_get_run_text`: python-docx's `Run.text` plus `w:sym`.
    fn run_text(r: Node) -> String {
        let symbol = Self::font_name(r).is_some_and(|f| py_strip(f).to_lowercase() == "symbol");
        let mut s = String::new();
        for c in kids(r) {
            if c.tag_name().namespace() != Some(W) {
                continue;
            }
            match local(c) {
                "sym" => s += &Self::sym_text(c),
                "t" if symbol => s.extend(omml::elem_text(c).chars().map(map_symbol)),
                "br" | "cr" | "noBreakHyphen" | "ptab" | "t" | "tab" => s += &Self::inner_text(c),
                _ => {}
            }
        }
        s
    }
    /// python-docx's `Run.text`.
    fn pd_run_text(r: Node) -> String {
        kids(r)
            .filter(|c| {
                c.tag_name().namespace() == Some(W)
                    && matches!(
                        local(*c),
                        "br" | "cr" | "noBreakHyphen" | "ptab" | "t" | "tab"
                    )
            })
            .map(Self::inner_text)
            .collect()
    }
    /// python-docx's `Paragraph.text`.
    fn pd_par_text(p: Node) -> String {
        let mut s = String::new();
        for c in kids(p) {
            if is(c, W, "r") {
                s += &Self::pd_run_text(c);
            } else if is(c, W, "hyperlink") {
                for r in kids(c).filter(|r| is(*r, W, "r")) {
                    s += &Self::pd_run_text(r);
                }
            }
        }
        s
    }
    fn children_recursive<'n, 'm>(n: Node<'n, 'm>, out: &mut Vec<Node<'n, 'm>>) {
        for c in kids(n) {
            if matches!(local(c), "smartTag" | "customXml" | "ins" | "fldSimple") {
                Self::children_recursive(c, out);
            } else {
                out.push(c);
            }
        }
    }
    fn hyperlink_target(&self, h: Node) -> Option<String> {
        let rid = h.attribute((R, "id"));
        let mut address = match rid {
            Some(id) => self.rel(&self.current_part, id)?.target_ref,
            None => String::new(),
        };
        let fragment = wattr(h, "anchor").unwrap_or("");
        if !address.is_empty() && !fragment.is_empty() {
            address = format!("{address}#{fragment}");
        }
        if address.is_empty() {
            return None;
        }
        match crate::dochtml::url_scheme(&address) {
            Ok(None) => Some(crate::dochtml::posix_path(&address)),
            Ok(Some(s)) => crate::dochtml::valid_url(&address, &s).then_some(address),
            Err(()) => None,
        }
    }
    /// `_iter_paragraph_content`.
    fn paragraph_content(&self, p: Node, with_format: bool) -> Vec<Seg> {
        let mut content = vec![];
        let show_all = !self.uses_hidden || self.is_hidden_paragraph(p);
        let chain = self.chain(self.par_style(p));
        let shown = |r: Node| show_all || !self.is_hidden_run(r, &chain);
        let fmt = |r: Node| with_format.then(|| self.run_format(r, Some(p), Some(&chain)));
        let mut items = vec![];
        Self::children_recursive(p, &mut items);
        for c in items {
            match local(c) {
                "sdt" => {
                    let runs: Vec<Node> = kids(c)
                        .filter(|x| is(*x, W, "sdtContent"))
                        .flat_map(|x| x.descendants().filter(|r| is(*r, W, "r")))
                        .filter(|r| shown(*r))
                        .collect();
                    let text: String = runs
                        .iter()
                        .flat_map(|r| kids(*r).filter(|t| is(*t, W, "t")))
                        .flat_map(|t| t.children().filter(|x| x.is_text()))
                        .map(|x| x.text().unwrap_or(""))
                        .collect();
                    if text.is_empty() {
                        continue;
                    }
                    content.push((text, runs.first().and_then(|r| fmt(*r)), None));
                }
                "hyperlink" => {
                    let mut inner = vec![];
                    Self::children_recursive(c, &mut inner);
                    let all: Vec<Node> = inner.into_iter().filter(|r| is(*r, W, "r")).collect();
                    let runs: Vec<Node> = all.iter().copied().filter(|r| shown(*r)).collect();
                    if !all.is_empty() && runs.is_empty() {
                        continue;
                    }
                    content.push((
                        runs.iter().map(|r| Self::run_text(*r)).collect(),
                        runs.first().and_then(|r| fmt(*r)),
                        if with_format {
                            self.hyperlink_target(c)
                        } else {
                            None
                        },
                    ));
                }
                "r" if shown(c) => content.push((Self::run_text(c), fmt(c), None)),
                _ => {}
            }
        }
        content
    }
    fn paragraph_text(&self, p: Node) -> String {
        self.paragraph_content(p, true)
            .into_iter()
            .map(|s| s.0)
            .collect()
    }
    fn cell_text(&self, tc: Node) -> String {
        kids(tc)
            .filter(|p| is(*p, W, "p") && !self.is_hidden_paragraph(*p))
            .map(|p| {
                self.paragraph_content(p, false)
                    .into_iter()
                    .map(|s| s.0)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    /// `_get_paragraph_elements`.
    fn paragraph_elements(&self, p: Node) -> Vec<Seg> {
        let content = self.paragraph_content(p, true);
        let all: String = content.iter().map(|s| s.0.as_str()).collect();
        if py_strip(&all).is_empty() {
            return vec![(String::new(), None, None)];
        }
        let mut out: Vec<Seg> = vec![];
        let mut group = String::new();
        let mut prev: Option<Fmt> = None;
        for (mut text, f, link) in content {
            if (!py_strip(&text).is_empty() && f != prev) || link.is_some() {
                if !group.is_empty() {
                    out.push((std::mem::take(&mut group), prev.clone(), None));
                }
                group.clear();
                if link.is_some() {
                    out.push((text, f, link));
                    text = String::new();
                } else {
                    prev = f;
                }
            }
            group += &text;
        }
        if !group.is_empty() {
            out.push((group, prev, None));
        }
        trim_run_edges(out)
    }

    // ------------------------------------------------------------ parents and history
    fn get_level(&self) -> i64 {
        for (k, v) in &self.parents.0 {
            if *k >= 0 && v.is_none() {
                return *k;
            }
        }
        0
    }
    fn update_history(
        &mut self,
        name: &str,
        level: Option<i64>,
        numid: Option<i64>,
        ilvl: Option<i64>,
    ) {
        self.history.names.push(Some(name.to_owned()));
        self.history.levels.push(level);
        self.history.numids.push(numid);
        self.history.indents.push(ilvl);
    }
    fn prev_numid(&self) -> Option<i64> {
        *self.history.numids.last().unwrap()
    }
    fn prev_indent(&self) -> Option<i64> {
        *self.history.indents.last().unwrap()
    }
    fn sub_list_parent(&self, parent: Option<Ref>) -> Option<Ref> {
        if let Some(p) = &parent
            && self.doc.is_list(Some(p))
            && let Some(last) = self.doc.children(Some(p)).last()
            && self.doc.label(last) == "list_item"
        {
            return Some(last.clone());
        }
        parent
    }
    fn clear_list_group_cache(&mut self) {
        self.last_list_group = None;
        self.last_list_group_numid = None;
        self.last_list_group_parent = None;
    }
    fn get_or_create_list_group(
        &mut self,
        numid: i64,
        parent: Option<Ref>,
        elem_ref: &mut Vec<Ref>,
    ) -> Ref {
        if self.last_numid == Some(numid)
            && self.last_list_group.is_some()
            && self.last_list_group_numid == Some(numid)
            && self.last_list_group_parent.as_ref() == Some(&parent)
        {
            let mut trailing = vec![];
            for r in self.doc.children(parent.as_deref()).into_iter().rev() {
                if r.starts_with("#/texts/") && py_strip(self.doc.item_text(&r)).is_empty() {
                    trailing.push(r);
                    continue;
                }
                if Some(&r) == self.last_list_group.as_ref() {
                    for e in trailing {
                        if !self.deferred_empty.contains(&e) {
                            self.deferred_empty.push(e);
                        }
                    }
                    return self.last_list_group.clone().unwrap();
                }
                break;
            }
        }
        let layer = self.layer_around_hidden.unwrap_or(self.content_layer);
        let g = self
            .doc
            .group(parent.as_deref(), "list", "list", Some(layer));
        elem_ref.push(g.clone());
        self.last_list_group = Some(g.clone());
        self.last_list_group_numid = Some(numid);
        self.last_list_group_parent = Some(parent);
        g
    }
    fn close_list_before_table(&mut self) {
        let Some(prev) = self.prev_numid() else {
            return;
        };
        self.last_numid = Some(
            if !self.nested_lists.is_empty() && self.level_at_new_list.is_some() {
                self.nested_lists[0].outer_numid
            } else {
                prev
            },
        );
        self.nested_lists.clear();
        self.clear_list_group_cache();
        if let Some(l) = self.level_at_new_list.filter(|l| *l != 0) {
            self.parents.clear_from(l);
            self.level = l - 1;
            self.level_at_new_list = None;
        } else {
            self.parents.clear_from(0);
            self.level = 0;
        }
        self.update_history("Table", None, None, None);
    }

    // ------------------------------------------------------------ walking
    fn in_textbox(n: Node) -> bool {
        n.ancestors()
            .skip(1)
            .any(|a| matches!(local(a), "txbxContent" | "textbox"))
    }
    fn textbox_xpath(e: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
        desc(e)
            .filter(|x| {
                is(*x, W, "txbxContent") || (is(*x, W, "p") && anc_between(*x, e, VML, "textbox"))
            })
            .collect()
    }
    fn alt_textbox_xpath(e: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
        desc(e)
            .filter(|x| {
                is(*x, W, "p")
                    && (anc_between(*x, e, WPS, "txbx") || anc_between(*x, e, W10, "wrap") || {
                        let mut seen = false;
                        let mut hit = false;
                        for a in x.ancestors().skip(1) {
                            if a == e {
                                break;
                            }
                            if seen && is(a, VML, "textbox") {
                                hit = true;
                                break;
                            }
                            if is(a, W, "txbxContent") {
                                seen = true;
                            }
                        }
                        hit
                    })
            })
            .collect()
    }
    fn shape_text_xpath(e: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
        if find_desc(e, A, "bodyPr").is_some() {
            let root = e.document().root_element();
            root.descendants().filter(|x| is(*x, A, "t")).collect()
        } else {
            desc(e)
                .filter(|x| is(*x, A, "t") && anc_between(*x, e, A, "txBody"))
                .collect()
        }
    }
    fn has_textbox(e: Node<'a, 'i>) -> bool {
        !Self::textbox_xpath(e).is_empty()
            || desc(e).any(|x| {
                is(x, W, "p") && (anc_between(x, e, WPS, "txbx") || anc_between(x, e, W10, "wrap"))
            })
            || !Self::shape_text_xpath(e).is_empty()
    }
    fn has_blip(e: Node) -> bool {
        kids(e).any(|item| {
            find_desc(item, A, "blip").is_some() || find_desc(item, W, "drawing").is_some()
        })
    }
    fn has_paragraph_text(e: Node) -> bool {
        if find_desc(e, W, "t").is_some() {
            return true;
        }
        e.descendants().any(|n| {
            (is(n, W, "sym") || is(n, omml::NS, "oMath"))
                && n.ancestors().skip(1).find(|a| is(*a, W, "p")) == Some(e)
        })
    }
    fn select_alternate(e: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
        for choice in kids(e).filter(|c| is(*c, MC, "Choice")) {
            let req = choice.attribute("Requires").unwrap_or("");
            if req.split_whitespace().all(|p| {
                choice
                    .lookup_namespace_uri(Some(p))
                    .is_some_and(|u| SUPPORTED_NS.contains(&u))
            }) {
                return Some(choice);
            }
        }
        child(e, MC, "Fallback")
    }
    fn walk_linear(&mut self, body: Node<'a, 'i>) -> Result<Vec<Ref>> {
        let mut added = vec![];
        for element in kids(body).collect::<Vec<_>>() {
            let tag = local(element);
            if tag == "AlternateContent" {
                if let Some(b) = Self::select_alternate(element) {
                    added.extend(self.walk_linear(b)?);
                }
                continue;
            }
            let blips: Vec<Node> = desc(element)
                .filter(|x| is(*x, A, "blip") && !Self::in_textbox(*x))
                .collect();
            let drawings: Vec<Node> = desc(element)
                .filter(|x| is(*x, W, "drawing") && !Self::in_textbox(*x))
                .collect();
            let vml: Vec<Node> = desc(element)
                .filter(|x| is(*x, VML, "imagedata") && !Self::in_textbox(*x))
                .collect();
            if tag != "tbl" && tag != "sdt" && !self.processed.contains(&key(element)) {
                let mut raw = Self::textbox_xpath(element);
                if raw.is_empty() {
                    raw = Self::alt_textbox_xpath(element);
                    if raw.is_empty() {
                        let shape: Vec<Node> = Self::shape_text_xpath(element)
                            .into_iter()
                            .filter(|x| !self.processed.contains(&key(*x)))
                            .collect();
                        if !shape.is_empty() {
                            self.processed.insert(key(element));
                            for s in &shape {
                                self.processed.insert(key(*s));
                            }
                            let text = shape
                                .iter()
                                .map(|t| omml::elem_text(*t))
                                .filter(|t| !t.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ");
                            if !py_strip(&text).is_empty() {
                                let level = self.get_level();
                                let parent = self.parents.get(level - 1);
                                let layer = Some(self.content_layer);
                                let g = self.doc.group(
                                    parent.as_deref(),
                                    "section",
                                    "shape-text",
                                    layer,
                                );
                                added.push(g.clone());
                                self.doc.text(Some(&g), "text", &text, None, None, layer);
                            }
                        }
                    }
                }
                let tbs: Vec<Node> = raw
                    .into_iter()
                    .filter(|x| !self.processed.contains(&key(*x)))
                    .collect();
                if !tbs.is_empty() {
                    self.processed.insert(key(element));
                    for tb in &tbs {
                        self.processed.insert(key(*tb));
                        for p in desc(*tb).filter(|p| is(*p, W, "p")) {
                            self.processed.insert(key(p));
                        }
                    }
                    added.extend(self.handle_textbox_content(&tbs)?);
                }
            }
            if tag == "tbl" {
                let n_texts = self.doc.texts.len();
                let _ = n_texts;
                if let Ok(t) = self.handle_tables(element) {
                    added.extend(t);
                }
            } else if tag == "sdt" {
                if let Some(c) = child(element, W, "sdtContent") {
                    added.extend(self.walk_linear(c)?);
                }
            } else if !blips.is_empty() {
                added.extend(self.handle_pictures(&blips, "blip"));
                if tag == "p" && Self::has_paragraph_text(element) {
                    added.extend(self.handle_text_elements(element, false)?);
                }
            } else if !vml.is_empty() {
                added.extend(self.handle_pictures(&vml, "vml"));
                if tag == "p" && Self::has_paragraph_text(element) {
                    added.extend(self.handle_text_elements(element, false)?);
                }
            } else if !drawings.is_empty() {
                // Other DrawingML (shapes, SmartArt) needs LibreOffice, and
                // Docling adds nothing for it without a converter.
                let charts: Vec<Node> = drawings
                    .iter()
                    .copied()
                    .filter(|d| find_desc(*d, C, "chart").is_some())
                    .collect();
                for c in charts {
                    added.push(self.handle_chart(c));
                }
                if tag == "p" && Self::has_paragraph_text(element) {
                    added.extend(self.handle_text_elements(element, true)?);
                }
            } else if tag == "p" {
                added.extend(self.handle_text_elements(element, false)?);
            }
        }
        Ok(added)
    }
    fn handle_textbox_content(&mut self, tbs: &[Node<'a, 'i>]) -> Result<Vec<Ref>> {
        let mut elem_ref = vec![];
        let level = self.get_level();
        let parent = self.parents.get(level - 1);
        let g = self.doc.group(
            parent.as_deref(),
            "section",
            "textbox",
            Some(self.content_layer),
        );
        elem_ref.push(g.clone());
        let original = self.parents.get(level);
        self.parents.set(level, Some(g));
        // _collect_textbox_paragraphs
        let mut seen = HashSet::new();
        let mut containers: Vec<Container> = vec![];
        let push = |containers: &mut Vec<Container<'a, 'i>>, c: (usize, usize), p: Node<'a, 'i>| {
            let pos = p
                .parent()
                .map(|par| {
                    kids(par)
                        .filter(|x| local(*x) == "p")
                        .position(|x| x == p)
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            match containers.iter_mut().find(|e| e.0 == c) {
                Some(e) => e.1.push((p, pos)),
                None => containers.push((c, vec![(p, pos)])),
            }
        };
        for e in tbs {
            if !seen.insert(key(*e)) {
                continue;
            }
            if local(*e) == "p" {
                if in_fallback_with_choice_txbx(*e) {
                    continue;
                }
                let c = e
                    .ancestors()
                    .skip(1)
                    .find(|a| {
                        let t = clark(*a);
                        t.contains("textbox") || t.contains("shape") || t.contains("txbx")
                    })
                    .map_or((0, 0), key);
                push(&mut containers, c, *e);
            } else {
                if local(*e) == "txbxContent" && in_fallback_with_choice_txbx(*e) {
                    continue;
                }
                let c = key(*e);
                if !containers.iter().any(|x| x.0 == c) {
                    containers.push((c, vec![]));
                }
                for p in desc(*e).filter(|p| is(*p, W, "p")) {
                    if seen.insert(key(p)) {
                        push(&mut containers, c, p);
                    }
                }
            }
        }
        let mut all = vec![];
        for (_, mut ps) in containers {
            ps.sort_by_key(|x| x.1);
            all.extend(ps);
        }
        for (p, _) in all {
            elem_ref.extend(self.handle_text_elements(p, false)?);
            let blips: Vec<Node> = desc(p).filter(|x| is(*x, A, "blip")).collect();
            let vml: Vec<Node> = desc(p).filter(|x| is(*x, VML, "imagedata")).collect();
            if !blips.is_empty() {
                elem_ref.extend(self.handle_pictures(&blips, "blip"));
            } else if !vml.is_empty() {
                elem_ref.extend(self.handle_pictures(&vml, "vml"));
            } else if find_desc(p, W, "drawing").is_some() {
                self.handle_drawingml();
            }
        }
        self.parents.set(level, original);
        Ok(elem_ref)
    }

    // ------------------------------------------------------------ numbering
    fn numbering_level(
        &self,
        numid: i64,
        ilvl: i64,
    ) -> Option<(Node<'a, 'i>, Option<Node<'a, 'i>>)> {
        let root = self.numbering?;
        let ns = numid.to_string();
        let il = ilvl.to_string();
        let mut num = desc(root).find(|n| is(*n, W, "num") && wattr(*n, "numId") == Some(&ns))?;
        let mut start_override = None;
        if let Some(o) =
            kids(num).find(|o| is(*o, W, "lvlOverride") && wattr(*o, "ilvl") == Some(&il))
        {
            start_override = child(o, W, "startOverride");
            if let Some(l) = child(o, W, "lvl") {
                return Some((l, start_override));
            }
        }
        let mut visited = HashSet::new();
        for _ in 0..MAX_STYLE_DEPTH {
            let aid = child(num, W, "abstractNumId").and_then(wval)?;
            if !visited.insert(aid.to_owned()) {
                return None;
            }
            let abs = desc(root)
                .find(|n| is(*n, W, "abstractNum") && wattr(*n, "abstractNumId") == Some(aid))?;
            if let Some(l) = kids(abs).find(|l| is(*l, W, "lvl") && wattr(*l, "ilvl") == Some(&il))
            {
                return Some((l, start_override));
            }
            let link = child(abs, W, "numStyleLink")
                .and_then(wval)
                .filter(|s| !s.is_empty())?;
            let styles = self.styles?;
            let st =
                desc(styles).find(|s| is(*s, W, "style") && wattr(*s, "styleId") == Some(link))?;
            let linked = child(st, W, "pPr")
                .and_then(|p| child(p, W, "numPr"))
                .and_then(|p| child(p, W, "numId"))
                .and_then(wval)
                .filter(|s| !s.is_empty())?;
            num = desc(root).find(|n| is(*n, W, "num") && wattr(*n, "numId") == Some(linked))?;
        }
        None
    }
    fn level_element(&self, numid: i64, ilvl: i64) -> Option<Node<'a, 'i>> {
        self.numbering_level(numid, ilvl).map(|l| l.0)
    }
    fn level_num_fmt(&self, numid: i64, ilvl: i64) -> Option<&'a str> {
        find_desc(self.level_element(numid, ilvl)?, W, "numFmt").and_then(wval)
    }
    fn level_text(&self, numid: i64, ilvl: i64, direct: bool) -> Option<&'a str> {
        let l = self.level_element(numid, ilvl)?;
        let lt = if direct {
            child(l, W, "lvlText")
        } else {
            find_desc(l, W, "lvlText")
        };
        lt.and_then(wval)
    }
    fn start_value(&self, numid: i64, ilvl: i64) -> i64 {
        if let Some((lvl, so)) = self.numbering_level(numid, ilvl) {
            if let Some(so) = so
                && let Some(v) = wval(so).and_then(py_int)
                && (0..=MAX_START_OVERRIDE).contains(&v)
            {
                return v;
            }
            if let Some(s) = find_desc(lvl, W, "start")
                && let Some(v) = wval(s)
            {
                return py_int(v).unwrap_or(1);
            }
        }
        1
    }
    fn list_counter(&mut self, numid: i64, ilvl: i64) -> i64 {
        let k = (numid, ilvl);
        if !self.list_counters.contains_key(&k) {
            let s = self.start_value(numid, ilvl);
            self.list_counters.insert(k, s - 1);
        }
        *self.list_counters.get_mut(&k).unwrap() += 1;
        for (kk, v) in self.list_counters.iter_mut() {
            if kk.0 == numid && kk.1 > ilvl {
                *v = 0;
            }
        }
        self.list_counters[&k]
    }
    fn build_enum_marker(&self, numid: i64, ilvl: i64) -> String {
        let lvl = self.level_element(numid, ilvl);
        let lvl_text = lvl.and_then(|l| find_desc(l, W, "lvlText")).and_then(wval);
        let num_fmt = lvl.and_then(|l| find_desc(l, W, "numFmt")).and_then(wval);
        if let Some(lt) = lvl_text {
            let spans = any_placeholders(lt);
            if !spans.is_empty() {
                let stripped = replace_spans(lt, &spans, |_| String::new());
                let stripped = strip_chars(&stripped, " .)(:[]");
                if !stripped.is_empty() || non_decimal(num_fmt) {
                    let mut fmts: HashMap<i64, Option<&str>> = HashMap::new();
                    for (_, _, n) in &spans {
                        let idx = n - 1;
                        fmts.entry(idx).or_insert_with(|| {
                            if idx == ilvl {
                                num_fmt
                            } else {
                                self.level_num_fmt(numid, idx)
                            }
                        });
                    }
                    return replace_spans(lt, &spans, |n| {
                        let idx = n - 1;
                        let c = self
                            .list_counters
                            .get(&(numid, idx))
                            .copied()
                            .unwrap_or_else(|| self.start_value(numid, idx));
                        format_enum_counter(c, fmts.get(&idx).copied().flatten())
                    });
                }
            }
        }
        let mut parts = vec![];
        for l in 0..=ilvl {
            let c = self
                .list_counters
                .get(&(numid, l))
                .copied()
                .unwrap_or_else(|| self.start_value(numid, l));
            parts.push(format_enum_counter(c, self.level_num_fmt(numid, l)));
        }
        parts.join(".") + "."
    }
    fn set_heading_counter(&mut self, numid: i64, ilvl: i64, counter: i64) {
        self.heading_counters
            .retain(|k, _| k.0 != numid || k.1 < ilvl);
        self.heading_counters.insert((numid, ilvl), counter);
    }
    fn build_heading_marker(&self, numid: i64, ilvl: i64) -> Option<String> {
        let lvl = self.level_element(numid, ilvl)?;
        let lt = child(lvl, W, "lvlText").and_then(wval).unwrap_or("");
        let spans = level_placeholders(lt);
        let referenced: Vec<i64> = spans.iter().map(|s| s.2 - 1).collect();
        let mut fmts: HashMap<i64, Option<&str>> = HashMap::new();
        for r in &referenced {
            fmts.entry(*r)
                .or_insert_with(|| self.level_num_fmt(numid, *r));
        }
        let only_sep =
            strip_chars(&replace_spans(lt, &spans, |_| String::new()), " .)(:[]").is_empty();
        let in_order = referenced == (0..=ilvl).collect::<Vec<_>>();
        let all_decimal = !fmts.values().any(|f| non_decimal(*f));
        if only_sep && in_order && all_decimal {
            return None;
        }
        let s = replace_spans(lt, &spans, |n| {
            let l = n - 1;
            let f = fmts.get(&l).copied().flatten();
            if matches!(f, Some("none" | "bullet")) {
                return String::new();
            }
            let c = self
                .heading_counters
                .get(&(numid, l))
                .copied()
                .unwrap_or_else(|| self.start_value(numid, l));
            format_enum_counter(c, f)
        });
        Some(py_strip(&s).to_owned())
    }
    fn caption_numbering_marker(
        &mut self,
        numid: i64,
        ilvl: i64,
        style_id: &str,
    ) -> Option<String> {
        if matches!(style_id, "Title" | "Heading" | "Code") {
            return None;
        }
        let low = style_id.to_lowercase();
        if low.starts_with("list") || low.starts_with("normal") {
            return None;
        }
        let lt = self
            .level_text(numid, ilvl, true)
            .filter(|s| !s.is_empty())?;
        let spans = any_placeholders(lt);
        let prefix = replace_spans(lt, &spans, |_| String::new());
        if !(spans.iter().any(|s| s.2 - 1 < ilvl) && prefix.chars().any(char::is_alphabetic)) {
            return None;
        }
        self.list_counter(numid, ilvl);
        Some(self.build_enum_marker(numid, ilvl))
    }
    fn numid_and_ilvl(&self, p: Node) -> (Option<i64>, Option<i64>) {
        if let Some(num_pr) = child(p, W, "pPr").and_then(|x| child(x, W, "numPr")) {
            let n = child(num_pr, W, "numId").and_then(wval);
            let l = child(num_pr, W, "ilvl").and_then(wval);
            return (n.and_then(py_int), l.and_then(py_int));
        }
        let mut numid: Option<&str> = None;
        let mut ilvl: Option<&str> = None;
        for s in self.chain(self.par_style(p)) {
            if let Some(np) = find_desc(s, W, "numPr") {
                if numid.is_none() {
                    numid = child(np, W, "numId").and_then(wval);
                }
                if ilvl.is_none() {
                    ilvl = child(np, W, "ilvl").and_then(wval);
                }
            }
            if numid.is_some() && ilvl.is_some() {
                break;
            }
        }
        match numid {
            Some(n) => (py_int(n), Some(ilvl.unwrap_or("0")).and_then(py_int)),
            None => (None, None),
        }
    }
    fn visible_numbering(&self, numid: i64, ilvl: i64) -> bool {
        self.level_num_fmt(numid, ilvl)
            .is_some_and(|f| VISIBLE_FORMATS.contains(&f))
    }
    fn list_left_indent(&self, p: Node, numid: i64, ilvl: i64) -> i64 {
        let left = |e: Option<Node>| -> Option<i64> {
            let ind = child(child(e?, W, "pPr")?, W, "ind")?;
            for a in ["left", "start"] {
                if let Some(v) = wattr(ind, a).and_then(py_int) {
                    return Some(v);
                }
            }
            None
        };
        left(Some(p))
            .or_else(|| left(self.level_element(numid, ilvl)))
            .or_else(|| {
                self.chain(self.par_style(p))
                    .into_iter()
                    .find_map(|s| left(Some(s)))
            })
            .unwrap_or(0)
    }

    // ------------------------------------------------------------ classification
    fn label_and_level(&self, p: Node) -> (String, Option<i64>) {
        let Some(style) = self.par_style(p) else {
            return ("Normal".into(), None);
        };
        let label = Self::style_id(style).unwrap_or("").to_owned();
        let name = Self::style_name(style).unwrap_or_default();
        let base = child(style, W, "basedOn")
            .and_then(wval)
            .and_then(|id| self.style_by_id(id))
            .filter(|b| {
                Self::style_type(*b) == Some("paragraph") || Self::style_type(*b) == Some("table")
            });
        let base_label = base.and_then(Self::style_id).map(str::to_owned);
        let base_name = base.and_then(Self::style_name);
        if label.is_empty() {
            return ("Normal".into(), None);
        }
        if label.contains(':') {
            let parts: Vec<&str> = label.split(':').collect();
            if parts.len() == 2 {
                return (parts[0].to_owned(), py_int(parts[1]));
            }
        }
        let has = |s: &str| s.to_lowercase().contains("heading");
        let is_heading = has(&label)
            || has(&name)
            || base_label.as_deref().is_some_and(has)
            || base_name.as_deref().is_some_and(has);
        let outline = |e: Node, deep: bool| -> Option<i64> {
            let o = if deep {
                find_desc(e, W, "outlineLvl")
            } else {
                child(e, W, "pPr").and_then(|x| child(x, W, "outlineLvl"))
            }?;
            wval(o).and_then(py_int).map(|v| v + 1)
        };
        let mut level = outline(p, false);
        if level.is_none() {
            level = outline(style, true);
        }
        let level = level.filter(|l| (1..=9).contains(l));
        if is_heading {
            if level.is_some() {
                return ("Heading".into(), level);
            }
            for s in [
                Some(label.clone()),
                Some(name.clone()),
                base_label.clone(),
                base_name.clone(),
            ]
            .into_iter()
            .flatten()
            {
                if has(s.as_str()) {
                    return heading_and_level(s.as_str());
                }
            }
        }
        if self.is_code_style(Some(style)) || self.is_code_by_font(p, Some(style)) {
            return ("Code".into(), None);
        }
        let title = |s: &str| s.to_lowercase().contains("title");
        if level.is_some()
            && !(title(&label)
                || title(&name)
                || base_label.as_deref().is_some_and(title)
                || base_name.as_deref().is_some_and(title))
        {
            return ("Heading".into(), level);
        }
        (label, None)
    }
    fn is_code_style(&self, style: Option<Node<'a, 'i>>) -> bool {
        self.chain(style).into_iter().any(|s| {
            let name = Self::style_name(s).unwrap_or_default();
            let name = py_strip(&name).to_lowercase();
            let id = py_strip(Self::style_id(s).unwrap_or("")).to_lowercase();
            matches!(
                name.as_str(),
                "source code"
                    | "code"
                    | "code block"
                    | "code listing"
                    | "html preformatted"
                    | "preformatted text"
                    | "preformatted"
                    | "verbatim"
            ) || matches!(
                id.as_str(),
                "sourcecode"
                    | "source_code"
                    | "code"
                    | "codeblock"
                    | "codelisting"
                    | "htmlpreformatted"
                    | "preformattedtext"
                    | "preformatted"
                    | "verbatim"
            )
        })
    }
    fn is_code_by_font(&self, p: Node, style: Option<Node<'a, 'i>>) -> bool {
        if self.content_layer == "furniture" {
            return false;
        }
        let lowered = style
            .and_then(Self::style_name)
            .unwrap_or_default()
            .to_lowercase();
        if ["caption", "figure", "table", "label"]
            .iter()
            .any(|k| lowered.contains(k))
        {
            return false;
        }
        let raw = Self::pd_par_text(p);
        let stripped = py_strip(&raw);
        if stripped.is_empty() || FIGURE_RE.is_match(stripped).unwrap_or(false) {
            return false;
        }
        let strong = stripped.chars().any(|c| "{}=<>".contains(c));
        let has_code = strong
            || CALL_RE.is_match(stripped).unwrap_or(false)
            || DEF_RE.is_match(stripped).unwrap_or(false)
            || crate::dochtml::code_language::detect(stripped, None) != "unknown";
        let continuation = self.prev_sibling_is_code && raw.chars().next().is_some_and(py_space);
        if !has_code && !continuation {
            return false;
        }
        let (numid, ilvl) = self.numid_and_ilvl(p);
        if numid.is_some_and(|n| n != 0) && ilvl.is_some() {
            return false;
        }
        let style_font = {
            let mut f = String::new();
            for s in self.chain(style) {
                if self.default_par_style == Some(s) {
                    break;
                }
                if let Some(n) = Self::font_name(s).filter(|n| !n.is_empty()) {
                    f = py_strip(n).to_lowercase();
                    break;
                }
            }
            f
        };
        let (mut mono, mut total) = (0, 0);
        for r in p.descendants().filter(|r| is(*r, W, "r")) {
            let t = Self::pd_run_text(r);
            let n = py_strip(&t).chars().count();
            if n == 0 {
                continue;
            }
            total += n;
            let f = Self::font_name(r)
                .map(|f| py_strip(f).to_lowercase())
                .unwrap_or_default();
            let f = if f.is_empty() { style_font.clone() } else { f };
            if MONOSPACE.contains(&f.as_str()) {
                mono += n;
            }
        }
        if total == 0 || (mono as f64) / (total as f64) < 0.9 {
            return false;
        }
        !p.ancestors().skip(1).any(|a| is(a, W, "tc"))
    }

    // ------------------------------------------------------------ equations
    fn hidden_runs(&self, e: Node) -> HashSet<(usize, usize)> {
        let mut out = HashSet::new();
        if !self.uses_hidden || find_desc(e, omml::NS, "oMath").is_none() {
            return out;
        }
        for p in e.descendants().filter(|p| is(*p, W, "p")) {
            let chain = self.chain(self.par_style(p));
            for r in p.descendants().filter(|r| is(*r, W, "r")) {
                if self.is_hidden_run(r, &chain) {
                    out.insert(key(r));
                }
            }
        }
        out
    }
    fn handle_equations_in_text(&self, e: Node, text: &str) -> (String, Vec<String>) {
        let mut only_texts = String::new();
        let mut eqs = vec![];
        let mut all: Vec<String> = vec![];
        let hidden = self.hidden_runs(e);
        let is_omath = |n: Node| {
            let t = clark(n);
            n.is_element() && t.contains("oMath") && !t.contains("oMathPara")
        };
        let direct: Vec<Node> = kids(e).filter(|c| is_omath(*c)).collect();
        if !direct.is_empty() {
            for c in kids(e) {
                if is_omath(c) {
                    let l = py_strip(&omml::to_latex(c)).to_owned();
                    if !l.is_empty() {
                        let s = format!("<eq>{l}</eq>");
                        eqs.push(s.clone());
                        all.push(s);
                    }
                } else {
                    for r in c.descendants().filter(|r| is(*r, W, "r")) {
                        if !hidden.contains(&key(r)) {
                            let t = Self::run_text(r);
                            only_texts += &t;
                            all.push(t);
                        }
                    }
                }
            }
        } else {
            for n in e.descendants().filter(Node::is_element) {
                if is(n, W, "r") && !hidden.contains(&key(n)) {
                    let t = Self::run_text(n);
                    only_texts += &t;
                    all.push(t);
                } else if is_omath(n) {
                    let l = py_strip(&omml::to_latex(n)).to_owned();
                    if !l.is_empty() {
                        let s = format!("<eq>{l}</eq>");
                        eqs.push(s.clone());
                        all.push(s);
                    }
                }
            }
        }
        if eqs.is_empty() {
            return (text.to_owned(), vec![]);
        }
        let squash = |s: &str| {
            s.chars()
                .filter(|c| !c.is_whitespace() && !py_space(*c))
                .collect::<String>()
        };
        if squash(&only_texts) != squash(text) {
            return (text.to_owned(), vec![]);
        }
        (all.concat(), eqs)
    }

    // ------------------------------------------------------------ paragraphs
    fn last_child(&self, parent: Option<&str>) -> Option<Ref> {
        self.doc.children(parent).last().cloned()
    }
    fn handle_text_elements(&mut self, e: Node<'a, 'i>, skip_empty: bool) -> Result<Vec<Ref>> {
        if self.content_layer != "invisible" && self.is_hidden_paragraph(e) {
            self.layer_around_hidden = Some(self.content_layer);
            self.content_layer = "invisible";
            let r = self.handle_text_elements(e, skip_empty);
            self.content_layer = self.layer_around_hidden.take().unwrap();
            return r;
        }
        let mut elems = self.paragraph_elements(e);
        let (text, equations) = self.handle_equations_in_text(e, &self.paragraph_text(e));
        let raw_text = text.clone();
        let text = py_strip(&text).to_owned();
        let checkbox = self.checkbox_label(e);
        let lvl = self.get_level();
        self.prev_sibling_is_code = self
            .last_child(self.parents.get(lvl - 1).as_deref())
            .is_some_and(|r| r.starts_with("#/texts/") && self.doc.label(&r) == "code");
        let (style_id, p_level) = self.label_and_level(e);
        let mut elem_ref = vec![];
        if text.is_empty() && style_id.contains("Heading") {
            return Ok(elem_ref);
        }
        let (mut numid, mut ilvl) = self.numid_and_ilvl(e);
        if numid == Some(0) {
            numid = None;
        }
        if let (Some(n), Some(l)) = (numid, ilvl)
            && let Some(marker) = self.caption_numbering_marker(n, l, &style_id)
            && !marker.is_empty()
        {
            if let Some(seg) = elems.iter_mut().find(|s| !py_strip(&s.0).is_empty()) {
                seg.0 = format!("{marker} {}", seg.0);
            }
            numid = None;
            ilvl = None;
        }
        let layer = self.content_layer;
        if let (Some(n), Some(l)) = (numid, ilvl)
            && !matches!(style_id.as_str(), "Title" | "Heading" | "Code")
        {
            let numbered = self.visible_numbering(n, l);
            let indent = self.list_left_indent(e, n, l);
            let li = if !equations.is_empty() {
                self.add_list_item_with_equations(n, l, indent, &text, &equations, numbered)
            } else {
                self.add_list_item(n, l, indent, &elems, numbered)
            };
            elem_ref.extend(li);
            self.update_history(&style_id, p_level, numid, ilvl);
            return Ok(elem_ref);
        } else if self.prev_numid().is_some()
            && !matches!(style_id.as_str(), "Title" | "Heading")
            && (numid.is_none() || style_id == "Code")
        {
            self.last_numid = if !self.nested_lists.is_empty() && self.level_at_new_list.is_some() {
                Some(self.nested_lists[0].outer_numid)
            } else {
                self.prev_numid()
            };
            self.nested_lists.clear();
            if !py_strip(&text).is_empty() {
                self.clear_list_group_cache();
            } else if let Some(l) = self.level_at_new_list.filter(|l| *l != 0)
                && self.parents.has(l)
            {
                let item = self.parents.get(l);
                if self.doc.is_list(item.as_deref()) {
                    self.last_list_group = item;
                    self.last_list_group_numid = self.last_numid;
                    self.last_list_group_parent = Some(self.parents.get(l - 1));
                }
            }
            if let Some(l) = self.level_at_new_list.filter(|l| *l != 0) {
                self.parents.clear_from(l);
                self.level = l - 1;
                self.level_at_new_list = None;
            } else {
                self.parents.clear_from(0);
                self.level = 0;
            }
        }
        if style_id == "Title" {
            self.parents.clear_from(0);
            self.level_at_new_list = None;
            let t = self.doc.text(None, "title", &text, None, None, Some(layer));
            self.parents.set(0, Some(t.clone()));
            elem_ref.push(t);
        } else if style_id.contains("Heading") {
            self.level_at_new_list = None;
            let numbered = {
                let (n, l) = self.numid_and_ilvl(e);
                n.is_some_and(|n| self.visible_numbering(n, l.unwrap_or(0)))
            };
            elem_ref.extend(self.add_heading(p_level, &text, numbered, numid, ilvl));
        } else if !equations.is_empty() {
            if py_strip(&self.paragraph_text(e)).is_empty() && !text.is_empty() {
                let level = self.get_level();
                let parent = self.parents.get(level - 1);
                if equations.len() > 1 {
                    for eq in &equations {
                        let t = py_strip(&eq.replace("<eq>", "").replace("</eq>", "")).to_owned();
                        if !t.is_empty() {
                            elem_ref.push(self.doc.text(
                                parent.as_deref(),
                                "formula",
                                &t,
                                None,
                                None,
                                Some(layer),
                            ));
                        }
                    }
                } else {
                    let t = text.replace("<eq>", "").replace("</eq>", "");
                    elem_ref.push(self.doc.text(
                        parent.as_deref(),
                        "formula",
                        &t,
                        None,
                        None,
                        Some(layer),
                    ));
                }
            } else {
                let level = self.get_level();
                let parent = self.parents.get(level - 1);
                let g = self
                    .doc
                    .group(parent.as_deref(), "inline", "group", Some(layer));
                elem_ref.push(g.clone());
                let refs = self.add_inline_equations(&g, &text, &equations);
                elem_ref.extend(refs);
            }
        } else if style_id == "Code" && checkbox.is_none() {
            let level = self.get_level();
            let parent = self.parents.get(level - 1);
            let code_text = rstrip(&raw_text).to_owned();
            let last = self.last_child(parent.as_deref());
            let target = if self.force_new_code_block {
                None
            } else {
                last
            };
            if let Some(t) = target.filter(|t| {
                t.starts_with("#/texts/")
                    && self.doc.label(t) == "code"
                    && self.doc.get(t)["content_layer"] == json!(layer)
                    && *t == format!("#/texts/{}", self.doc.texts.len() - 1)
            }) {
                if !code_text.is_empty() {
                    let joiner = "\n".repeat(self.pending_code_blank_lines + 1);
                    let item = self.doc.node(&t);
                    let nt = format!("{}{joiner}{code_text}", item["text"].as_str().unwrap_or(""));
                    let no = format!("{}{joiner}{code_text}", item["orig"].as_str().unwrap_or(""));
                    item["text"] = json!(nt);
                    item["orig"] = json!(no);
                    self.pending_code_blank_lines = 0;
                    if item["code_language"] == json!("unknown") {
                        item["code_language"] =
                            json!(crate::dochtml::code_language::detect(&nt, None));
                    }
                } else {
                    self.pending_code_blank_lines += 1;
                }
                elem_ref.push(t);
                self.force_new_code_block = false;
            } else if !text.is_empty() {
                self.pending_code_blank_lines = 0;
                let r = self.doc.text(
                    parent.as_deref(),
                    "code",
                    &code_text,
                    None,
                    None,
                    Some(layer),
                );
                self.doc.node(&r)["code_language"] =
                    json!(crate::dochtml::code_language::detect(&code_text, None));
                elem_ref.push(r);
                self.force_new_code_block = false;
            }
        } else {
            if !text.is_empty() {
                self.clear_list_group_cache();
            }
            elem_ref.extend(self.add_body_text_items(elems, checkbox, skip_empty));
        }
        self.update_history(&style_id, p_level, numid, ilvl);
        Ok(elem_ref)
    }
    fn checkbox_label(&self, e: Node) -> Option<&'static str> {
        let cb = find_desc(e, W14, "checkbox")?;
        let checked =
            find_desc(cb, W14, "checked").and_then(|c| c.attribute((W14, "val"))) == Some("1");
        Some(if checked {
            "checkbox_selected"
        } else {
            "checkbox_unselected"
        })
    }
    fn add_body_text_items(
        &mut self,
        mut elems: Vec<Seg>,
        checkbox: Option<&str>,
        skip_empty: bool,
    ) -> Vec<Ref> {
        if checkbox.is_some() && !elems.is_empty() {
            let (text, f, link) = elems[0].clone();
            let mut t = lstrip(&text);
            for s in ["☐", "☑", "☒", "□", "■", "▪", "▫"] {
                if let Some(r) = t.strip_prefix(s) {
                    t = lstrip(r);
                    break;
                }
            }
            let mut v = vec![(t.to_owned(), f.clone(), link.clone())];
            v.extend(elems[1..].iter().cloned());
            elems = trim_run_edges(v);
            if elems.is_empty() {
                elems = vec![(String::new(), f, link)];
            }
        }
        if skip_empty && !elems.iter().any(|s| !py_strip(&s.0).is_empty()) {
            return vec![];
        }
        let level = self.get_level();
        let layer = Some(self.content_layer);
        let mut parent = self.parents.get(level - 1);
        if elems.len() > 1 {
            parent = Some(self.doc.group(parent.as_deref(), "inline", "group", layer));
        }
        let mut out = vec![];
        for (text, f, link) in elems {
            out.push(self.doc.text(
                parent.as_deref(),
                checkbox.unwrap_or("text"),
                &text,
                f.as_ref(),
                link.as_deref(),
                layer,
            ));
        }
        out
    }
    fn add_heading(
        &mut self,
        curr_level: Option<i64>,
        text: &str,
        numbered: bool,
        numid: Option<i64>,
        ilvl: Option<i64>,
    ) -> Vec<Ref> {
        let mut elem_ref = vec![];
        let level = self.get_level();
        let (current_level, parent_level, add_level);
        if let Some(cl) = curr_level {
            if cl > level {
                for i in level..cl {
                    let p = self.parents.get(i - 1);
                    let g = self
                        .doc
                        .group(p.as_deref(), "section", &format!("header-{i}"), None);
                    elem_ref.push(g.clone());
                    self.parents.set(i, Some(g));
                }
            } else if cl < level {
                self.parents.clear_from(cl);
            }
            let cl = cl.clamp(1, MAX_HEADING_LEVEL);
            current_level = cl;
            parent_level = cl - 1;
            add_level = cl;
        } else {
            current_level = self.level;
            parent_level = self.level - 1;
            add_level = 1;
        }
        let mut text = text.to_owned();
        if numbered {
            let unnumbered = text.clone();
            *self.numbered_headers.entry(add_level).or_insert(0) += 1;
            text = format!("{} {text}", self.numbered_headers[&add_level]);
            let mut next = add_level + 1;
            while self.numbered_headers.contains_key(&next) {
                self.numbered_headers.insert(next, 0);
                next += 1;
            }
            let mut prev = add_level - 1;
            while let Some(v) = self.numbered_headers.get_mut(&prev) {
                if *v == 0 {
                    *v += 1;
                }
                text = format!("{}.{text}", *v);
                prev -= 1;
            }
            if let Some(n) = numid {
                let hl = ilvl.unwrap_or(0);
                self.list_counters
                    .insert((n, hl), self.numbered_headers[&add_level]);
                let keys: Vec<(i64, i64)> = self.list_counters.keys().copied().collect();
                for (cn, cl) in keys {
                    if cn != n || cl <= hl {
                        continue;
                    }
                    if let Some(lt) = self.level_text(cn, cl, true) {
                        let pat = format!("%{}", hl + 1);
                        let hit = lt.match_indices(&pat).any(|(i, _)| {
                            !lt[i + pat.len()..].starts_with(|c: char| c.is_ascii_digit())
                        });
                        if hit {
                            self.list_counters.insert((cn, cl), 0);
                        }
                    }
                }
                self.started_numids.insert(n);
                let c = self.numbered_headers[&add_level];
                self.set_heading_counter(n, hl, c);
                if let Some(m) = self.build_heading_marker(n, hl) {
                    text = py_strip(&format!("{m} {unnumbered}")).to_owned();
                }
            }
        }
        let p = self.parents.get(parent_level);
        let hd = self.doc.text(
            p.as_deref(),
            "section_header",
            &text,
            None,
            None,
            Some(self.content_layer),
        );
        self.doc.node(&hd)["level"] = json!(add_level);
        self.parents.set(current_level, Some(hd.clone()));
        elem_ref.push(hd);
        elem_ref
    }
    fn add_inline_equations(&mut self, parent: &str, text: &str, equations: &[String]) -> Vec<Ref> {
        let mut runs: Vec<(&str, String)> = vec![];
        let mut tmp = text.to_owned();
        for eq in equations {
            if tmp.is_empty() {
                break;
            }
            let sep = py_strip(eq);
            let (pre, rest) = match tmp.split_once(sep) {
                Some((a, b)) => (a.to_owned(), b.to_owned()),
                None => (tmp.clone(), String::new()),
            };
            tmp = rest;
            if !pre.is_empty() {
                runs.push(("text", pre));
            }
            runs.push(("formula", eq.replace("<eq>", "").replace("</eq>", "")));
        }
        if !tmp.is_empty() {
            runs.push(("text", tmp));
        }
        if let Some(f) = runs.first_mut().filter(|r| r.0 == "text") {
            f.1 = lstrip(&f.1).to_owned();
        }
        if let Some(l) = runs.last_mut().filter(|r| r.0 == "text") {
            l.1 = rstrip(&l.1).to_owned();
        }
        let mut out = vec![];
        for (label, t) in runs {
            if label == "text" && t.is_empty() {
                continue;
            }
            out.push(self.doc.text(
                Some(parent),
                label,
                &t,
                None,
                None,
                Some(self.content_layer),
            ));
        }
        out
    }
    fn slot_for(&self, ilvl: i64) -> i64 {
        if let Some(n) = self.nested_lists.last() {
            return n.slot + (ilvl - n.start_ilevel).max(0);
        }
        self.level_at_new_list.unwrap_or(0) + (ilvl - self.level_start_ilevel).max(0)
    }
    fn manage_list_structure(
        &mut self,
        numid: i64,
        ilvl: i64,
        left_indent: i64,
    ) -> (Vec<Ref>, i64) {
        let mut elem_ref = vec![];
        let mut level = self.get_level();
        let mut prev_numid = self.prev_numid();
        let mut prev_indent = self.prev_indent();
        if prev_numid.is_some()
            && prev_numid != Some(numid)
            && self.level_at_new_list.is_some()
            && self.doc.is_list(self.parents.get(level - 1).as_deref())
        {
            let mut closed = None;
            while let Some(n) = self.nested_lists.last()
                && left_indent <= n.outer_left_indent
            {
                closed = self.nested_lists.pop();
            }
            if let Some(c) = closed {
                for k in self.parents.keys() {
                    if k >= c.slot {
                        self.parents.set(k, None);
                    }
                }
                level = self.get_level();
                prev_numid = Some(c.outer_numid);
                prev_indent = c.outer_ilevel;
            } else if left_indent > self.last_list_left_indent {
                self.nested_lists.push(NestedList {
                    slot: level,
                    start_ilevel: ilvl,
                    outer_numid: prev_numid.unwrap(),
                    outer_ilevel: prev_indent,
                    outer_left_indent: self.last_list_left_indent,
                });
            }
        }
        let use_level;
        let parent_is_list = |s: &Self, l: i64| s.doc.is_list(s.parents.get(l).as_deref());
        if prev_numid.is_none() || (prev_numid == Some(numid) && self.level_at_new_list.is_none()) {
            self.level_at_new_list = Some(level);
            self.level_start_ilevel = ilvl;
            self.nested_lists.clear();
            if self.started_numids.insert(numid) {
                for (k, v) in self.list_counters.iter_mut() {
                    if k.0 == numid {
                        *v = 0;
                    }
                }
            }
            let parent = self.sub_list_parent(self.parents.get(level - 1));
            let g = self.get_or_create_list_group(numid, parent, &mut elem_ref);
            self.parents.set(level, Some(g));
            use_level = level;
            self.last_numid = Some(numid);
        } else if prev_numid == Some(numid)
            && self.level_at_new_list.is_some()
            && prev_indent.is_some_and(|p| p < ilvl)
        {
            let from = self.slot_for(prev_indent.unwrap()) + 1;
            let to = self.slot_for(ilvl) + 1;
            let layer = self.layer_around_hidden.unwrap_or(self.content_layer);
            for i in from..to {
                let parent = self.sub_list_parent(self.parents.get(i - 1));
                let g = self
                    .doc
                    .group(parent.as_deref(), "list", "list", Some(layer));
                self.parents.set(i, Some(g.clone()));
                elem_ref.push(g);
            }
            use_level = self.slot_for(ilvl);
        } else if prev_numid == Some(numid)
            && self.level_at_new_list.is_some()
            && prev_indent.is_some_and(|p| ilvl < p)
        {
            let s = self.slot_for(ilvl);
            for k in self.parents.keys() {
                if k > s {
                    self.parents.set(k, None);
                }
            }
            use_level = s;
        } else if prev_numid == Some(numid) && parent_is_list(self, level - 1) {
            use_level = level - 1;
        } else if prev_numid != Some(numid) || !parent_is_list(self, level - 1) {
            if self.level_at_new_list.is_some() {
                use_level = self.slot_for(ilvl);
                for k in self.parents.keys() {
                    if k > use_level {
                        self.parents.set(k, None);
                    }
                }
            } else {
                use_level = level;
                self.level_at_new_list = Some(use_level);
                self.level_start_ilevel = ilvl;
                self.nested_lists.clear();
            }
            if self.started_numids.insert(numid) {
                for (k, v) in self.list_counters.iter_mut() {
                    if k.0 == numid {
                        *v = 0;
                    }
                }
            }
            let parent = self.sub_list_parent(self.parents.get(use_level - 1));
            let g = self.get_or_create_list_group(numid, parent, &mut elem_ref);
            self.parents.set(use_level, Some(g));
            self.last_numid = Some(numid);
        } else {
            use_level = level - 1;
        }
        self.last_list_left_indent = left_indent;
        (elem_ref, use_level)
    }
    fn add_list_item(
        &mut self,
        numid: i64,
        ilvl: i64,
        indent: i64,
        elems: &[Seg],
        numbered: bool,
    ) -> Vec<Ref> {
        if elems.is_empty() {
            return vec![];
        }
        let (elem_ref, use_level) = self.manage_list_structure(numid, ilvl, indent);
        let marker = if numbered {
            self.list_counter(numid, ilvl);
            self.build_enum_marker(numid, ilvl)
        } else {
            String::new()
        };
        let Some(parent) = self
            .parents
            .get(use_level)
            .filter(|p| self.doc.is_list(Some(p)))
        else {
            return elem_ref;
        };
        let layer = Some(self.content_layer);
        if elems.len() == 1 {
            let (t, f, l) = &elems[0];
            if !t.is_empty() {
                self.doc.list_item(
                    Some(&parent),
                    t,
                    numbered,
                    &marker,
                    f.as_ref(),
                    l.as_deref(),
                    layer,
                );
            }
        } else {
            let li = self
                .doc
                .list_item(Some(&parent), "", numbered, &marker, None, None, layer);
            let g = self.doc.group(Some(&li), "inline", "group", layer);
            for (t, f, l) in elems {
                if !t.is_empty() {
                    self.doc
                        .text(Some(&g), "text", t, f.as_ref(), l.as_deref(), layer);
                }
            }
        }
        elem_ref
    }
    fn add_list_item_with_equations(
        &mut self,
        numid: i64,
        ilvl: i64,
        indent: i64,
        text: &str,
        equations: &[String],
        numbered: bool,
    ) -> Vec<Ref> {
        let (elem_ref, use_level) = self.manage_list_structure(numid, ilvl, indent);
        let marker = if numbered {
            self.list_counter(numid, ilvl);
            self.build_enum_marker(numid, ilvl)
        } else {
            String::new()
        };
        let Some(parent) = self
            .parents
            .get(use_level)
            .filter(|p| self.doc.is_list(Some(p)))
        else {
            return elem_ref;
        };
        let layer = Some(self.content_layer);
        let li = self
            .doc
            .list_item(Some(&parent), "", numbered, &marker, None, None, layer);
        let g = self.doc.group(Some(&li), "inline", "group", layer);
        self.add_inline_equations(&g, text, equations);
        elem_ref
    }

    // ------------------------------------------------------------ tables
    fn unwrapped(parent: Node<'a, 'i>, target: &str) -> Vec<Node<'a, 'i>> {
        let mut out = vec![];
        for c in kids(parent) {
            match local(c) {
                t if t == target => out.push(c),
                "customXml" => out.extend(Self::unwrapped(c, target)),
                "sdt" => {
                    if let Some(sc) = child(c, W, "sdtContent") {
                        out.extend(Self::unwrapped(sc, target));
                    }
                }
                _ => {}
            }
        }
        out
    }
    fn dec_attr(n: Option<Node>, default: i64) -> std::result::Result<i64, ()> {
        match n.and_then(wval) {
            None => Ok(default),
            Some(v) => py_int(v).ok_or(()),
        }
    }
    fn grid_span(tc: Node) -> std::result::Result<i64, ()> {
        Self::dec_attr(
            child(tc, W, "tcPr").and_then(|p| child(p, W, "gridSpan")),
            1,
        )
    }
    fn handle_tables(&mut self, e: Node<'a, 'i>) -> std::result::Result<Vec<Ref>, ()> {
        let mut elem_ref = vec![];
        let rows = Self::unwrapped(e, "tr");
        let num_rows = rows.len();
        let declared = child(e, W, "tblGrid")
            .map(|g| kids(g).filter(|c| is(*c, W, "gridCol")).count())
            .unwrap_or(0) as i64;
        let tr_pr = |tr: Node<'a, 'i>, name: &str| -> std::result::Result<i64, ()> {
            Self::dec_attr(child(tr, W, "trPr").and_then(|p| child(p, W, name)), 0)
        };
        let mut max_cols = 0i64;
        for tr in &rows {
            let mut n = tr_pr(*tr, "gridBefore")? + tr_pr(*tr, "gridAfter")?;
            for tc in Self::unwrapped(*tr, "tc") {
                n += Self::grid_span(tc)?;
            }
            max_cols = max_cols.max(n);
        }
        let num_cols = declared.max(max_cols).max(0) as usize;
        limits::check(
            Limit::TableCells,
            num_cols.saturating_mul(num_rows),
            limits::CELL_LIMIT,
        )
        .map_err(|_| ())?;
        if num_rows == 1 && num_cols == 1 {
            let cells = Self::unwrapped(rows[0], "tc");
            let Some(cell) = cells.first() else {
                return Ok(elem_ref);
            };
            self.clear_list_group_cache();
            self.force_new_code_block = true;
            let r = self.walk_linear(*cell).map_err(|_| ())?;
            self.force_new_code_block = true;
            return Ok(r);
        }
        self.close_list_before_table();
        let level = self.get_level();
        let parent = self.parents.get(level - 1);
        let mut item = json!({"label":"table","prov":[],"captions":[],"references":[],"footnotes":[],"annotations":[],"image":null});
        item["data"] = json!({"table_cells": [], "num_rows": num_rows, "num_cols": num_cols});
        let table = self
            .doc
            .add("tables", parent.as_deref(), item, Some(self.content_layer));
        elem_ref.push(table.clone());
        let mut open: HashMap<i64, usize> = HashMap::new();
        for (row_idx, tr) in rows.iter().enumerate() {
            let mut grid_col = tr_pr(*tr, "gridBefore")?;
            for tc in Self::unwrapped(*tr, "tc") {
                if grid_col >= num_cols as i64 {
                    break;
                }
                let span = Self::grid_span(tc)?;
                let vmerge = child(tc, W, "tcPr")
                    .and_then(|p| child(p, W, "vMerge"))
                    .map(|v| wval(v).unwrap_or("continue"));
                if vmerge == Some("continue")
                    && let Some(&ci) = open.get(&grid_col)
                {
                    let cells = self.doc.node(&table)["data"]["table_cells"]
                        .as_array_mut()
                        .unwrap();
                    let c = &mut cells[ci];
                    c["end_row_offset_idx"] = json!(row_idx + 1);
                    let start = c["start_row_offset_idx"].as_u64().unwrap_or(0) as usize;
                    c["row_span"] = json!(row_idx + 1 - start);
                    grid_col += span;
                    continue;
                }
                let cell_text = self.cell_text(tc);
                let (mut text, eqs) = self.handle_equations_in_text(tc, &cell_text);
                if !eqs.is_empty() {
                    text = text.replace("<eq>", "$").replace("</eq>", "$");
                }
                let rich = self.is_rich_table_cell(tc);
                let mut provs = vec![];
                if rich {
                    let saved = (
                        self.history.clone(),
                        self.level_at_new_list,
                        self.level_start_ilevel,
                        self.nested_lists.clone(),
                        self.last_list_left_indent,
                        self.parents.clone(),
                        self.last_list_group.clone(),
                        self.last_list_group_numid,
                        self.last_list_group_parent.clone(),
                    );
                    self.clear_list_group_cache();
                    let r = self.walk_linear(tc);
                    self.history = saved.0;
                    self.level_at_new_list = saved.1;
                    self.level_start_ilevel = saved.2;
                    self.nested_lists = saved.3;
                    self.last_list_left_indent = saved.4;
                    self.parents = saved.5;
                    self.last_list_group = saved.6;
                    self.last_list_group_numid = saved.7;
                    self.last_list_group_parent = saved.8;
                    provs = r.map_err(|_| ())?;
                }
                let gc = grid_col.max(0) as usize;
                let mut cell = table_cell(
                    &text,
                    row_idx,
                    gc,
                    span.max(0) as usize,
                    row_idx == 0,
                    false,
                );
                if !provs.is_empty() {
                    let name = format!(
                        "rich_cell_group_{}_{}_{}",
                        self.doc.tables.len(),
                        grid_col,
                        row_idx
                    );
                    let g = self.group_cell_elements(&name, &provs, &table);
                    if rich {
                        cell["ref"] = json!({"$ref": g});
                    }
                }
                let cells = self.doc.node(&table)["data"]["table_cells"]
                    .as_array_mut()
                    .unwrap();
                cells.push(cell);
                open.insert(grid_col, cells.len() - 1);
                grid_col += span;
            }
        }
        Ok(elem_ref)
    }
    fn group_cell_elements(&mut self, name: &str, provs: &[Ref], table: &str) -> Ref {
        let g = self
            .doc
            .group(Some(table), "unspecified", name, Some(self.content_layer));
        for p in provs {
            let mut item = p.clone();
            let mut parent = self.doc.get(&item)["parent"]["$ref"]
                .as_str()
                .unwrap_or("#/body")
                .to_owned();
            if parent.starts_with("#/groups/") && self.doc.label(&parent) == "inline" {
                item = parent.clone();
                parent = self.doc.get(&item)["parent"]["$ref"]
                    .as_str()
                    .unwrap_or("#/body")
                    .to_owned();
            }
            if self.doc.children(Some(&g)).contains(&item) {
                continue;
            }
            self.doc.node(&g)["children"]
                .as_array_mut()
                .unwrap()
                .push(json!({"$ref": item}));
            let pp = if parent == "#/body" {
                None
            } else {
                Some(parent.as_str())
            };
            let kids = self.doc.children_mut(pp);
            if let Some(i) = kids.iter().position(|c| c["$ref"] == json!(item)) {
                kids.remove(i);
            }
            self.doc.node(&item)["parent"] = json!({"$ref": g});
        }
        g
    }
    fn is_rich_table_cell(&self, tc: Node<'a, 'i>) -> bool {
        let paragraphs: Vec<Node> = kids(tc).filter(|p| is(*p, W, "p")).collect();
        if paragraphs.len() > 1 {
            return true;
        }
        if kids(tc).any(|c| !matches!(local(c), "p" | "tcPr")) {
            return true;
        }
        if Self::has_blip(tc) || Self::has_textbox(tc) {
            return true;
        }
        let doc_root = self.root(&self.doc_part);
        for p in &paragraphs {
            for r in kids(*p).filter(|r| is(*r, W, "r")) {
                if self.run_format(r, doc_root, None) != Fmt::default() {
                    return true;
                }
            }
        }
        if let Some(p) = paragraphs.first()
            && !py_strip(&Self::pd_par_text(*p)).is_empty()
            && self.is_code_style(self.par_style(*p))
        {
            return true;
        }
        false
    }

    // ------------------------------------------------------------ pictures
    fn image_bytes(&self, el: Node, attr: &str) -> Option<&'a [u8]> {
        let id = el.attribute((R, attr))?;
        let rel = self.rel(&self.current_part, id)?;
        if rel.external {
            return None;
        }
        self.pkg.files.get(&rel.target).map(Vec::as_slice)
    }
    fn add_picture(
        &mut self,
        parent: Option<&str>,
        img: Option<image::DynamicImage>,
        spacer: bool,
    ) -> Ref {
        let layer = if spacer {
            "invisible"
        } else {
            self.content_layer
        };
        let mut v = json!({"label":"picture","prov":[],"captions":[],"references":[],"footnotes":[],"annotations":[],"image":null});
        let index = self.doc.pictures.len();
        if let Some(img) = img
            && let Ok(asset) = Asset::encode(&self.name, index, &img)
        {
            v["docmill__asset"] = json!(self.assets.len());
            self.assets.push(asset);
        }
        self.doc.add("pictures", parent, v, Some(layer))
    }
    fn handle_pictures(&mut self, els: &[Node<'a, 'i>], kind: &str) -> Vec<Ref> {
        let mut elem_ref = vec![];
        let level = self.get_level();
        let mut parent = self.parents.get(level - 1);
        if els.len() > 1 {
            parent = Some(self.doc.group(
                parent.as_deref(),
                "picture_area",
                "group",
                Some(self.content_layer),
            ));
        }
        for el in els {
            let data = self.image_bytes(*el, if kind == "blip" { "embed" } else { "id" });
            let (img, spacer) = match data.and_then(decode_image) {
                Some((img, mode)) => {
                    let spacer = is_spacer(&img, mode);
                    (Some(img), spacer)
                }
                None => (None, false),
            };
            elem_ref.push(self.add_picture(parent.as_deref(), img, spacer));
        }
        elem_ref
    }
    /// `_handle_drawingml` in a text box without LibreOffice: a picture with no image.
    fn handle_drawingml(&mut self) {
        let level = self.get_level();
        let parent = self.parents.get(level - 1);
        self.add_picture(parent.as_deref(), None, false);
    }
    fn handle_chart(&mut self, drawing: Node<'a, 'i>) -> Ref {
        let level = self.get_level();
        let parent = self.parents.get(level - 1);
        let chart_root = find_desc(drawing, C, "chart")
            .and_then(|c| c.attribute((R, "id")))
            .and_then(|id| self.rel(&self.doc_part, id))
            .filter(|r| !r.external)
            .and_then(|r| self.root(&r.target));
        let layer = Some(self.content_layer);
        let mut meta = None;
        let mut caption = None;
        if let Some(root) = chart_root {
            let class = find_desc(root, C, "plotArea")
                .and_then(|pa| {
                    kids(pa).find_map(|c| {
                        Some(match local(c) {
                            "barChart" | "bar3DChart" => "bar_chart",
                            "lineChart" | "line3DChart" => "line_chart",
                            "pieChart" | "pie3DChart" | "doughnutChart" => "pie_chart",
                            "scatterChart" => "scatter_chart",
                            "areaChart" | "area3DChart" => "other_chart",
                            _ => return None,
                        })
                    })
                })
                .unwrap_or("other_chart");
            let mut m = json!({"classification": {"predictions": [{"class_name": class}]}});
            if let Some(t) = chart_table(root) {
                m["tabular_chart"] = json!({"chart_data": t});
            }
            meta = Some(m);
            caption = chart_title(root);
        }
        let cap = caption.map(|t| {
            self.doc
                .text(parent.as_deref(), "caption", &t, None, None, layer)
        });
        let mut v = json!({"label":"picture","prov":[],"captions":[],"references":[],"footnotes":[],"annotations":[],"image":null});
        if let Some(c) = cap {
            v["captions"] = json!([{"$ref": c}]);
        }
        if let Some(m) = meta {
            v["meta"] = m;
        }
        self.doc.add("pictures", parent.as_deref(), v, layer)
    }

    // ------------------------------------------------------------ headers, footers, notes
    fn add_header_footer(&mut self) -> Result<()> {
        let saved_layer = self.content_layer;
        let base_parents = self.parents.clone();
        let base_level = self.level;
        self.content_layer = "furniture";
        let Some(doc_root) = self.root(&self.doc_part) else {
            return Ok(());
        };
        let mut sects: Vec<Node> = vec![];
        if let Some(body) = child(doc_root, W, "body") {
            for c in kids(body) {
                if is(c, W, "p")
                    && let Some(s) = child(c, W, "pPr").and_then(|x| child(x, W, "sectPr"))
                {
                    sects.push(s);
                } else if is(c, W, "sectPr") {
                    sects.push(c);
                }
            }
        }
        let use_even = self
            .rel_by_type(&self.doc_part, "settings")
            .and_then(|r| self.root(&r.target))
            .and_then(|s| child(s, W, "evenAndOddHeaders"))
            .map(on_off)
            .unwrap_or(false);
        let mut emitted: HashSet<String> = HashSet::new();
        for (i, s) in sects.iter().enumerate() {
            let title_pg = child(*s, W, "titlePg").map(on_off).unwrap_or(false);
            for (kind, name) in [("header", "page header"), ("footer", "page footer")] {
                let mut types = vec![];
                if title_pg {
                    types.push("first");
                }
                types.push("default");
                if use_even {
                    types.push("even");
                }
                for t in types {
                    // _get_or_add_definition: this section's part, else a prior one's.
                    let mut part = None;
                    for prior in sects[..=i].iter().rev() {
                        let tag = format!("{kind}Reference");
                        if let Some(r) =
                            kids(*prior).find(|x| is(*x, W, &tag) && wattr(*x, "type") == Some(t))
                        {
                            part = r
                                .attribute((R, "id"))
                                .and_then(|id| self.rel(&self.doc_part, id))
                                .map(|r| r.target);
                            break;
                        }
                    }
                    let Some(part) = part else { continue };
                    if !emitted.insert(part.clone()) {
                        continue;
                    }
                    self.add_hdr_ftr_part(&part, name)?;
                }
            }
        }
        self.force_new_code_block = true;
        self.pending_code_blank_lines = 0;
        self.content_layer = saved_layer;
        self.parents = base_parents;
        self.level = base_level;
        Ok(())
    }
    fn add_hdr_ftr_part(&mut self, part: &str, name: &str) -> Result<()> {
        let Some(root) = self.root(part) else {
            return Ok(());
        };
        let par = kids(root).any(|p| {
            is(p, W, "p")
                && (!py_strip(&Self::pd_par_text(p)).is_empty() || find_desc(p, W, "sym").is_some())
        });
        let tables = kids(root).any(|t| is(t, W, "tbl"));
        let txbx = desc(root).any(|x| {
            is(x, W, "txbxContent")
                || (is(x, W, "p")
                    && (anc_between(x, root, VML, "textbox") || anc_between(x, root, WPS, "txbx")))
                || (is(x, A, "t") && anc_between(x, root, A, "p"))
        });
        if !(par || tables || Self::has_blip(root) || txbx) {
            return Ok(());
        }
        self.parents = Parents((-1..self.max_levels).map(|k| (k, None)).collect::<Vec<_>>());
        self.level = 0;
        self.nested_lists.clear();
        let g = self
            .doc
            .group(None, "section", name, Some(self.content_layer));
        self.parents.set(0, Some(g));
        self.force_new_code_block = true;
        self.pending_code_blank_lines = 0;
        self.current_part = part.to_owned();
        let r = self.walk_linear(root);
        self.current_part = self.doc_part.clone();
        r.map(|_| ())
    }
    fn add_footnotes_and_endnotes(&mut self) {
        for (kind, tag) in [("footnotes", "footnote"), ("endnotes", "endnote")] {
            let Some(rel) = self.rel_by_type(&self.doc_part, kind) else {
                continue;
            };
            let Some(root) = self.root(&rel.target) else {
                continue;
            };
            self.current_part = rel.target.clone();
            for note in kids(root).filter(|n| is(*n, W, tag)) {
                if matches!(
                    wattr(note, "type"),
                    Some("separator" | "continuationSeparator" | "continuationNotice")
                ) {
                    continue;
                }
                self.add_note(note);
            }
            self.current_part = self.doc_part.clone();
        }
    }
    fn add_note(&mut self, note: Node) {
        let paragraphs: Vec<Node> = note
            .descendants()
            .filter(|p| is(*p, W, "p"))
            .filter(|p| {
                !self.is_hidden_paragraph(*p) && !py_strip(&self.paragraph_text(*p)).is_empty()
            })
            .collect();
        if paragraphs.is_empty() {
            return;
        }
        let elements: Vec<Vec<Seg>> = paragraphs
            .iter()
            .map(|p| self.paragraph_elements(*p))
            .collect();
        let layer = Some("furniture");
        if !elements.iter().flatten().any(|s| s.2.is_some()) {
            let text = paragraphs
                .iter()
                .map(|p| py_strip(&self.paragraph_text(*p)).to_owned())
                .collect::<Vec<_>>()
                .join(" ");
            self.doc.text(None, "footnote", &text, None, None, layer);
            return;
        }
        let g = self.doc.group(None, "inline", "group", layer);
        for (pi, para) in elements.iter().enumerate() {
            for (ei, (t, f, l)) in para.iter().enumerate() {
                let text = if pi > 0 && ei == 0 {
                    format!(" {t}")
                } else {
                    t.clone()
                };
                self.doc
                    .text(Some(&g), "footnote", &text, f.as_ref(), l.as_deref(), layer);
            }
        }
    }
}

fn heading_and_level(label: &str) -> (String, Option<i64>) {
    let parts = split_text_and_number(label);
    if parts.len() == 2 {
        let mut parts = parts;
        parts.sort();
        let mut s = String::new();
        let mut level = Some(0);
        if py_strip(&parts[0]).to_lowercase() == "heading" {
            s = "Heading".into();
            level = py_int(&parts[1]);
        }
        if py_strip(&parts[1]).to_lowercase() == "heading" {
            s = "Heading".into();
            level = py_int(&parts[0]);
        }
        return (s, level.map(|l| l.clamp(1, MAX_HEADING_LEVEL)));
    }
    (label.to_owned(), None)
}
/// `re.match(r"(\D+)(\d+)$|^(\d+)(\D+)", s)` groups.
fn split_text_and_number(s: &str) -> Vec<String> {
    let d = |c: char| c.is_ascii_digit();
    let first_digit = s.find(d);
    if let Some(i) = first_digit
        && i > 0
        && s[i..].chars().all(d)
    {
        return vec![s[..i].to_owned(), s[i..].to_owned()];
    }
    if s.starts_with(d) {
        let j = s.find(|c: char| !d(c)).unwrap_or(s.len());
        if j < s.len() {
            return vec![s[..j].to_owned(), s[j..].to_owned()];
        }
    }
    vec![s.to_owned()]
}

fn map_symbol(c: char) -> char {
    let mut code = c as u32;
    if (0xF000..=0xF0FF).contains(&code) {
        code -= 0xF000;
    }
    SYMBOL_FONT
        .binary_search_by_key(&code, |e| e.0)
        .map_or(c, |i| SYMBOL_FONT[i].1)
}

fn in_fallback_with_choice_txbx(e: Node) -> bool {
    let mut fallback = false;
    for a in e.ancestors().skip(1) {
        if is(a, MC, "Fallback") {
            fallback = true;
        }
        if is(a, MC, "AlternateContent") {
            if !fallback {
                return false;
            }
            return kids(a)
                .filter(|c| is(*c, MC, "Choice"))
                .any(|c| find_desc(c, W, "txbxContent").is_some());
        }
    }
    false
}

/// `trim_run_edges` over (text, formatting, hyperlink) runs.
fn trim_run_edges(mut runs: Vec<Seg>) -> Vec<Seg> {
    let mut start = 0;
    while start < runs.len() {
        let head = lstrip(&runs[start].0).to_owned();
        if !head.is_empty() {
            runs[start].0 = head;
            break;
        }
        start += 1;
    }
    let mut end = runs.len();
    while end > start {
        let tail = rstrip(&runs[end - 1].0).to_owned();
        if !tail.is_empty() {
            runs[end - 1].0 = tail;
            break;
        }
        end -= 1;
    }
    runs.drain(start..end).filter(|r| !r.0.is_empty()).collect()
}

static FIGURE_RE: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
    fancy_regex::Regex::new(r"(?i)^(figure|table|listing)\s+\d").unwrap()
});
static CALL_RE: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
    fancy_regex::Regex::new(r#"[A-Za-z_]\((?:\s*\)|[^)\d,._='"]{0,200}[\d,._='"][^)]{0,200}\))"#)
        .unwrap()
});
static DEF_RE: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| {
    fancy_regex::Regex::new(
        r"(?m)^[ \t]*(?:async\s+)?(?:def|class|if|elif|while|for|with|except|finally|try|catch|switch|function|func|fn|sub|proc)\s+\S[^\n]*:[ \t]*$",
    )
    .unwrap()
});
const MONOSPACE: &[&str] = &[
    "consolas",
    "courier",
    "courier new",
    "lucida console",
    "menlo",
    "monaco",
    "dejavu sans mono",
    "andale mono",
    "liberation mono",
    "sf mono",
];

// ---------------------------------------------------------------- images

/// Decode a picture as Pillow would, with its mode for the spacer test.
fn decode_image(b: &[u8]) -> Option<(image::DynamicImage, &'static str)> {
    let (img, palette) = crate::paltiff::load(b)?;
    let mode = if palette { "P" } else { pil_mode(b, &img) };
    Some((img, mode))
}
fn pil_mode(b: &[u8], img: &image::DynamicImage) -> &'static str {
    use image::DynamicImage as D;
    if b.starts_with(b"\x89PNG") && b.len() > 26 {
        return match b[25] {
            0 => "L",
            2 => "RGB",
            3 => "P",
            4 => "LA",
            _ => "RGBA",
        };
    }
    if b.starts_with(b"GIF8") {
        return "P";
    }
    if b.starts_with(b"BM") && b.len() > 30 {
        let bits = u16::from_le_bytes([b[28], b[29]]);
        if bits <= 8 {
            return "P";
        }
        if bits == 32 {
            return if matches!(img, D::ImageRgba8(_)) && img.color().has_alpha() && bmp_alpha(b) {
                "RGBA"
            } else {
                "RGB"
            };
        }
        return "RGB";
    }
    if b.starts_with(b"\xff\xd8") {
        return match img {
            D::ImageLuma8(_) | D::ImageLuma16(_) => "L",
            _ => "RGB",
        };
    }
    match img {
        D::ImageLuma8(_) | D::ImageLuma16(_) => "L",
        D::ImageLumaA8(_) | D::ImageLumaA16(_) => "LA",
        D::ImageRgb8(_) | D::ImageRgb16(_) | D::ImageRgb32F(_) => "RGB",
        _ => "RGBA",
    }
}
/// A 32-bit BMP whose header declares an alpha mask.
fn bmp_alpha(b: &[u8]) -> bool {
    let hsize = b
        .get(14..18)
        .map_or(0, |x| u32::from_le_bytes(x.try_into().unwrap()));
    let comp = b
        .get(30..34)
        .map_or(0, |x| u32::from_le_bytes(x.try_into().unwrap()));
    hsize >= 56 && comp == 3 && b.get(66..70).is_some_and(|m| m != [0, 0, 0, 0])
}
fn is_spacer(img: &image::DynamicImage, mode: &str) -> bool {
    if (img.width() as u64) * (img.height() as u64) <= SPACER_AREA {
        return true;
    }
    match mode {
        "RGBA" | "LA" => {
            let a = img.to_rgba8();
            a.pixels().all(|p| p[3] == 0)
        }
        "RGB" => img.to_rgb8().pixels().all(|p| p.0 == [255, 255, 255]),
        _ => false,
    }
}

// ---------------------------------------------------------------- charts

fn chart_cell_text(v: &str) -> String {
    match py_float(v) {
        None => v.to_owned(),
        Some(f) if f.is_finite() && f.fract() == 0.0 => format!("{f:.0}").replace("-0", "0"),
        Some(f) => py_float_repr(f),
    }
}
fn max_chart_rows(cols: usize) -> usize {
    (MAX_CHART_TABLE_CELLS / cols.max(1))
        .saturating_sub(1)
        .max(1)
}
fn points_to_list(points: &[(i64, String)], max_rows: usize) -> Vec<String> {
    let mut kept: Vec<(usize, &String)> = vec![];
    for (i, t) in points {
        if *i >= 0 && (*i as usize) < max_rows {
            match kept.iter_mut().find(|e| e.0 == *i as usize) {
                Some(e) => e.1 = t,
                None => kept.push((*i as usize, t)),
            }
        }
    }
    let n = kept.iter().map(|e| e.0 + 1).max().unwrap_or(0);
    let mut v = vec![String::new(); n];
    for (i, t) in kept {
        v[i] = t.clone();
    }
    v
}
fn read_chart_cache(node: Option<Node>, max_rows: usize) -> Vec<String> {
    let Some(node) = node else { return vec![] };
    let Some(cache) = ["numCache", "strCache", "numLit", "strLit"]
        .iter()
        .find_map(|t| find_desc(node, C, t))
    else {
        return vec![];
    };
    let numeric = matches!(local(cache), "numCache" | "numLit");
    let mut points = vec![];
    for pt in kids(cache).filter(|p| is(*p, C, "pt")) {
        let Some(idx) = py_int(pt.attribute("idx").unwrap_or("0")) else {
            continue;
        };
        let text = child(pt, C, "v").map(omml::elem_text).unwrap_or_default();
        points.push((
            idx,
            if numeric {
                chart_cell_text(&text)
            } else {
                text
            },
        ));
    }
    points_to_list(&points, max_rows)
}
fn chart_title(root: Node) -> Option<String> {
    let title = child(child(root, C, "chart")?, C, "title")?;
    let runs: String = desc(title)
        .filter(|t| is(*t, A, "t"))
        .map(omml::elem_text)
        .collect();
    let mut text = py_strip(&runs).to_owned();
    if text.is_empty() {
        text = read_chart_cache(Some(title), 1)
            .first()
            .map(|s| py_strip(s).to_owned())
            .unwrap_or_default();
    }
    (!text.is_empty()).then_some(text)
}
fn chart_table(root: Node) -> Option<V> {
    let series: Vec<Node> = desc(root).filter(|s| is(*s, C, "ser")).collect();
    if series.is_empty() {
        return None;
    }
    let max_rows = max_chart_rows(1 + series.len());
    let mut levels: Vec<Vec<String>> = vec![];
    let mut categories = vec![];
    for s in &series {
        let cat = child(*s, C, "cat");
        levels = category_levels(cat, max_rows);
        if !levels.is_empty() {
            break;
        }
        let cat = cat.or_else(|| child(*s, C, "xVal"));
        let resolved = read_chart_cache(cat, max_rows);
        if !resolved.is_empty() {
            categories = resolved;
            break;
        }
    }
    let mut columns = vec![];
    for s in &series {
        let val = child(*s, C, "val").or_else(|| child(*s, C, "yVal"));
        let values = read_chart_cache(val, max_rows);
        let name = match child(*s, C, "tx") {
            None => String::new(),
            Some(tx) => {
                let cached = read_chart_cache(Some(tx), 1);
                if let Some(c) = cached.first() {
                    c.clone()
                } else {
                    child(tx, C, "v").map(omml::elem_text).unwrap_or_default()
                }
            }
        };
        columns.push((name, values));
    }
    let cats: Vec<(String, Vec<String>)> = if levels.is_empty() {
        vec![(String::new(), categories)]
    } else {
        levels.into_iter().map(|l| (String::new(), l)).collect()
    };
    build_chart_grid(cats, columns)
}
fn category_levels(cat: Option<Node>, max_rows: usize) -> Vec<Vec<String>> {
    let Some(cat) = cat else { return vec![] };
    let mut levels = vec![];
    for r in kids(cat).filter(|x| is(*x, C, "multiLvlStrRef")) {
        for c in kids(r).filter(|x| is(*x, C, "multiLvlStrCache")) {
            for l in kids(c).filter(|x| is(*x, C, "lvl")) {
                let mut pts = vec![];
                for p in kids(l).filter(|x| is(*x, C, "pt")) {
                    if let Some(i) = py_int(p.attribute("idx").unwrap_or("0")) {
                        pts.push((i, child(p, C, "v").map(omml::elem_text).unwrap_or_default()));
                    }
                }
                levels.push(pts);
            }
        }
    }
    levels.truncate(16);
    let mut filled: Vec<Vec<String>> = levels
        .iter()
        .rev()
        .map(|p| points_to_list(p, max_rows))
        .collect();
    let n = filled.iter().map(Vec::len).max().unwrap_or(0);
    for l in filled.iter_mut() {
        l.resize(n, String::new());
    }
    for row in 1..n {
        let first = filled.iter().position(|l| !l[row].is_empty()).unwrap_or(0);
        for l in filled.iter_mut().take(first) {
            l[row] = l[row - 1].clone();
        }
    }
    filled
}
fn build_chart_grid(
    cats: Vec<(String, Vec<String>)>,
    values: Vec<(String, Vec<String>)>,
) -> Option<V> {
    let ncat = cats.len();
    let columns: Vec<(String, Vec<String>)> = cats.into_iter().chain(values).collect();
    let mut rows = columns.iter().map(|c| c.1.len()).max().unwrap_or(0);
    if rows == 0 {
        return None;
    }
    let mut last = None;
    for r in (0..rows).rev() {
        if columns
            .iter()
            .any(|c| c.1.get(r).is_some_and(|v| !v.is_empty()))
        {
            last = Some(r);
            break;
        }
    }
    rows = last? + 1;
    let ncols = columns.len();
    if (rows + 1) * ncols > MAX_CHART_TABLE_CELLS {
        rows = max_chart_rows(ncols);
    }
    let mut cells = vec![];
    for (ci, (label, _)) in columns.iter().enumerate() {
        cells.push(table_cell(label, 0, ci, 1, true, false));
    }
    for r in 0..rows {
        for (ci, (_, vals)) in columns.iter().enumerate() {
            let t = vals.get(r).cloned().unwrap_or_default();
            cells.push(table_cell(&t, r + 1, ci, 1, false, ci < ncat));
        }
    }
    Some(json!({"table_cells": cells, "num_rows": rows + 1, "num_cols": ncols}))
}

// ---------------------------------------------------------------- entry point

pub fn read(d: &mut Document, data: &[u8]) -> Result<()> {
    let pkg = Pkg::open(data)?;
    let doc_part = pkg
        .rels("")
        .into_iter()
        .find(|r| !r.external && r.reltype.ends_with("/officeDocument"))
        .map(|r| r.target)
        .context("no Word document part")?;
    let names = pkg.iter_parts();
    let texts: Vec<(String, String)> = names
        .iter()
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.ends_with(".xml") || l.ends_with(".rels")
        })
        .filter_map(|n| pkg.text(n).map(|t| (n.clone(), t)))
        .collect();
    let mut parts = HashMap::new();
    for (n, t) in &texts {
        if let Ok(x) = Xml::parse_with_options(t, opts()) {
            parts.insert(n.clone(), x);
        }
    }
    anyhow::ensure!(
        parts.contains_key(&doc_part),
        "the Word document part is not XML"
    );
    let uses_hidden = names.iter().any(|n| {
        pkg.files
            .get(n)
            .is_some_and(|b| b.windows(6).any(|w| w == b"vanish"))
    });
    let rels = pkg.rels(&doc_part);
    let by_type = |k: &str| {
        rels.iter()
            .find(|r| !r.external && r.reltype.rsplit('/').next() == Some(k))
            .and_then(|r| parts.get(&r.target))
            .map(|x| x.root_element())
    };
    let styles = by_type("styles");
    let numbering = names
        .iter()
        .rfind(|n| format!("/{n}").contains("numbering"))
        .and_then(|n| parts.get(n))
        .map(|x| x.root_element());
    let mut b = Backend {
        pkg: &pkg,
        parts: &parts,
        doc_part: doc_part.clone(),
        current_part: doc_part.clone(),
        styles,
        numbering,
        default_par_style: None,
        uses_hidden,
        name: d.name.clone(),
        doc: Doc::default(),
        assets: vec![],
        max_levels: 10,
        level_at_new_list: None,
        level_start_ilevel: 0,
        parents: Parents((-1..10).map(|k| (k, None)).collect()),
        numbered_headers: HashMap::new(),
        heading_counters: HashMap::new(),
        processed: HashSet::new(),
        level: 0,
        list_counters: HashMap::new(),
        started_numids: HashSet::new(),
        last_numid: None,
        last_list_group: None,
        last_list_group_numid: None,
        last_list_group_parent: None,
        deferred_empty: vec![],
        nested_lists: vec![],
        last_list_left_indent: 0,
        content_layer: "body",
        history: History {
            names: vec![None],
            levels: vec![None],
            numids: vec![None],
            indents: vec![None],
        },
        prev_sibling_is_code: false,
        force_new_code_block: false,
        pending_code_blank_lines: 0,
        layer_around_hidden: None,
    };
    b.default_par_style = b.default_style("paragraph");
    let root = parts[&doc_part].root_element();
    let body = child(root, W, "body").context("no Word body")?;
    b.walk_linear(body)?;
    b.add_header_footer()?;
    b.add_footnotes_and_endnotes();
    let deferred = std::mem::take(&mut b.deferred_empty);
    b.doc.delete_texts(&deferred);
    let doc = b.doc;
    d.assets = b.assets;
    d.graph = Some(
        json!({"body": doc.body, "texts": doc.texts, "groups": doc.groups,
        "tables": doc.tables, "pictures": doc.pictures}),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn python_number_helpers() {
        assert_eq!(py_float_repr(4.4), "4.4");
        assert_eq!(py_float_repr(1e-5), "1e-05");
        assert_eq!(py_float_repr(1e16), "1e+16");
        assert_eq!(py_float_repr(123.25), "123.25");
        assert_eq!(chart_cell_text("4.4000000000000004"), "4.4");
        assert_eq!(chart_cell_text("2"), "2");
        assert_eq!(format_enum_counter(4, Some("lowerRoman")), "iv");
        assert_eq!(format_enum_counter(28, Some("lowerLetter")), "bb");
        assert_eq!(
            format_enum_counter(101, Some("chineseCountingThousand")),
            "一百\u{3007}一"
        );
        assert_eq!(split_text_and_number("Heading 2"), vec!["Heading ", "2"]);
        assert_eq!(heading_and_level("heading 12"), ("Heading".into(), Some(9)));
    }
    #[test]
    fn trims_only_the_edges() {
        let r = trim_run_edges(vec![
            (" a ".into(), None, None),
            (" ".into(), None, None),
            (" b ".into(), None, None),
        ]);
        assert_eq!(
            r.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(),
            ["a ", " ", " b"]
        );
    }
}
