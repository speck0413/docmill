//! PowerPoint presentations, read the way Docling 2.157's
//! `MsPowerpointDocumentBackend` (docling/backend/mspowerpoint_backend.py)
//! reads them, with python-pptx's semantics where Docling relies on them:
//! shape order, placeholder inheritance, text frames, tables, pictures,
//! charts, notes and comments. The items are built as docling-core's `add_*`
//! methods build them, so the graph matches Docling's.
use crate::pyhtml::py_strip;
use crate::{Document, Error, Limit, Options, limits};
use base64::{Engine, engine::general_purpose::STANDARD};
use roxmltree::{Document as Xml, Node};
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const NS_M: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const NS_A14: &str = "http://schemas.microsoft.com/office/drawing/2010/main";
const NS_P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const NS_CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
const NS_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const NS_CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const URI_CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const URI_TABLE: &str = "http://schemas.openxmlformats.org/drawingml/2006/table";
const REL_OFFICE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const REL_COMMENTS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
const REL_AUTHORS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/commentAuthors";
/// `_SHAPE_ROW_TOLERANCE_EMU`: 0.05 inch.
const ROW_TOLERANCE: i64 = 45720;
const MAX_ROWSPAN: usize = 65534;
const MAX_COLSPAN: usize = 1000;
const MAX_CHART_TABLE_CELLS: usize = 100_000;
const MAX_CHART_CATEGORY_LEVELS: usize = 16;
/// Content types python-pptx loads as an `ImagePart`, the only parts with an image.
const IMAGE_TYPES: [&str; 9] = [
    "image/bmp",
    "image/gif",
    "image/jpeg",
    "image/vnd.ms-photo",
    "image/png",
    "image/tiff",
    "image/x-emf",
    "image/x-wmf",
    "image/jpg",
];

fn is(n: Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
}
fn child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is(*c, ns, name))
}
fn kids<'a, 'i>(
    n: Node<'a, 'i>,
    ns: &'static str,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(move |c| is(*c, ns, name))
}
fn path<'a, 'i>(n: Node<'a, 'i>, steps: &[(&str, &str)]) -> Option<Node<'a, 'i>> {
    steps.iter().try_fold(n, |n, (ns, name)| child(n, ns, name))
}
fn desc<'a, 'i>(
    n: Node<'a, 'i>,
    ns: &'static str,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    n.descendants().skip(1).filter(move |c| is(*c, ns, name))
}
fn attr_ns<'a>(n: Node<'a, '_>, ns: &str, name: &str) -> Option<&'a str> {
    n.attribute((ns, name))
}
/// Python's `int()` on an attribute value.
fn py_int(s: &str) -> Option<i64> {
    let t = py_strip(s);
    let t = t.strip_prefix('+').unwrap_or(t);
    if t.contains('_') {
        let b = t.trim_start_matches('-').as_bytes();
        if b.first() == Some(&b'_') || b.last() == Some(&b'_') || b.windows(2).any(|w| w == b"__") {
            return None;
        }
        return t.replace('_', "").parse().ok();
    }
    t.parse().ok()
}
/// Python's `float()`.
fn py_float(s: &str) -> Option<f64> {
    let t = py_strip(s);
    if t.is_empty() {
        return None;
    }
    let t = if t.contains('_') {
        let b = t.as_bytes();
        for (i, c) in b.iter().enumerate() {
            if *c == b'_'
                && !(i > 0
                    && b[i - 1].is_ascii_digit()
                    && b.get(i + 1).is_some_and(u8::is_ascii_digit))
            {
                return None;
            }
        }
        t.replace('_', "")
    } else {
        t.to_owned()
    };
    let lower = t.to_ascii_lowercase();
    let body = lower.trim_start_matches(['+', '-']);
    if matches!(body, "inf" | "infinity" | "nan") {
        return lower.parse().ok().or(Some(if body == "nan" {
            f64::NAN
        } else if lower.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }));
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        return None;
    }
    t.parse().ok()
}
/// Python's `repr(float)`.
fn py_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0. { "inf" } else { "-inf" }.into();
    }
    if f == 0. {
        return if f.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let e = format!("{f:e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
    let sign = if neg { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let n = digits.len() as i32;
        let s = if exp < 0 {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
        } else if exp + 1 >= n {
            format!("{}{}.0", digits, "0".repeat((exp + 1 - n) as usize))
        } else {
            let (a, b) = digits.split_at((exp + 1) as usize);
            format!("{a}.{b}")
        };
        format!("{sign}{s}")
    } else {
        let m = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits
        };
        format!(
            "{sign}{m}e{}{:02}",
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        )
    }
}

/// `str(PurePosixPath(...))`-style normalization of a POSIX path, as
/// `posixpath.normpath` does it.
fn normpath(p: &str) -> String {
    let abs = p.starts_with('/');
    let mut out: Vec<&str> = vec![];
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|s| *s != "..") {
                    out.pop();
                } else if !abs {
                    out.push("..")
                }
            }
            s => out.push(s),
        }
    }
    let s = out.join("/");
    if abs {
        format!("/{s}")
    } else if s.is_empty() {
        ".".into()
    } else {
        s
    }
}

#[derive(Clone, Debug)]
struct Rel {
    id: String,
    kind: String,
    /// The member name of an internal target, or the target as written.
    target: String,
    external: bool,
}

/// The package: XML parts parsed once, binary parts read on demand.
struct Pkg<'d> {
    zip: std::cell::RefCell<zip::ZipArchive<Cursor<&'d [u8]>>>,
    xml: HashMap<String, Xml<'d>>,
    overrides: HashMap<String, String>,
    defaults: HashMap<String, String>,
}

fn read_member(z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> anyhow::Result<Vec<u8>> {
    let part = z.by_name(name)?;
    let limit = 128usize << 20;
    limits::check(
        Limit::ExpandedBytes,
        usize::try_from(part.size()).unwrap_or(usize::MAX),
        limit,
    )?;
    let mut b = vec![];
    part.take((limit + 1) as u64).read_to_end(&mut b)?;
    limits::check(Limit::ExpandedBytes, b.len(), limit)?;
    Ok(b)
}

/// XML text as lxml decodes it: a byte order mark or UTF-8.
fn decode_xml(b: Vec<u8>) -> Option<String> {
    if b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]) {
        let le = b[0] == 0xff;
        let units: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        return String::from_utf16(&units).ok();
    }
    let b = b
        .strip_prefix(&[0xef, 0xbb, 0xbf])
        .map_or(b.clone(), <[u8]>::to_vec);
    String::from_utf8(b).ok()
}

impl<'d> Pkg<'d> {
    fn root(&self, part: &str) -> Option<Node<'_, 'd>> {
        self.xml.get(part).map(|x| x.root_element())
    }
    fn blob(&self, part: &str) -> Option<Vec<u8>> {
        read_member(&mut self.zip.borrow_mut(), part).ok()
    }
    fn content_type(&self, part: &str) -> Option<&str> {
        let key = format!("/{part}").to_lowercase();
        if let Some(t) = self.overrides.get(&key) {
            return Some(t);
        }
        let ext = part.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
        self.defaults.get(&ext).map(String::as_str)
    }
    fn rels(&self, part: &str) -> Vec<Rel> {
        let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
        let rels = if dir.is_empty() {
            format!("_rels/{name}.rels")
        } else {
            format!("{dir}/_rels/{name}.rels")
        };
        let Some(root) = self.root(&rels) else {
            return vec![];
        };
        kids(root, NS_RELS, "Relationship")
            .filter_map(|r| {
                let target = r.attribute("Target")?;
                let external = r.attribute("TargetMode") == Some("External");
                let target = if external {
                    target.to_owned()
                } else if let Some(t) = target.strip_prefix('/') {
                    normpath(t).trim_start_matches('/').to_owned()
                } else {
                    normpath(&format!("/{dir}/{target}"))
                        .trim_start_matches('/')
                        .to_owned()
                };
                Some(Rel {
                    id: r.attribute("Id")?.to_owned(),
                    kind: r.attribute("Type").unwrap_or("").to_owned(),
                    target,
                    external,
                })
            })
            .collect()
    }
    fn rel(&self, part: &str, id: &str) -> Option<Rel> {
        self.rels(part).into_iter().find(|r| r.id == id)
    }
    /// `part_related_by`: the first relationship of a type.
    fn related_by(&self, part: &str, kind: &str) -> Option<String> {
        self.rels(part)
            .into_iter()
            .find(|r| !r.external && r.kind.rsplit('/').next() == Some(kind))
            .map(|r| r.target)
    }
}

// ---------------------------------------------------------------- the graph

#[derive(Default)]
struct Doc {
    texts: Vec<V>,
    groups: Vec<V>,
    tables: Vec<V>,
    pictures: Vec<V>,
    tracks: Vec<V>,
    body: Vec<V>,
}
impl Doc {
    fn coll(&mut self, c: &str) -> &mut Vec<V> {
        match c {
            "texts" => &mut self.texts,
            "groups" => &mut self.groups,
            "tables" => &mut self.tables,
            "tracks" => &mut self.tracks,
            _ => &mut self.pictures,
        }
    }
    fn node(&mut self, r: &str) -> &mut V {
        let (c, i) = r[2..].split_once('/').unwrap();
        let i: usize = i.parse().unwrap();
        &mut self.coll(c)[i]
    }
    fn add(&mut self, c: &str, parent: &str, mut item: V, layer: &str) -> String {
        let r = format!("#/{c}/{}", self.coll(c).len());
        item["self_ref"] = json!(r);
        item["parent"] = json!({"$ref": parent});
        item["children"] = json!([]);
        item["content_layer"] = json!(layer);
        self.coll(c).push(item);
        if parent == "#/body" {
            self.body.push(json!({"$ref": r}));
        } else {
            self.node(parent)["children"]
                .as_array_mut()
                .unwrap()
                .push(json!({"$ref": r}));
        }
        r
    }
    fn group(&mut self, parent: &str, label: &str, name: &str, layer: &str) -> String {
        self.add(
            "groups",
            parent,
            json!({"label": label, "name": name}),
            layer,
        )
    }
    fn text(&mut self, parent: &str, label: &str, text: &str, prov: V, layer: &str) -> String {
        self.add(
            "texts",
            parent,
            json!({"label": label, "text": text, "orig": text, "prov": prov}),
            layer,
        )
    }
    /// Every item below `root`, depth first, `root` included.
    fn subtree(&mut self, root: &str) -> Vec<String> {
        let mut out = vec![];
        let mut stack = vec![root.to_owned()];
        while let Some(r) = stack.pop() {
            let kids: Vec<String> = self.node(&r)["children"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|c| c["$ref"].as_str().map(str::to_owned))
                .collect();
            stack.extend(kids.into_iter().rev());
            out.push(r);
        }
        out
    }
}

fn prov(page: usize, bbox: [f64; 4], text: &str) -> V {
    let [l, t, r, b] = bbox;
    json!([{"page_no": page, "bbox": {"l": l, "t": t, "r": r, "b": b, "coord_origin": "TOPLEFT"},
            "charspan": [0, text.chars().count()]}])
}

fn cell_json(text: &str, r: usize, c: usize, rs: usize, cs: usize, ch: bool, rh: bool) -> V {
    json!({"row_span": rs, "col_span": cs, "start_row_offset_idx": r, "end_row_offset_idx": r + rs,
           "start_col_offset_idx": c, "end_col_offset_idx": c + cs, "text": text,
           "column_header": ch, "row_header": rh, "row_section": false, "fillable": false})
}

// ---------------------------------------------------------------- shapes

#[derive(Clone, Copy, PartialEq)]
enum Tag {
    Sp,
    GrpSp,
    Frame,
    Cxn,
    Pic,
    ContentPart,
}
fn tag(n: Node) -> Option<Tag> {
    if n.tag_name().namespace() != Some(NS_P) || !n.is_element() {
        return None;
    }
    Some(match n.tag_name().name() {
        "sp" => Tag::Sp,
        "grpSp" => Tag::GrpSp,
        "graphicFrame" => Tag::Frame,
        "cxnSp" => Tag::Cxn,
        "pic" => Tag::Pic,
        "contentPart" => Tag::ContentPart,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Shape<'a, 'd> {
    n: Node<'a, 'd>,
    tag: Tag,
    /// Made by python-pptx's slide shape factory, which knows placeholders;
    /// group members and Office 2016 chart frames are plain shapes.
    slide_level: bool,
}

/// `p:ph` of a shape: `./*[1]/p:nvPr/p:ph`.
fn ph<'a, 'd>(n: Node<'a, 'd>) -> Option<Node<'a, 'd>> {
    let first = n.children().find(Node::is_element)?;
    path(first, &[(NS_P, "nvPr"), (NS_P, "ph")])
}
fn ph_idx(p: Node) -> i64 {
    p.attribute("idx").and_then(py_int).unwrap_or(0)
}
fn ph_type<'a>(p: Node<'a, '_>) -> &'a str {
    p.attribute("type").unwrap_or("obj")
}

#[derive(Clone, Copy)]
enum Dim {
    X,
    Y,
    Cx,
    Cy,
}
/// `ST_Coordinate`: EMU, or a universal measure such as `1in`.
fn coordinate(s: &str) -> Option<i64> {
    if s.contains(['i', 'm', 'p']) {
        let (num, unit) = s.split_at(s.len().checked_sub(2)?);
        let k = match unit {
            "cm" => 360000.,
            "in" => 914400.,
            "mm" => 36000.,
            "pc" | "pi" => 152400.,
            "pt" => 12700.,
            _ => return None,
        };
        return Some((py_float(num)? * k) as i64);
    }
    py_int(s)
}
/// The directly applied value: `Err` where python-pptx raises.
fn own(n: Node, tag: Tag, d: Dim) -> Result<Option<i64>, ()> {
    let xfrm = match tag {
        Tag::Sp | Tag::Cxn | Tag::Pic => {
            path(n, &[(NS_P, "spPr")]).ok_or(())?;
            path(n, &[(NS_P, "spPr"), (NS_A, "xfrm")])
        }
        Tag::GrpSp => path(n, &[(NS_P, "grpSpPr"), (NS_A, "xfrm")]),
        Tag::Frame => path(n, &[(NS_P, "xfrm")]),
        Tag::ContentPart => return Err(()),
    };
    let Some(xfrm) = xfrm else { return Ok(None) };
    let (el, a) = match d {
        Dim::X => ("off", "x"),
        Dim::Y => ("off", "y"),
        Dim::Cx => ("ext", "cx"),
        Dim::Cy => ("ext", "cy"),
    };
    let Some(e) = child(xfrm, NS_A, el) else {
        return Ok(None);
    };
    let v = e.attribute(a).ok_or(())?;
    coordinate(v).map(Some).ok_or(())
}
/// The placeholder types a layout placeholder inherits from on the master.
fn master_type(t: &str) -> Option<&'static str> {
    Some(match t {
        "body" | "chart" | "clipArt" | "dgm" | "media" | "obj" | "pic" | "subTitle" | "tbl" => {
            "body"
        }
        "ctrTitle" | "title" => "title",
        "dt" => "dt",
        "ftr" => "ftr",
        "sldNum" => "sldNum",
        _ => return None,
    })
}
/// Shapes of a slide, layout or master that carry a placeholder.
fn placeholders<'a, 'd>(root: Node<'a, 'd>) -> Vec<Node<'a, 'd>> {
    path(root, &[(NS_P, "cSld"), (NS_P, "spTree")])
        .map(|t| {
            t.children()
                .filter(|c| tag(*c).is_some() && ph(*c).is_some())
                .collect()
        })
        .unwrap_or_default()
}

struct SlideCtx<'a, 'd> {
    part: String,
    layout: Option<Node<'a, 'd>>,
    master: Option<Node<'a, 'd>>,
}
impl<'a, 'd> SlideCtx<'a, 'd> {
    fn layout_ph(&self, idx: i64) -> Option<Node<'a, 'd>> {
        placeholders(self.layout?)
            .into_iter()
            .find(|n| ph(*n).is_some_and(|p| ph_idx(p) == idx))
    }
    /// The effective value: placeholders inherit from the layout and master.
    fn dim(&self, s: Shape, d: Dim) -> Result<Option<i64>, ()> {
        if let Some(v) = own(s.n, s.tag, d)? {
            return Ok(Some(v));
        }
        let Some(p) = ph(s.n).filter(|_| s.slide_level && matches!(s.tag, Tag::Sp | Tag::Pic))
        else {
            return Ok(None);
        };
        let Some(l) = self.layout_ph(ph_idx(p)) else {
            return Ok(None);
        };
        let ltag = tag(l).ok_or(())?;
        if let Some(v) = own(l, ltag, d)? {
            return Ok(Some(v));
        }
        if ltag != Tag::Sp {
            return Ok(None);
        }
        let want = master_type(ph_type(ph(l).unwrap())).ok_or(())?;
        let Some(master) = self.master else {
            return Ok(None);
        };
        for m in placeholders(master) {
            if tag(m) != Some(Tag::Sp) {
                return Err(());
            }
            if ph_type(ph(m).unwrap()) == want {
                return own(m, Tag::Sp, d);
            }
        }
        Ok(None)
    }
    fn position(&self, s: Shape, d: Dim) -> Option<i64> {
        self.dim(s, d).ok().flatten()
    }
    /// `_generate_prov`'s box, in slide coordinates.
    fn bbox(&self, s: Shape, size: (f64, f64)) -> [f64; 4] {
        let g = [Dim::X, Dim::Y, Dim::Cx, Dim::Cy].map(|d| self.position(s, d));
        let [Some(l), Some(t), Some(w), Some(h)] = g else {
            return [0., 0., size.0, size.1];
        };
        let (mut l, mut t) = (l as f64, t as f64);
        let (mut r, mut b) = (l + w as f64, t + h as f64);
        let mut parent = shape_parent(s.n);
        while let Some(p) = parent.filter(|p| is(*p, NS_P, "grpSp")) {
            if let Some(x) = path(p, &[(NS_P, "grpSpPr"), (NS_A, "xfrm")]) {
                let get = |e: &str, a: &str| {
                    child(x, NS_A, e)
                        .and_then(|e| e.attribute(a))
                        .and_then(py_int)
                };
                if let (
                    Some(ox),
                    Some(oy),
                    Some(ex),
                    Some(ey),
                    Some(cx),
                    Some(cy),
                    Some(cw),
                    Some(chh),
                ) = (
                    get("off", "x"),
                    get("off", "y"),
                    get("ext", "cx"),
                    get("ext", "cy"),
                    get("chOff", "x"),
                    get("chOff", "y"),
                    get("chExt", "cx"),
                    get("chExt", "cy"),
                ) {
                    let (ox, oy, ex, ey) = (ox as f64, oy as f64, ex as f64, ey as f64);
                    let sx = if cw != 0 { ex / cw as f64 } else { 1. };
                    let sy = if chh != 0 { ey / chh as f64 } else { 1. };
                    l = ox + (l - cx as f64) * sx;
                    r = ox + (r - cx as f64) * sx;
                    t = oy + (t - cy as f64) * sy;
                    b = oy + (b - cy as f64) * sy;
                    if matches!(x.attribute("flipH"), Some("1" | "true")) {
                        (l, r) = (2. * ox + ex - r, 2. * ox + ex - l);
                    }
                    if matches!(x.attribute("flipV"), Some("1" | "true")) {
                        (t, b) = (2. * oy + ey - b, 2. * oy + ey - t);
                    }
                }
            }
            parent = shape_parent(p);
        }
        [l, t, r, b]
    }
}
/// The parent of a shape, past an `mc:AlternateContent` around it.
fn shape_parent<'a, 'd>(n: Node<'a, 'd>) -> Option<Node<'a, 'd>> {
    let mut p = n.parent_element();
    while let Some(q) = p.filter(|q| is(*q, NS_MC, "Choice") || is(*q, NS_MC, "AlternateContent")) {
        p = q.parent_element();
    }
    p
}
/// The graphic frame of an Office 2016 chart in `mc:AlternateContent`.
fn chartex_frame<'a, 'd>(ac: Node<'a, 'd>) -> Option<Node<'a, 'd>> {
    kids(ac, NS_MC, "Choice")
        .flat_map(|c| kids(c, NS_P, "graphicFrame"))
        .find(|f| chartex_chart(*f).is_some())
}
fn chartex_chart<'a, 'd>(f: Node<'a, 'd>) -> Option<Node<'a, 'd>> {
    path(
        f,
        &[(NS_A, "graphic"), (NS_A, "graphicData"), (NS_CX, "chart")],
    )
}
/// `_with_chartex_frames`: the shapes of a slide or group, in tree order.
fn members<'a, 'd>(container: Node<'a, 'd>, slide_level: bool) -> Vec<Shape<'a, 'd>> {
    let mut out = vec![];
    for c in container.children() {
        if let Some(t) = tag(c) {
            out.push(Shape {
                n: c,
                tag: t,
                slide_level,
            });
        } else if is(c, NS_MC, "AlternateContent")
            && let Some(f) = chartex_frame(c)
        {
            out.push(Shape {
                n: f,
                tag: Tag::Frame,
                slide_level: false,
            });
        }
    }
    out
}

// ---------------------------------------------------------------- text

#[derive(Clone, PartialEq, Debug)]
enum Frag {
    Text(String),
    Formula(String),
}
fn paragraph_elements<'a, 'd>(el: Node<'a, 'd>, out: &mut Vec<Node<'a, 'd>>) {
    for c in el.children().filter(Node::is_element) {
        if is(c, NS_MC, "AlternateContent") {
            let mut branch = child(c, NS_MC, "Fallback");
            for choice in kids(c, NS_MC, "Choice") {
                let req: Vec<&str> = choice
                    .attribute("Requires")
                    .unwrap_or("")
                    .split_whitespace()
                    .collect();
                if !req.is_empty()
                    && req.iter().all(|p| {
                        matches!(choice.lookup_namespace_uri(Some(p)), Some(NS_M | NS_A14))
                    })
                {
                    branch = Some(choice);
                    break;
                }
            }
            if let Some(b) = branch {
                paragraph_elements(b, out)
            }
        } else if is(c, NS_A14, "m") || is(c, NS_M, "oMathPara") {
            paragraph_elements(c, out)
        } else if is(c, NS_A, "r")
            || is(c, NS_A, "br")
            || is(c, NS_A, "fld")
            || is(c, NS_M, "oMath")
        {
            out.push(c)
        }
    }
}
fn t_text<'a>(n: Node<'a, '_>) -> &'a str {
    child(n, NS_A, "t").and_then(|t| t.text()).unwrap_or("")
}
fn fragments(p: Node) -> Vec<Frag> {
    let mut els = vec![];
    paragraph_elements(p, &mut els);
    let mut out = vec![];
    let mut text = String::new();
    for c in els {
        if is(c, NS_M, "oMath") {
            if !text.is_empty() {
                out.push(Frag::Text(std::mem::take(&mut text)));
            }
            let eq = py_strip(&omml_latex(c)).to_owned();
            if !eq.is_empty() {
                out.push(Frag::Formula(eq));
            }
        } else if is(c, NS_A, "br") {
            text.push(' ');
        } else {
            text += t_text(c);
        }
    }
    if !text.is_empty() {
        out.push(Frag::Text(text));
    }
    out
}
/// `trim_run_edges` over the fragments; formulas are not trimmed.
fn trim_edges(f: &[Frag]) -> Vec<Frag> {
    let mut v = f.to_vec();
    let lstrip = |s: &str| s.trim_start_matches(crate::pyhtml::py_space).to_owned();
    let rstrip = |s: &str| s.trim_end_matches(crate::pyhtml::py_space).to_owned();
    let mut start = 0;
    while start < v.len() {
        let Frag::Text(t) = &v[start] else { break };
        let h = lstrip(t);
        if !h.is_empty() {
            v[start] = Frag::Text(h);
            break;
        }
        start += 1;
    }
    let mut end = v.len();
    while end > start {
        let Frag::Text(t) = &v[end - 1] else { break };
        let h = rstrip(t);
        if !h.is_empty() {
            v[end - 1] = Frag::Text(h);
            break;
        }
        end -= 1;
    }
    v[start..end]
        .iter()
        .filter(|f| !matches!(f, Frag::Text(t) if t.is_empty()))
        .cloned()
        .collect()
}
/// python-pptx's `_Paragraph.text`: runs and fields, a line break as `\v`.
fn paragraph_text(p: Node) -> String {
    p.children()
        .filter_map(|c| {
            if is(c, NS_A, "r") || is(c, NS_A, "fld") {
                Some(t_text(c))
            } else if is(c, NS_A, "br") {
                Some("\u{b}")
            } else {
                None
            }
        })
        .collect()
}
/// `TextFrame.text`.
fn frame_text(tx_body: Option<Node>) -> String {
    tx_body
        .map(|b| {
            kids(b, NS_A, "p")
                .map(paragraph_text)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// `(is_list, kind, detail)` of a paragraph properties node.
type Bullet<'a> = (Option<bool>, Option<&'static str>, Option<&'a str>);
fn bullet<'a>(ppr: Option<Node<'a, '_>>) -> Bullet<'a> {
    let Some(p) = ppr else {
        return (None, None, None);
    };
    if child(p, NS_A, "buNone").is_some() {
        return (Some(false), Some("buNone"), None);
    }
    if let Some(c) = child(p, NS_A, "buChar") {
        return (Some(true), Some("buChar"), c.attribute("char"));
    }
    if let Some(c) = child(p, NS_A, "buAutoNum") {
        return (Some(true), Some("buAutoNum"), c.attribute("type"));
    }
    if child(p, NS_A, "buBlip").is_some() {
        return (Some(true), Some("buBlip"), Some("image"));
    }
    (None, None, None)
}
fn level_ppr<'a, 'd>(lst: Option<Node<'a, 'd>>, lvl: i64) -> Option<Node<'a, 'd>> {
    let name = format!("lvl{}pPr", lvl + 1);
    lst?.children().find(|c| {
        c.is_element() && c.tag_name().namespace() == Some(NS_A) && c.tag_name().name() == name
    })
}
fn body_bullet<'a>(tx: Option<Node<'a, '_>>, lvl: i64) -> Bullet<'a> {
    let Some(tx) = tx else {
        return (None, None, None);
    };
    bullet(level_ppr(child(tx, NS_A, "lstStyle"), lvl))
}
fn paragraph_level(p: Node) -> i64 {
    child(p, NS_A, "pPr")
        .and_then(|x| x.attribute("lvl"))
        .and_then(py_int)
        .unwrap_or(0)
}
fn first_tx_body<'a, 'd>(n: Node<'a, 'd>) -> Option<Node<'a, 'd>> {
    desc(n, NS_P, "txBody").next()
}

// ---------------------------------------------------------------- images

/// What Pillow and python-pptx make of a picture: a raster image, a metafile
/// that only LibreOffice can draw, or nothing.
enum Picture {
    Image(V),
    Metafile,
}
fn decode_picture(bytes: &[u8]) -> Option<Picture> {
    let placeable = bytes.starts_with(&[0xd7, 0xcd, 0xc6, 0x9a, 0, 0]);
    let emf = bytes.starts_with(&[1, 0, 0, 0]) && bytes.get(40..44) == Some(b" EMF");
    if placeable || emf {
        // Docling rasterizes these with LibreOffice, outside the converter.
        return Some(Picture::Metafile);
    }
    let img = image::load_from_memory(bytes).ok()?;
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(Picture::Image(json!({
        "mimetype": "image/png", "dpi": 72,
        "size": {"width": img.width() as f64, "height": img.height() as f64},
        "uri": format!("data:image/png;base64,{}", STANDARD.encode(png.into_inner())),
    })))
}

// ---------------------------------------------------------------- the backend

struct OpenList {
    group: String,
    level: i64,
    counter: i64,
    last_item: Option<String>,
}

struct Backend<'p, 'd> {
    pkg: &'p Pkg<'d>,
    doc: Doc,
    notes_in_body: bool,
}

fn int_to_letter(v: i64) -> String {
    if v <= 0 {
        return v.to_string();
    }
    let c = (b'a' + ((v - 1) % 26) as u8) as char;
    c.to_string().repeat(((v - 1) / 26 + 1) as usize)
}
fn int_to_roman(v: i64) -> String {
    if v <= 0 {
        return v.to_string();
    }
    let table = [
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
    for (a, sym) in table {
        s += &sym.repeat((rem / a) as usize);
        rem %= a;
    }
    s
}
fn auto_number_marker(v: i64, scheme: Option<&str>) -> String {
    let s = scheme.unwrap_or("");
    for counter in ["alphaLc", "alphaUc", "romanLc", "romanUc"] {
        if let Some(punct) = s.strip_prefix(counter) {
            let (pre, post) = match punct {
                "ParenBoth" => ("(", ")"),
                "ParenR" => ("", ")"),
                "Period" => ("", "."),
                _ => continue,
            };
            let n = match counter {
                "alphaLc" => int_to_letter(v),
                "alphaUc" => int_to_letter(v).to_uppercase(),
                "romanLc" => int_to_roman(v).to_lowercase(),
                _ => int_to_roman(v),
            };
            return format!("{pre}{n}{post}");
        }
    }
    format!("{v}.")
}

/// `_declared_span`.
fn declared_span(v: Option<&str>, limit: usize) -> usize {
    let Some(v) = v else { return 1 };
    let d = py_strip(v);
    if d.is_empty() || !d.bytes().all(|b| b.is_ascii_digit()) {
        return 1;
    }
    if d.trim_start_matches('0').len() > limit.to_string().len() {
        return limit.max(1);
    }
    d.parse::<usize>().unwrap_or(1).min(limit).max(1)
}

impl<'p, 'd> Backend<'p, 'd> {
    #[allow(clippy::too_many_arguments)]
    fn handle_shape(
        &mut self,
        ctx: &SlideCtx<'p, 'd>,
        s: Shape<'p, 'd>,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        let hidden =
            s.n.children()
                .filter(Node::is_element)
                .filter_map(|c| child(c, NS_P, "cNvPr"))
                .find_map(|c| c.attribute("hidden"))
                .is_some_and(|h| matches!(h, "1" | "true"));
        if !hidden {
            self.shape_content(ctx, s, slide, page, size);
            return;
        }
        let known: HashSet<String> = self.doc.subtree(slide).into_iter().collect();
        self.shape_content(ctx, s, slide, page, size);
        for r in self.doc.subtree(slide) {
            if !known.contains(&r) {
                let n = self.doc.node(&r);
                if n["content_layer"] == "body" {
                    n["content_layer"] = json!("invisible");
                }
            }
        }
    }

    fn shape_content(
        &mut self,
        ctx: &SlideCtx<'p, 'd>,
        s: Shape<'p, 'd>,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        if s.tag == Tag::GrpSp {
            for g in order(ctx, members(s.n, false)) {
                self.handle_shape(ctx, g, slide, page, size);
            }
        }
        if s.tag == Tag::Frame {
            let data = path(s.n, &[(NS_A, "graphic"), (NS_A, "graphicData")]);
            let uri = data.and_then(|d| d.attribute("uri"));
            if uri == Some(URI_TABLE) {
                self.table(ctx, s, data.unwrap(), slide, page, size);
            }
            if uri == Some(URI_CHART) {
                self.chart(ctx, s, data.unwrap(), slide, page, size);
            }
            if let Some(cx) = chartex_chart(s.n) {
                self.chartex(ctx, s, cx, slide, page, size);
            }
        }
        if s.tag == Tag::Pic {
            let rid = path(s.n, &[(NS_P, "blipFill"), (NS_A, "blip")])
                .and_then(|b| attr_ns(b, NS_R, "embed"));
            self.picture(ctx, s, rid, slide, page, size);
        }
        if s.tag != Tag::Sp {
            return;
        }
        if let Some(blip) = path(s.n, &[(NS_P, "spPr"), (NS_A, "blipFill"), (NS_A, "blip")])
            && let Some(rid) = attr_ns(blip, NS_R, "embed").filter(|r| !r.is_empty())
        {
            self.picture(ctx, s, Some(rid), slide, page, size);
        }
        let tx = child(s.n, NS_P, "txBody");
        let paragraphs: Vec<Node> = tx.map(|t| kids(t, NS_A, "p").collect()).unwrap_or_default();
        if py_strip(&frame_text(tx)).is_empty()
            && !paragraphs.iter().any(|p| {
                fragments(*p).iter().any(|f| match f {
                    Frag::Formula(_) => true,
                    Frag::Text(t) => !py_strip(t).is_empty(),
                })
            })
        {
            return;
        }
        let first = self.doc.texts.len();
        self.text_elements(ctx, s, &paragraphs, slide, page, size);
        if let Some(link) = self.shape_hyperlink(ctx, s) {
            for t in &mut self.doc.texts[first..] {
                if t.get("hyperlink").is_none_or(V::is_null) {
                    t["hyperlink"] = json!(link);
                }
            }
        }
    }

    fn shape_hyperlink(&self, ctx: &SlideCtx, s: Shape) -> Option<String> {
        let nv = s.n.children().find(Node::is_element)?;
        let h = path(nv, &[(NS_P, "cNvPr"), (NS_A, "hlinkClick")])?;
        let action = h.attribute("action");
        let verb = action.map(|a| a.split('?').next().unwrap().get(11..).unwrap_or(""));
        if !matches!(verb, None | Some("hlinkfile")) {
            return None;
        }
        let rid = attr_ns(h, NS_R, "id").filter(|r| !r.is_empty())?;
        let rel = self.pkg.rel(&ctx.part, rid)?;
        let address = if rel.external {
            rel.target
        } else {
            relpath(&rel.target, ctx.part.rsplit_once('/').map_or("", |p| p.0))
        };
        if address.is_empty() {
            return None;
        }
        match crate::dochtml::url_scheme(&address) {
            Err(()) => None,
            Ok(None) => Some(crate::dochtml::posix_path(&address)),
            Ok(Some(scheme)) => crate::dochtml::valid_url(&address, &scheme).then_some(address),
        }
    }

    /// `_get_effective_list_marker`.
    fn marker<'a>(&self, ctx: &SlideCtx<'a, 'd>, s: Shape<'a, 'd>, p: Node<'a, 'd>) -> Bullet<'a> {
        let lvl = paragraph_level(p);
        let b = bullet(child(p, NS_A, "pPr"));
        if b.0.is_some() {
            return b;
        }
        let b = body_bullet(first_tx_body(s.n), lvl);
        if b.0.is_some() {
            return b;
        }
        if let Some(ph) = ph(s.n)
            && let Some(lph) = ctx.layout_ph(ph_idx(ph))
        {
            let b = body_bullet(first_tx_body(lph), lvl);
            if b.0.is_some() {
                return b;
            }
            if let Some(master) = ctx.master {
                let styles = desc(master, NS_P, "txStyles").next();
                let style = styles.and_then(|st| match ph_type(ph) {
                    "body" | "obj" => child(st, NS_P, "bodyStyle"),
                    "title" => child(st, NS_P, "titleStyle"),
                    _ => child(st, NS_P, "otherStyle"),
                });
                let name = format!("lvl{}pPr", lvl + 1);
                let lvl_ppr = style.and_then(|st| {
                    st.descendants().skip(1).find(|c| {
                        c.is_element()
                            && c.tag_name().namespace() == Some(NS_A)
                            && c.tag_name().name() == name
                    })
                });
                let b = bullet(lvl_ppr);
                if matches!(b.1, Some("buChar" | "buAutoNum" | "buBlip")) {
                    return (Some(true), b.1, b.2);
                }
                if b.0.is_some() {
                    return b;
                }
            }
        }
        (None, None, None)
    }

    /// `_is_list_item`: `(is_list, numbered, scheme)`.
    fn is_list<'a>(
        &self,
        ctx: &SlideCtx<'a, 'd>,
        s: Shape<'a, 'd>,
        p: Node<'a, 'd>,
    ) -> (bool, bool, Option<&'a str>) {
        let (is_list, kind, detail) = self.marker(ctx, s, p);
        if is_list == Some(true) || matches!(kind, Some("buChar" | "buAutoNum" | "buBlip")) {
            return match kind {
                Some("buAutoNum") => (true, true, detail),
                _ => (true, false, None),
            };
        }
        if is_list == Some(false) {
            return (false, false, None);
        }
        // python-pptx's paragraph.level: an `ST_TextIndentLevelType` from 0 to 8.
        let level = child(p, NS_A, "pPr")
            .and_then(|x| x.attribute("lvl"))
            .and_then(py_int)
            .unwrap_or(0);
        (level > 0, false, None)
    }

    fn text_elements<'a>(
        &mut self,
        ctx: &SlideCtx<'a, 'd>,
        s: Shape<'a, 'd>,
        paragraphs: &[Node<'a, 'd>],
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) where
        'p: 'a,
    {
        let mut open: Vec<OpenList> = vec![];
        let ph = ph(s.n);
        let layer = if ph.is_some_and(|p| matches!(ph_type(p), "ftr" | "dt" | "sldNum")) {
            "furniture"
        } else {
            "body"
        };
        let bbox = ctx.bbox(s, size);
        for &p in paragraphs {
            let (list, numbered, scheme) = self.is_list(ctx, s, p);
            let frags = fragments(p);
            let p_text: String = frags
                .iter()
                .map(|f| match f {
                    Frag::Text(t) | Frag::Formula(t) => t.as_str(),
                })
                .collect();
            let has_eq = frags.iter().any(|f| matches!(f, Frag::Formula(_)));
            if list {
                let level = paragraph_level(p);
                while open.len() > 1 && open.last().unwrap().level > level {
                    open.pop();
                }
                if open.is_empty() {
                    let g = self.doc.group(slide, "list", "list", layer);
                    open.push(OpenList {
                        group: g,
                        level,
                        counter: 0,
                        last_item: None,
                    });
                } else if level > open.last().unwrap().level {
                    let parent = open
                        .last()
                        .unwrap()
                        .last_item
                        .clone()
                        .unwrap_or(slide.to_owned());
                    let g = self.doc.group(&parent, "list", "list", layer);
                    open.push(OpenList {
                        group: g,
                        level,
                        counter: 0,
                        last_item: None,
                    });
                }
                let cur = open.last_mut().unwrap();
                let mut marker = String::new();
                if numbered {
                    if cur.counter == 0 {
                        let start = child(p, NS_A, "pPr")
                            .and_then(|x| child(x, NS_A, "buAutoNum"))
                            .and_then(|b| b.attribute("startAt"))
                            .map_or(1, |v| {
                                v.parse::<i64>()
                                    .ok()
                                    .filter(|v| (1..=32767).contains(v))
                                    .unwrap_or(1)
                            });
                        cur.counter = start - 1;
                    }
                    cur.counter += 1;
                    marker = auto_number_marker(cur.counter, scheme);
                }
                let group = cur.group.clone();
                let text = if has_eq { "" } else { p_text.as_str() };
                let item = self.doc.add(
                    "texts",
                    &group,
                    json!({"label": "list_item", "text": text, "orig": text,
                           "prov": prov(page, bbox, &p_text), "enumerated": numbered, "marker": marker}),
                    layer,
                );
                open.last_mut().unwrap().last_item = Some(item.clone());
                if has_eq {
                    let g = self.doc.group(&item, "inline", "group", layer);
                    self.add_frags(&g, &trim_edges(&frags), page, bbox, layer);
                }
            } else {
                open.clear();
                let label = if ph.is_some_and(|p| matches!(ph_type(p), "ctrTitle" | "title")) {
                    "title"
                } else {
                    "paragraph"
                };
                if has_eq {
                    let has_text = frags
                        .iter()
                        .any(|f| matches!(f, Frag::Text(t) if !py_strip(t).is_empty()));
                    let mut parent = slide.to_owned();
                    if has_text && label == "title" {
                        parent = self
                            .doc
                            .text(slide, label, "", prov(page, bbox, &p_text), "body");
                    }
                    if has_text {
                        parent = self.doc.group(&parent, "inline", "group", layer);
                    }
                    let frags: Vec<Frag> = trim_edges(&frags)
                        .into_iter()
                        .filter(|f| has_text || matches!(f, Frag::Formula(_)))
                        .collect();
                    self.add_frags(&parent, &frags, page, bbox, layer);
                } else {
                    self.doc
                        .text(slide, label, &p_text, prov(page, bbox, &p_text), layer);
                }
            }
        }
    }
    fn add_frags(
        &mut self,
        parent: &str,
        frags: &[Frag],
        page: usize,
        bbox: [f64; 4],
        layer: &str,
    ) {
        for f in frags {
            let (label, t) = match f {
                Frag::Text(t) => ("text", t),
                Frag::Formula(t) => ("formula", t),
            };
            self.doc.text(parent, label, t, prov(page, bbox, t), layer);
        }
    }

    fn picture(
        &mut self,
        ctx: &SlideCtx,
        s: Shape,
        rid: Option<&str>,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        let Some(rid) = rid else { return };
        let Some(rel) = self.pkg.rel(&ctx.part, rid).filter(|r| !r.external) else {
            return;
        };
        if !self
            .pkg
            .content_type(&rel.target)
            .is_some_and(|t| IMAGE_TYPES.contains(&t))
        {
            return;
        }
        let Some(bytes) = self.pkg.blob(&rel.target) else {
            return;
        };
        let Some(pic) = decode_picture(&bytes) else {
            return;
        };
        let image = match pic {
            Picture::Image(v) => v,
            Picture::Metafile => V::Null,
        };
        let p = prov(page, ctx.bbox(s, size), "");
        if s.tag == Tag::Pic
            && let Some((kind, mime, uri)) = self.media(ctx, s)
        {
            let mut item = json!({"label": "track", "prov": p, "captions": [], "references": [],
                                  "footnotes": [], "image": image});
            item[kind] = json!({"mimetype": mime, "uri": uri});
            self.doc.add("tracks", slide, item, "body");
            return;
        }
        self.doc.add(
            "pictures",
            slide,
            json!({"label": "picture", "prov": p, "captions": [], "references": [],
                   "footnotes": [], "annotations": [], "image": image}),
            "body",
        );
    }

    /// `_media_of`: the video or audio file a picture shape plays.
    fn media(&self, ctx: &SlideCtx, s: Shape) -> Option<(&'static str, String, String)> {
        let nvpr = path(s.n, &[(NS_P, "nvPicPr"), (NS_P, "nvPr")])?;
        let file = nvpr.children().find(|c| {
            c.is_element()
                && c.tag_name().namespace() == Some(NS_A)
                && matches!(
                    c.tag_name().name(),
                    "videoFile" | "quickTimeFile" | "audioFile" | "wavAudioFile"
                )
        })?;
        let kind = if matches!(file.tag_name().name(), "videoFile" | "quickTimeFile") {
            "video"
        } else {
            "audio"
        };
        let rels = self.pkg.rels(&ctx.part);
        let rel = desc(s.n, NS_P14, "media")
            .chain(std::iter::once(file))
            .flat_map(|e| [attr_ns(e, NS_R, "embed"), attr_ns(e, NS_R, "link")])
            .flatten()
            .find_map(|id| rels.iter().find(|r| r.id == id))?;
        let location = rel.target.clone();
        let path = location
            .split_once("://")
            .map_or(location.as_str(), |(_, rest)| {
                rest.find('/').map_or("", |i| &rest[i..])
            });
        let path = path
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .replace('\\', "/");
        let name = path.rsplit('/').next().unwrap_or("");
        let ext = name
            .rsplit_once('.')
            .filter(|(stem, _)| !stem.is_empty())
            .map_or(String::new(), |(_, e)| e.to_lowercase());
        let mut mime = match ext.as_str() {
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "aac" => "audio/aac",
            "ogg" | "opus" => "audio/ogg",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            "wma" => "audio/x-ms-wma",
            "aiff" | "aif" => "audio/x-aiff",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            "mkv" => "video/x-matroska",
            "mov" => "video/quicktime",
            "m4v" => "video/x-m4v",
            "wmv" => "video/x-ms-wmv",
            "asf" => "video/x-ms-asf",
            "avi" => "video/x-msvideo",
            "mpg" | "mpeg" => "video/mpeg",
            "flv" => "video/x-flv",
            _ => return None,
        };
        if kind == "audio" && mime == "video/mp4" {
            mime = "audio/mp4";
        }
        if !mime.starts_with(kind) {
            return None;
        }
        Some((kind, mime.to_owned(), location))
    }

    fn table(
        &mut self,
        ctx: &SlideCtx,
        s: Shape,
        data: Node,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        let Some(tbl) = child(data, NS_A, "tbl") else {
            return;
        };
        let rows: Vec<Vec<Node>> = kids(tbl, NS_A, "tr")
            .map(|tr| kids(tr, NS_A, "tc").collect())
            .collect();
        let num_rows = rows.len();
        let num_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut cells = vec![];
        for (r, row) in rows.iter().enumerate() {
            for (c, tc) in row.iter().enumerate() {
                let text = py_strip(&frame_text(child(*tc, NS_A, "txBody"))).to_owned();
                if text.is_empty() {
                    continue;
                }
                let rs = declared_span(tc.attribute("rowSpan"), MAX_ROWSPAN.min(num_rows - r));
                let cs = declared_span(tc.attribute("gridSpan"), MAX_COLSPAN.min(num_cols - c));
                cells.push(cell_json(&text, r, c, rs, cs, r == 0, false));
            }
        }
        if cells.is_empty() {
            return;
        }
        self.doc.add(
            "tables",
            slide,
            json!({"label": "table", "prov": prov(page, ctx.bbox(s, size), ""), "captions": [],
                   "references": [], "footnotes": [], "annotations": [],
                   "data": {"num_rows": num_rows, "num_cols": num_cols, "table_cells": cells}}),
            "body",
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn chart_picture(
        &mut self,
        ctx: &SlideCtx,
        s: Shape,
        content: ChartContent,
        image: V,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        let bbox = ctx.bbox(s, size);
        let caption = content.title.as_ref().map(|t| {
            self.doc
                .text(slide, "caption", t, prov(page, bbox, t), "body")
        });
        let mut meta = json!({"classification": {"predictions":
            content.labels.iter().map(|l| json!({"class_name": l})).collect::<Vec<_>>()}});
        if let Some(t) = content.table {
            meta["tabular_chart"] = json!({"chart_data": t});
        }
        self.doc.add(
            "pictures",
            slide,
            json!({"label": "picture", "prov": prov(page, bbox, ""),
                   "captions": caption.map(|c| vec![json!({"$ref": c})]).unwrap_or_default(),
                   "references": [], "footnotes": [], "annotations": [], "image": image, "meta": meta}),
            "body",
        );
    }

    fn chart(
        &mut self,
        ctx: &SlideCtx,
        s: Shape,
        data: Node,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        let Some(rid) = child(data, NS_C, "chart").and_then(|c| attr_ns(c, NS_R, "id")) else {
            return;
        };
        let Some(rel) = self.pkg.rel(&ctx.part, rid).filter(|r| !r.external) else {
            return;
        };
        let Some(space) = self.pkg.root(&rel.target) else {
            return;
        };
        let content = read_chart(space);
        self.chart_picture(ctx, s, content, V::Null, slide, page, size);
    }

    fn chartex(
        &mut self,
        ctx: &SlideCtx,
        s: Shape,
        cx: Node,
        slide: &str,
        page: usize,
        size: (f64, f64),
    ) {
        let rid = attr_ns(cx, NS_R, "id").unwrap_or("");
        let content = self
            .pkg
            .rel(&ctx.part, rid)
            .filter(|r| !r.external)
            .and_then(|r| self.pkg.root(&r.target))
            .map_or_else(
                || ChartContent {
                    labels: vec!["other_chart"],
                    title: None,
                    table: None,
                },
                read_chartex,
            );
        // The picture PowerPoint keeps in mc:Fallback for this chart.
        let mut image = V::Null;
        if let Some(choice) = s.n.parent_element().filter(|c| is(*c, NS_MC, "Choice"))
            && let Some(ac) = choice.parent_element()
            && let Some(blip) = child(ac, NS_MC, "Fallback")
                .and_then(|f| path(f, &[(NS_P, "pic"), (NS_P, "blipFill"), (NS_A, "blip")]))
            && let Some(rid) = attr_ns(blip, NS_R, "embed").filter(|r| !r.is_empty())
            && let Some(rel) = self.pkg.rel(&ctx.part, rid).filter(|r| !r.external)
            && self
                .pkg
                .content_type(&rel.target)
                .is_some_and(|t| IMAGE_TYPES.contains(&t))
            && let Some(bytes) = self.pkg.blob(&rel.target)
            && let Some(Picture::Image(v)) = decode_picture(&bytes)
        {
            image = v;
        }
        self.chart_picture(ctx, s, content, image, slide, page, size);
    }
}

/// `posixpath.relpath(target, start)` on package paths.
fn relpath(target: &str, start: &str) -> String {
    let t: Vec<&str> = target.split('/').filter(|s| !s.is_empty()).collect();
    let s: Vec<&str> = start.split('/').filter(|s| !s.is_empty()).collect();
    let common = t.iter().zip(&s).take_while(|(a, b)| a == b).count();
    let mut out: Vec<&str> = vec![".."; s.len() - common];
    out.extend(&t[common..]);
    if out.is_empty() {
        ".".into()
    } else {
        out.join("/")
    }
}

/// `_iter_shapes_by_position`: rows top to bottom, each left to right.
fn order<'a, 'd>(ctx: &SlideCtx<'a, 'd>, shapes: Vec<Shape<'a, 'd>>) -> Vec<Shape<'a, 'd>> {
    let fallback = i64::MAX;
    let mut entries: Vec<(usize, Shape, i64, i64)> = shapes
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            (
                i,
                s,
                ctx.position(s, Dim::Y).unwrap_or(fallback),
                ctx.position(s, Dim::X).unwrap_or(fallback),
            )
        })
        .collect();
    entries.sort_by_key(|e| (e.2, e.0));
    let mut rows: Vec<Vec<(usize, Shape, i64, i64)>> = vec![];
    let mut prev: Option<i64> = None;
    for e in entries {
        if prev.is_none_or(|p| (e.2 as i128 - p as i128) <= ROW_TOLERANCE as i128) {
            if rows.is_empty() {
                rows.push(vec![]);
            }
            rows.last_mut().unwrap().push(e);
        } else {
            rows.push(vec![e]);
        }
        prev = Some(e.2);
    }
    let mut out = vec![];
    for mut row in rows {
        row.sort_by_key(|e| (e.3, e.0));
        out.extend(row.into_iter().map(|e| e.1));
    }
    out
}

// ---------------------------------------------------------------- charts

pub(crate) struct ChartContent {
    pub labels: Vec<&'static str>,
    pub title: Option<String>,
    pub table: Option<V>,
}

fn chart_label(tag: &str) -> &'static str {
    match tag {
        "barChart" | "bar3DChart" => "bar_chart",
        "lineChart" | "line3DChart" => "line_chart",
        "pieChart" | "pie3DChart" | "doughnutChart" => "pie_chart",
        "scatterChart" => "scatter_chart",
        _ => "other_chart",
    }
}
const PLOT_TAGS: [&str; 16] = [
    "area3DChart",
    "areaChart",
    "bar3DChart",
    "barChart",
    "bubbleChart",
    "doughnutChart",
    "line3DChart",
    "lineChart",
    "ofPieChart",
    "pie3DChart",
    "pieChart",
    "radarChart",
    "scatterChart",
    "stockChart",
    "surface3DChart",
    "surfaceChart",
];

pub(crate) fn max_chart_data_rows(cols: usize) -> usize {
    (MAX_CHART_TABLE_CELLS / cols.max(1))
        .saturating_sub(1)
        .max(1)
}
pub(crate) fn points_to_list(points: &[(i64, String)], max_rows: usize) -> Vec<String> {
    let mut kept: std::collections::BTreeMap<i64, String> = Default::default();
    for (i, t) in points {
        if *i >= 0 && (*i as u64) < max_rows as u64 {
            kept.insert(*i, t.clone());
        }
    }
    let len = kept.keys().next_back().map_or(0, |m| *m as usize + 1);
    let mut v = vec![String::new(); len];
    for (i, t) in kept {
        v[i as usize] = t;
    }
    v
}
/// `build_chart_grid`.
pub(crate) fn chart_grid(
    cats: &[(String, Vec<String>)],
    vals: &[(String, Vec<String>)],
) -> Option<V> {
    let cols: Vec<&(String, Vec<String>)> = cats.iter().chain(vals).collect();
    let mut rows = cols.iter().map(|c| c.1.len()).max().unwrap_or(0);
    if rows == 0 {
        return None;
    }
    while rows > 0
        && !cols
            .iter()
            .any(|c| c.1.get(rows - 1).is_some_and(|v| !v.is_empty()))
    {
        rows -= 1;
    }
    if rows == 0 {
        return None;
    }
    let n = cols.len();
    if (rows + 1) * n > MAX_CHART_TABLE_CELLS {
        rows = max_chart_data_rows(n);
    }
    let mut cells = vec![];
    for (j, c) in cols.iter().enumerate() {
        cells.push(cell_json(&c.0, 0, j, 1, 1, true, false));
    }
    for r in 0..rows {
        for (j, c) in cols.iter().enumerate() {
            let t = c.1.get(r).map_or("", String::as_str);
            cells.push(cell_json(t, r + 1, j, 1, 1, false, j < cats.len()));
        }
    }
    Some(json!({"num_rows": rows + 1, "num_cols": n, "table_cells": cells}))
}
/// `fill_parent_labels` after `build_category_levels`.
pub(crate) fn category_levels(
    levels: Vec<Vec<(i64, String)>>,
    max_rows: usize,
) -> Vec<Vec<String>> {
    let levels: Vec<_> = levels.into_iter().take(MAX_CHART_CATEGORY_LEVELS).collect();
    let mut filled: Vec<Vec<String>> = levels
        .iter()
        .rev()
        .map(|p| points_to_list(p, max_rows))
        .collect();
    fill_parent_labels(&mut filled);
    filled
}
/// `fill_parent_labels`: an empty outer label repeats the one above it.
fn fill_parent_labels(levels: &mut [Vec<String>]) {
    let n = levels.iter().map(Vec::len).max().unwrap_or(0);
    for l in levels.iter_mut() {
        l.resize(n, String::new());
    }
    for row in 1..n {
        let first = levels.iter().position(|l| !l[row].is_empty()).unwrap_or(0);
        for l in &mut levels[..first] {
            l[row] = l[row - 1].clone();
        }
    }
}
fn read_category_levels(cat: Option<Node>, max_rows: usize) -> Vec<Vec<String>> {
    let Some(cat) = cat else { return vec![] };
    let mut levels = vec![];
    for r in kids(cat, NS_C, "multiLvlStrRef") {
        for cache in kids(r, NS_C, "multiLvlStrCache") {
            for lvl in kids(cache, NS_C, "lvl") {
                let mut pts: Vec<(i64, String)> = vec![];
                for pt in kids(lvl, NS_C, "pt") {
                    let Some(i) = py_int(pt.attribute("idx").unwrap_or("0")) else {
                        continue;
                    };
                    let t = child(pt, NS_C, "v")
                        .and_then(|v| v.text())
                        .unwrap_or("")
                        .to_owned();
                    pts.retain(|p| p.0 != i);
                    pts.push((i, t));
                }
                levels.push(pts);
            }
        }
    }
    if levels.is_empty() {
        return vec![];
    }
    category_levels(levels, max_rows)
}
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}
/// `_serial_to_iso`.
pub(crate) fn serial_to_iso(text: &str, date1904: bool) -> String {
    let Some(serial) = py_float(text) else {
        return text.to_owned();
    };
    if !serial.is_finite() || serial < 0. {
        return text.to_owned();
    }
    let epoch = if date1904 {
        days_from_civil(1904, 1, 1)
    } else {
        days_from_civil(1899, 12, 30) + i64::from(serial < 60.)
    };
    let secs = (serial * 86400.).round_ties_even();
    if secs > 86400. * 999_999_999. {
        return text.to_owned();
    }
    let secs = secs as i64;
    let days = epoch + secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    if !(1..=9999).contains(&y) {
        return text.to_owned();
    }
    if rem == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
            rem / 3600,
            rem % 3600 / 60,
            rem % 60
        )
    }
}
/// `_is_date_format`.
pub(crate) fn is_date_format(code: &str) -> bool {
    let c: Vec<char> = code.chars().collect();
    let mut kept = String::new();
    let mut i = 0;
    while i < c.len() {
        let skip = match c[i] {
            '"' => c[i + 1..].iter().position(|&x| x == '"').map(|p| p + 2),
            '\\' if i + 1 < c.len() && c[i + 1] != '\n' => Some(2),
            '[' => c[i + 1..].iter().position(|&x| x == ']').map(|p| p + 2),
            '_' | '*' if i + 1 < c.len() && c[i + 1] != '\n' => Some(2),
            _ => None,
        };
        match skip {
            Some(n) => i += n,
            None => {
                kept.push(c[i]);
                i += 1
            }
        }
    }
    let k = kept.to_lowercase();
    if k.contains('d') || k.contains('y') {
        return true;
    }
    k.contains('m') && !k.contains('h') && !k.contains('s')
}
fn cell_text(v: f64) -> String {
    if v.is_finite() && v.fract() == 0. {
        let s = format!("{v:.0}");
        if s == "-0" { "0".into() } else { s }
    } else {
        py_repr(v)
    }
}
fn rich_paragraph_text(p: Node) -> String {
    paragraph_text(p)
}
fn chart_title(chart: Node) -> Option<String> {
    let title = child(chart, NS_C, "title")?;
    let rich = path(title, &[(NS_C, "tx"), (NS_C, "rich")]);
    let mut text = rich
        .map(|r| {
            py_strip(
                &kids(r, NS_A, "p")
                    .map(rich_paragraph_text)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
            .to_owned()
        })
        .unwrap_or_default();
    if text.is_empty()
        && let Some(sr) = path(title, &[(NS_C, "tx"), (NS_C, "strRef")])
    {
        let s: String = desc(sr, NS_C, "v").filter_map(|v| v.text()).collect();
        text = py_strip(&s).to_owned();
    }
    (!text.is_empty()).then_some(text)
}
fn axis_title(axis: Node) -> String {
    let mut parts = vec![];
    if let Some(rich) = path(axis, &[(NS_C, "title"), (NS_C, "tx"), (NS_C, "rich")]) {
        for p in kids(rich, NS_A, "p") {
            let t: String = desc(p, NS_A, "t").filter_map(|t| t.text()).collect();
            let t = py_strip(&t).to_owned();
            if !t.is_empty() {
                parts.push(t);
            }
        }
    }
    let mut text = parts.join(" ");
    if text.is_empty()
        && let Some(sr) = path(axis, &[(NS_C, "title"), (NS_C, "tx"), (NS_C, "strRef")])
    {
        text = desc(sr, NS_C, "v").filter_map(|v| v.text()).collect();
    }
    py_strip(&text).to_owned()
}
/// `_declared_points`: Err where the backend gives up on the chart data.
fn declared_points(source: Node, texts: Vec<(i64, String)>) -> Result<Vec<(i64, String)>, ()> {
    let Some(count) = desc(source, NS_C, "ptCount").find_map(|c| c.attribute("val")) else {
        return Ok(vec![]);
    };
    let count = py_int(count).ok_or(())?;
    Ok(texts.into_iter().filter(|(i, _)| *i < count).collect())
}
fn pt_idx(pt: Node) -> Result<i64, ()> {
    pt.attribute("idx")
        .and_then(|v| v.parse::<u32>().ok())
        .map(i64::from)
        .ok_or(())
}

fn chart_table(space: Node, chart: Node, plot_area: Node, plots: &[Node]) -> Result<Option<V>, ()> {
    let n_series: usize = plots.iter().map(|p| kids(*p, NS_C, "ser").count()).sum();
    let max_rows = max_chart_data_rows(1 + n_series);
    let mut levels: Vec<Vec<String>> = vec![];
    let mut categories: Vec<String> = vec![];
    let mut corner = String::new();
    let mut columns: Vec<(String, Vec<String>)> = vec![];
    let date1904 = child(chart, NS_C, "date1904")
        .or_else(|| child(space, NS_C, "date1904"))
        .is_some_and(|d| !matches!(d.attribute("val"), Some("0" | "false")));
    for plot in plots {
        let xy = matches!(plot.tag_name().name(), "scatterChart" | "bubbleChart");
        if categories.is_empty() && levels.is_empty() {
            let ids: Vec<&str> = kids(*plot, NS_C, "axId")
                .filter_map(|a| a.attribute("val"))
                .collect();
            let axis = plot_area
                .children()
                .filter(|c| is(*c, NS_C, "catAx") || is(*c, NS_C, "dateAx"))
                .find(|a| {
                    kids(*a, NS_C, "axId")
                        .any(|i| i.attribute("val").is_some_and(|v| ids.contains(&v)))
                });
            let ser = child(*plot, NS_C, "ser");
            levels = read_category_levels(ser.and_then(|s| child(s, NS_C, "cat")), max_rows);
            if levels.is_empty()
                && let Some(ser) = ser
                && let Some(cat) = child(ser, NS_C, "cat")
            {
                let lvl1: Vec<Node> = desc(cat, NS_C, "lvl")
                    .filter(|l| {
                        l.parent_element().and_then(|p| kids(p, NS_C, "lvl").next()) == Some(*l)
                    })
                    .flat_map(|l| kids(l, NS_C, "pt"))
                    .collect();
                let pts = if lvl1.is_empty() {
                    desc(cat, NS_C, "pt").collect()
                } else {
                    lvl1
                };
                let mut texts: Vec<(i64, String)> = vec![];
                for pt in pts {
                    let i = pt_idx(pt)?;
                    let v = child(pt, NS_C, "v").ok_or(())?;
                    texts.retain(|t| t.0 != i);
                    texts.push((i, v.text().unwrap_or("").to_owned()));
                }
                categories = points_to_list(&declared_points(cat, texts)?, max_rows);
                if let Some(axis) = axis {
                    let dates = if is(axis, NS_C, "dateAx") {
                        true
                    } else {
                        let nf = child(axis, NS_C, "numFmt");
                        let code = match nf {
                            Some(nf)
                                if !matches!(nf.attribute("sourceLinked"), Some("1" | "true")) =>
                            {
                                nf.attribute("formatCode").unwrap_or("").to_owned()
                            }
                            _ => desc(cat, NS_C, "numCache")
                                .flat_map(|c| kids(c, NS_C, "formatCode"))
                                .filter_map(|f| f.text())
                                .collect(),
                        };
                        is_date_format(&code)
                    };
                    if dates {
                        categories = categories
                            .iter()
                            .map(|c| serial_to_iso(c, date1904))
                            .collect();
                    }
                }
            }
            corner = axis.map(axis_title).unwrap_or_default();
        }
        let mut sers: Vec<(i64, Node)> = vec![];
        for ser in kids(*plot, NS_C, "ser") {
            let order = child(ser, NS_C, "order")
                .and_then(|o| o.attribute("val"))
                .and_then(|v| v.parse::<u32>().ok())
                .ok_or(())?;
            sers.push((i64::from(order), ser));
        }
        sers.sort_by_key(|s| s.0);
        for (_, ser) in sers {
            let name = child(ser, NS_C, "tx")
                .and_then(|tx| {
                    tx.descendants()
                        .filter(|v| {
                            is(*v, NS_C, "v")
                                && (v.parent_element() == Some(tx)
                                    || v.ancestors().any(|a| {
                                        is(a, NS_C, "strRef") && a.parent_element() == Some(tx)
                                    }))
                        })
                        .find_map(|v| v.text())
                })
                .unwrap_or("")
                .to_owned();
            let source = child(ser, NS_C, if xy { "yVal" } else { "val" });
            let mut values = vec![];
            if let Some(src) = source {
                let mut texts: Vec<(i64, String)> = vec![];
                for pt in desc(src, NS_C, "pt") {
                    let i = pt_idx(pt)?;
                    let v = child(pt, NS_C, "v").ok_or(())?;
                    let f = py_float(v.text().ok_or(())?).ok_or(())?;
                    let t = cell_text(f);
                    if !texts.iter().any(|x| x.0 == i) {
                        texts.push((i, t));
                    }
                }
                values = points_to_list(&declared_points(src, texts)?, max_rows);
            }
            columns.push((name, values));
        }
    }
    if columns.is_empty() {
        return Ok(None);
    }
    if !levels.is_empty() {
        let cats: Vec<(String, Vec<String>)> = levels
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                (
                    if i == 0 {
                        corner.clone()
                    } else {
                        String::new()
                    },
                    l,
                )
            })
            .collect();
        return Ok(chart_grid(&cats, &columns));
    }
    Ok(chart_grid(&[(corner, categories)], &columns))
}

fn read_chart(space: Node) -> ChartContent {
    let chart = child(space, NS_C, "chart");
    let plot_area = chart.and_then(|c| child(c, NS_C, "plotArea"));
    let plots: Vec<Node> = plot_area
        .map(|p| {
            p.children()
                .filter(|c| {
                    c.tag_name().namespace() == Some(NS_C)
                        && PLOT_TAGS.contains(&c.tag_name().name())
                })
                .collect()
        })
        .unwrap_or_default();
    let mut labels: Vec<&'static str> = vec![];
    for p in &plots {
        let l = chart_label(p.tag_name().name());
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    if labels.is_empty() {
        labels.push("other_chart");
    }
    let title = chart.and_then(chart_title);
    let table = match (chart, plot_area) {
        (Some(c), Some(pa)) => chart_table(space, c, pa, &plots).ok().flatten(),
        _ => None,
    };
    ChartContent {
        labels,
        title,
        table,
    }
}

/// OMML to LaTeX (`oMath2Latex`). Not ported yet: an equation gives no text.
fn omml_latex(_n: Node) -> String {
    String::new()
}

fn cx_text(tx: Option<Node>) -> Option<String> {
    let tx = tx?;
    let text = if let Some(v) = path(tx, &[(NS_CX, "txData"), (NS_CX, "v")]) {
        v.text().unwrap_or("").to_owned()
    } else {
        desc(tx, NS_A, "p")
            .map(|p| {
                desc(p, NS_A, "t")
                    .filter_map(|t| t.text())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let t = py_strip(&text);
    (!t.is_empty()).then(|| t.to_owned())
}
fn cx_level(level: Option<Node>, numeric: bool) -> Vec<String> {
    let Some(level) = level else { return vec![] };
    let mut pts: Vec<(i64, String)> = vec![];
    for pt in kids(level, NS_CX, "pt") {
        let it = pt.attribute("idx").unwrap_or("");
        if it.is_empty() || !it.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(i) = it.parse::<i64>() else { continue };
        if i >= MAX_CHART_TABLE_CELLS as i64 {
            continue;
        }
        let text = pt.text().unwrap_or("");
        let t = if numeric {
            match py_float(text) {
                Some(f) if f.is_finite() => cell_text(f),
                _ => text.to_owned(),
            }
        } else {
            text.to_owned()
        };
        pts.retain(|p| p.0 != i);
        pts.push((i, t));
    }
    points_to_list(&pts, usize::MAX)
}
/// `read_chartex`: an Office 2016 chart, such as a waterfall or treemap.
fn read_chartex(space: Node) -> ChartContent {
    let Some(chart) = child(space, NS_CX, "chart") else {
        return ChartContent {
            labels: vec!["other_chart"],
            title: None,
            table: None,
        };
    };
    let series: Vec<Node> = path(chart, &[(NS_CX, "plotArea"), (NS_CX, "plotAreaRegion")])
        .map(|r| kids(r, NS_CX, "series").collect())
        .unwrap_or_default();
    let mut labels: Vec<&'static str> = vec![];
    for s in &series {
        let l = match s.attribute("layoutId").unwrap_or("") {
            "clusteredColumn" | "waterfall" | "funnel" => "bar_chart",
            "paretoLine" => "line_chart",
            "boxWhisker" => "box_plot",
            "sunburst" => "pie_chart",
            "regionMap" => "geographical_map",
            _ => "other_chart",
        };
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    if labels.is_empty() {
        labels.push("other_chart");
    }
    let title = cx_text(path(chart, &[(NS_CX, "title"), (NS_CX, "tx")]));
    let corner = child(chart, NS_CX, "plotArea")
        .and_then(|pa| kids(pa, NS_CX, "axis").find(|a| child(*a, NS_CX, "catScaling").is_some()))
        .map(|a| cx_text(path(a, &[(NS_CX, "title"), (NS_CX, "tx")])).unwrap_or_default())
        .unwrap_or_default();
    let mut data_by_id: HashMap<&str, Node> = HashMap::new();
    for cd in kids(space, NS_CX, "chartData") {
        for d in kids(cd, NS_CX, "data") {
            data_by_id.insert(d.attribute("id").unwrap_or(""), d);
        }
    }
    let mut cats: Option<Vec<(String, Vec<String>)>> = None;
    let mut vals: Vec<(String, Vec<String>)> = vec![];
    for ser in &series {
        let Some(data) = child(*ser, NS_CX, "dataId")
            .and_then(|d| d.attribute("val"))
            .and_then(|v| data_by_id.get(v))
        else {
            continue;
        };
        if cats.is_none() {
            let mut c = vec![];
            for dim in data
                .children()
                .filter(|d| is(*d, NS_CX, "strDim") || is(*d, NS_CX, "numDim"))
            {
                if dim.attribute("type") == Some("cat") {
                    let numeric = is(dim, NS_CX, "numDim");
                    let mut levels: Vec<Vec<String>> = kids(dim, NS_CX, "lvl")
                        .map(|l| cx_level(Some(l), numeric))
                        .collect();
                    levels.reverse();
                    fill_parent_labels(&mut levels);
                    c = levels
                        .into_iter()
                        .enumerate()
                        .map(|(i, l)| {
                            (
                                if i == 0 {
                                    corner.clone()
                                } else {
                                    String::new()
                                },
                                l,
                            )
                        })
                        .collect();
                    break;
                }
            }
            cats = Some(c);
        }
        let name = cx_text(child(*ser, NS_CX, "tx")).unwrap_or_default();
        let dims: Vec<Node> = kids(*data, NS_CX, "numDim")
            .filter(|d| d.attribute("type") != Some("cat"))
            .collect();
        for dim in &dims {
            let header = if dims.len() == 1 {
                name.clone()
            } else {
                format!("{name} ({})", dim.attribute("type").unwrap_or("None"))
            };
            vals.push((header, cx_level(child(*dim, NS_CX, "lvl"), true)));
        }
    }
    ChartContent {
        labels,
        title,
        table: chart_grid(&cats.unwrap_or_default(), &vals),
    }
}

// ---------------------------------------------------------------- slides

pub fn read(d: &mut Document, data: &[u8], options: &Options) -> anyhow::Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    let mut texts: Vec<(String, String)> = vec![];
    for i in 0..zip.len() {
        let name = zip.by_index_raw(i)?.name().to_owned();
        let lower = name.to_lowercase();
        if (lower.ends_with(".xml") || lower.ends_with(".rels"))
            && let Ok(b) = read_member(&mut zip, &name)
            && let Some(s) = decode_xml(b)
        {
            texts.push((name, s));
        }
    }
    let mut xml = HashMap::new();
    for (name, s) in &texts {
        if let Ok(doc) = Xml::parse_with_options(
            s,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        ) {
            xml.insert(name.clone(), doc);
        }
    }
    let mut pkg = Pkg {
        zip: std::cell::RefCell::new(zip),
        xml,
        overrides: HashMap::new(),
        defaults: HashMap::new(),
    };
    if let Some(ct) = pkg.root("[Content_Types].xml") {
        let mut o = HashMap::new();
        let mut df = HashMap::new();
        for c in ct.children() {
            if is(c, NS_CT, "Override")
                && let (Some(n), Some(t)) = (c.attribute("PartName"), c.attribute("ContentType"))
            {
                o.insert(n.to_lowercase(), t.to_owned());
            }
            if is(c, NS_CT, "Default")
                && let (Some(n), Some(t)) = (c.attribute("Extension"), c.attribute("ContentType"))
            {
                df.insert(n.to_lowercase(), t.to_owned());
            }
        }
        pkg.overrides = o;
        pkg.defaults = df;
    }
    let main = pkg
        .rels("")
        .into_iter()
        .find(|r| r.kind == REL_OFFICE && !r.external)
        .map(|r| r.target)
        .ok_or_else(|| Error::Parse("no presentation part".into()))?;
    let pres = pkg
        .root(&main)
        .ok_or_else(|| Error::Parse("unreadable presentation part".into()))?;
    let size = child(pres, NS_P, "sldSz")
        .map(|s| {
            let g = |k| s.attribute(k).and_then(py_int).unwrap_or(0) as f64;
            (g("cx"), g("cy"))
        })
        .unwrap_or((0., 0.));
    let main_rels = pkg.rels(&main);
    let slides: Vec<String> = child(pres, NS_P, "sldIdLst")
        .map(|l| {
            kids(l, NS_P, "sldId")
                .filter_map(|s| {
                    let id = attr_ns(s, NS_R, "id")?;
                    main_rels
                        .iter()
                        .find(|r| r.id == id && !r.external)
                        .map(|r| r.target.clone())
                })
                .collect()
        })
        .unwrap_or_default();
    options.check(Limit::Pages, slides.len() as u64)?;
    let mut authors: HashMap<String, (String, String)> = HashMap::new();
    for r in main_rels
        .iter()
        .filter(|r| r.kind == REL_AUTHORS && !r.external)
    {
        if let Some(root) = pkg.root(&r.target) {
            authors = kids(root, NS_P, "cmAuthor")
                .map(|a| {
                    (
                        a.attribute("id").unwrap_or("").to_owned(),
                        (
                            a.attribute("name").unwrap_or("").to_owned(),
                            a.attribute("initials").unwrap_or("").to_owned(),
                        ),
                    )
                })
                .collect();
        }
    }
    let mut b = Backend {
        pkg: &pkg,
        doc: Doc::default(),
        notes_in_body: options.speaker_notes,
    };
    let mut pages = serde_json::Map::new();
    let total = slides.len();
    for (ind, part) in slides.iter().enumerate() {
        options.check_cancelled()?;
        let page = ind + 1;
        let slide_group = b
            .doc
            .group("#/body", "chapter", &format!("slide-{ind}"), "body");
        pages.insert(
            page.to_string(),
            json!({"page_no": page, "size": {"width": size.0, "height": size.1}}),
        );
        let Some(root) = pkg.root(part) else {
            options.completed(page, total)?;
            continue;
        };
        let layout_part = pkg.related_by(part, "slideLayout");
        let layout = layout_part.as_deref().and_then(|l| pkg.root(l));
        let master = layout_part
            .as_deref()
            .and_then(|l| pkg.related_by(l, "slideMaster"))
            .and_then(|m| pkg.root(&m));
        let ctx = SlideCtx {
            part: part.clone(),
            layout,
            master,
        };
        if let Some(tree) = path(root, &[(NS_P, "cSld"), (NS_P, "spTree")]) {
            for s in order(&ctx, members(tree, true)) {
                b.handle_shape(&ctx, s, &slide_group, page, size);
            }
        }
        // Speaker notes: the text of the notes slide's body placeholder.
        if let Some(notes) = pkg.related_by(part, "notesSlide")
            && let Some(nroot) = pkg.root(&notes)
            && let Some(phn) = placeholders(nroot)
                .into_iter()
                .find(|n| ph(*n).is_some_and(|p| ph_type(p) == "body"))
        {
            let text = frame_text(child(phn, NS_P, "txBody"));
            let text = py_strip(&text);
            if b.notes_in_body && !text.is_empty() {
                // docmill's speaker_notes option: the notes follow the slide
                // under their own heading, one paragraph per line.
                let h = json!({"label": "section_header", "text": "Speaker notes",
                               "orig": "Speaker notes", "level": 1,
                               "prov": prov(page, [0.; 4], "Speaker notes")});
                b.doc.add("texts", &slide_group, h, "body");
                for line in text.split(['\n', '\u{b}']).map(py_strip) {
                    if !line.is_empty() {
                        b.doc.text(
                            &slide_group,
                            "text",
                            line,
                            prov(page, [0.; 4], line),
                            "body",
                        );
                    }
                }
            } else if !text.is_empty() {
                b.doc.text(
                    &slide_group,
                    "text",
                    text,
                    prov(page, [0.; 4], text),
                    "notes",
                );
            }
        }
        // Comments, in the notes layer.
        for r in pkg
            .rels(part)
            .into_iter()
            .filter(|r| r.kind == REL_COMMENTS && !r.external)
        {
            let Some(croot) = pkg.root(&r.target) else {
                continue;
            };
            for cm in kids(croot, NS_P, "cm") {
                let raw = child(cm, NS_P, "text")
                    .and_then(|t| t.text())
                    .map(py_strip)
                    .unwrap_or("");
                if raw.is_empty() {
                    continue;
                }
                let (name, initials) = authors
                    .get(cm.attribute("authorId").unwrap_or(""))
                    .cloned()
                    .unwrap_or_default();
                let mut meta = vec![];
                if !name.is_empty() {
                    let mut a = format!("author: {name}");
                    if !initials.is_empty() {
                        a += &format!(" ({initials})");
                    }
                    meta.push(a);
                }
                let dt = cm.attribute("dt").unwrap_or("");
                if !dt.is_empty() {
                    meta.push(format!("time: {dt}"));
                }
                let prefix = meta.join(", ");
                let full = if prefix.is_empty() {
                    raw.to_owned()
                } else {
                    format!("[{prefix}]: {raw}")
                };
                let idx = cm.attribute("idx").map_or(ind.to_string(), str::to_owned);
                let g = b.doc.group(
                    "#/body",
                    "comment_section",
                    &format!("comment-slide{page}-{idx}"),
                    "notes",
                );
                b.doc.text(&g, "text", &full, json!([]), "notes");
            }
        }
        if matches!(root.attribute("show"), Some("0" | "false")) {
            for r in b.doc.subtree(&slide_group) {
                let n = b.doc.node(&r);
                if n["content_layer"] == "body" || n["content_layer"] == "furniture" {
                    n["content_layer"] = json!("invisible");
                }
            }
        }
        options.completed(page, total)?;
    }
    let doc = b.doc;
    d.graph = Some(
        json!({"body": doc.body, "texts": doc.texts, "groups": doc.groups,
        "tables": doc.tables, "pictures": doc.pictures, "tracks": doc.tracks, "pages": pages}),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn python_number_formats() {
        assert_eq!(py_repr(0.1), "0.1");
        assert_eq!(py_repr(1e-5), "1e-05");
        assert_eq!(py_repr(1.5e16), "1.5e+16");
        assert_eq!(py_repr(123.456), "123.456");
        assert_eq!(py_repr(0.0001), "0.0001");
        assert_eq!(cell_text(120.0), "120");
        assert_eq!(cell_text(1e20), "100000000000000000000");
        assert_eq!(auto_number_marker(3, Some("alphaLcParenR")), "c)");
        assert_eq!(auto_number_marker(4, Some("romanUcPeriod")), "IV.");
        assert_eq!(auto_number_marker(2, Some("arabicParenR")), "2.");
        assert_eq!(serial_to_iso("40909", false), "2012-01-01");
        assert_eq!(serial_to_iso("40909.5", false), "2012-01-01T12:00:00");
        assert!(is_date_format("mmm d, yy"));
        assert!(!is_date_format("h:mm"));
        assert!(!is_date_format("General"));
        assert_eq!(declared_span(Some("3"), 2), 2);
        assert_eq!(relpath("ppt/slides/slide2.xml", "ppt/slides"), "slide2.xml");
    }
}
