//! Docling's document assembly: ReadingOrderModel
//! (docling/models/stages/reading_order/readingorder_model.py) building a
//! docling_core DoclingDocument from the assembled page elements, then
//! StandardPdfPipeline._assemble_document's picture crops and failed pages,
//! serialized as `export_to_dict()` lays it out (same keys, key order, and
//! omitted defaults).
//!
//! docrag's options: page separators on, heading hierarchy and script position
//! off, picture images from the scale-2 page image, no form fields, no picture
//! classification.
//!
//! Entry point: [`build_document`]; [`Json`] is the ordered output tree.

use super::assemble::text::{py_isdigit, py_isspace, py_len, py_lstrip, py_strip};
use super::assemble::{self, Element, Hyperlink, Kind};
use super::geom::BBox;
use super::reading_order::{self, RoNode};
use super::types::{Cluster, PageState, TableCell};
use base64::Engine;
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------- ordered JSON

/// A JSON value with object keys in insertion order, as Python dicts keep them.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl serde::Serialize for Json {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            Json::Null => s.serialize_unit(),
            Json::Bool(b) => s.serialize_bool(*b),
            Json::Int(i) => {
                if *i >= 0 { s.serialize_u64(*i as u64) } else { s.serialize_i64(*i as i64) }
            }
            Json::Float(f) => s.serialize_f64(*f),
            Json::Str(x) => s.serialize_str(x),
            Json::Arr(v) => {
                let mut q = s.serialize_seq(Some(v.len()))?;
                for x in v {
                    q.serialize_element(x)?;
                }
                q.end()
            }
            Json::Obj(v) => {
                let mut m = s.serialize_map(Some(v.len()))?;
                for (k, x) in v {
                    m.serialize_entry(k, x)?;
                }
                m.end()
            }
        }
    }
}

impl<'de> serde::Deserialize<'de> for Json {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Json, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Json;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_bool<E>(self, b: bool) -> Result<Json, E> {
                Ok(Json::Bool(b))
            }
            fn visit_i64<E>(self, i: i64) -> Result<Json, E> {
                Ok(Json::Int(i as i128))
            }
            fn visit_u64<E>(self, i: u64) -> Result<Json, E> {
                Ok(Json::Int(i as i128))
            }
            fn visit_f64<E>(self, f: f64) -> Result<Json, E> {
                Ok(Json::Float(f))
            }
            fn visit_str<E>(self, s: &str) -> Result<Json, E> {
                Ok(Json::Str(s.to_string()))
            }
            fn visit_string<E>(self, s: String) -> Result<Json, E> {
                Ok(Json::Str(s))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Json, A::Error> {
                let mut v = Vec::new();
                while let Some(x) = a.next_element()? {
                    v.push(x);
                }
                Ok(Json::Arr(v))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<Json, A::Error> {
                let mut v = Vec::new();
                while let Some((k, x)) = a.next_entry()? {
                    v.push((k, x));
                }
                Ok(Json::Obj(v))
            }
        }
        d.deserialize_any(V)
    }
}

fn obj(v: Vec<(&str, Json)>) -> Json {
    Json::Obj(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect())
}
fn s(x: &str) -> Json {
    Json::Str(x.to_string())
}
fn f(x: f64) -> Json {
    Json::Float(x)
}
fn i(x: usize) -> Json {
    Json::Int(x as i128)
}

// ---------------------------------------------------------------- document model

/// A node reference (`RefItem.cref`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRef {
    Body,
    Group(usize),
    Text(usize),
    Table(usize),
    Picture(usize),
}

impl NodeRef {
    pub fn cref(&self) -> String {
        match self {
            NodeRef::Body => "#/body".into(),
            NodeRef::Group(k) => format!("#/groups/{k}"),
            NodeRef::Text(k) => format!("#/texts/{k}"),
            NodeRef::Table(k) => format!("#/tables/{k}"),
            NodeRef::Picture(k) => format!("#/pictures/{k}"),
        }
    }
    fn json(&self) -> Json {
        obj(vec![("$ref", Json::Str(self.cref()))])
    }
}

/// ProvenanceItem.
#[derive(Clone, Debug)]
pub struct Prov {
    pub page_no: usize,
    pub bbox: BBox,
    pub charspan: (usize, usize),
}

fn bbox_json(b: &BBox) -> Json {
    obj(vec![
        ("l", f(b.l)),
        ("t", f(b.t)),
        ("r", f(b.r)),
        ("b", f(b.b)),
        ("coord_origin", s(match b.coord_origin {
            super::geom::Origin::TopLeft => "TOPLEFT",
            super::geom::Origin::BottomLeft => "BOTTOMLEFT",
        })),
    ])
}

impl Prov {
    fn json(&self) -> Json {
        obj(vec![
            ("page_no", i(self.page_no)),
            ("bbox", bbox_json(&self.bbox)),
            ("charspan", Json::Arr(vec![i(self.charspan.0), i(self.charspan.1)])),
        ])
    }
}

/// The subclass of a text item, with the fields only it has.
#[derive(Clone, Debug)]
pub enum TextKind {
    /// TextItem, FormulaItem, TitleItem.
    Plain,
    ListItem { enumerated: bool, marker: String },
    SectionHeader { level: u32 },
    Code { captions: Vec<NodeRef>, footnotes: Vec<NodeRef> },
}

#[derive(Clone, Debug)]
pub struct TextItem {
    pub parent: NodeRef,
    pub children: Vec<NodeRef>,
    pub furniture: bool,
    pub label: String,
    pub prov: Vec<Prov>,
    pub orig: String,
    pub text: String,
    pub hyperlink: Option<Hyperlink>,
    pub kind: TextKind,
}

#[derive(Clone, Debug)]
pub struct GroupItem {
    pub parent: NodeRef,
    pub children: Vec<NodeRef>,
    pub name: String,
    pub label: String,
}

/// A table cell, plain or rich (RichTableCell, with `ref`).
#[derive(Clone, Debug)]
pub struct Cell {
    pub cell: TableCell,
    pub rich: Option<NodeRef>,
}

#[derive(Clone, Debug)]
pub struct TableItem {
    pub parent: NodeRef,
    pub children: Vec<NodeRef>,
    pub label: String,
    pub prov: Vec<Prov>,
    pub captions: Vec<NodeRef>,
    pub footnotes: Vec<NodeRef>,
    pub table_cells: Vec<Cell>,
    pub num_rows: usize,
    pub num_cols: usize,
}

/// ImageRef: a PNG as a data URI.
#[derive(Clone, Debug)]
pub struct ImageRef {
    pub dpi: u32,
    pub width: u32,
    pub height: u32,
    /// The RGB pixels, as cropped.
    pub pixels: image::RgbImage,
    pub uri: String,
}

#[derive(Clone, Debug)]
pub struct PictureItem {
    pub parent: NodeRef,
    pub children: Vec<NodeRef>,
    pub prov: Vec<Prov>,
    pub captions: Vec<NodeRef>,
    pub footnotes: Vec<NodeRef>,
    pub image: Option<ImageRef>,
}

/// A DoclingDocument as Docling's PDF pipeline builds it.
#[derive(Clone, Debug)]
pub struct DoclingDocument {
    pub name: String,
    pub filename: String,
    pub binary_hash: u64,
    pub body: Vec<NodeRef>,
    pub groups: Vec<GroupItem>,
    pub texts: Vec<TextItem>,
    pub pictures: Vec<PictureItem>,
    pub tables: Vec<TableItem>,
    /// (page_no, width, height) in insertion order.
    pub pages: Vec<(usize, f64, f64)>,
}

fn refs(v: &[NodeRef]) -> Json {
    Json::Arr(v.iter().map(|r| r.json()).collect())
}

fn cell_json(c: &Cell) -> Json {
    let t = &c.cell;
    let mut v = Vec::new();
    if let Some(b) = &t.bbox {
        v.push(("bbox", bbox_json(b)));
    }
    v.extend([
        ("row_span", i(t.row_span)),
        ("col_span", i(t.col_span)),
        ("start_row_offset_idx", i(t.start_row_offset_idx)),
        ("end_row_offset_idx", i(t.end_row_offset_idx)),
        ("start_col_offset_idx", i(t.start_col_offset_idx)),
        ("end_col_offset_idx", i(t.end_col_offset_idx)),
        ("text", s(&t.text)),
        ("column_header", Json::Bool(t.column_header)),
        ("row_header", Json::Bool(t.row_header)),
        ("row_section", Json::Bool(t.row_section)),
        ("fillable", Json::Bool(t.fillable)),
    ]);
    if let Some(r) = &c.rich {
        v.push(("ref", r.json()));
    }
    obj(v)
}

fn empty_cell(r: usize, c: usize) -> Cell {
    Cell {
        cell: TableCell {
            bbox: None,
            row_span: 1,
            col_span: 1,
            start_row_offset_idx: r,
            end_row_offset_idx: r + 1,
            start_col_offset_idx: c,
            end_col_offset_idx: c + 1,
            text: String::new(),
            column_header: false,
            row_header: false,
            row_section: false,
            fillable: false,
        },
        rich: None,
    }
}

impl TableItem {
    /// TableData.grid: last cell wins; gaps get new empty cells.
    fn grid(&self) -> Vec<Vec<Cell>> {
        let (nr, nc) = (self.num_rows, self.num_cols);
        let mut g: Vec<Vec<Option<&Cell>>> = vec![vec![None; nc]; nr];
        for cell in &self.table_cells {
            let t = &cell.cell;
            for r in t.start_row_offset_idx.min(nr)..t.end_row_offset_idx.min(nr) {
                for c in t.start_col_offset_idx.min(nc)..t.end_col_offset_idx.min(nc) {
                    g[r][c] = Some(cell);
                }
            }
        }
        g.into_iter()
            .enumerate()
            .map(|(r, row)| row.into_iter().enumerate().map(|(c, x)| x.cloned().unwrap_or_else(|| empty_cell(r, c))).collect())
            .collect()
    }
}

impl DoclingDocument {
    /// `export_to_dict()`, keys in Docling's order.
    pub fn to_json(&self) -> Json {
        let node = |self_ref: String, parent: &NodeRef, children: &[NodeRef], furniture: bool| -> Vec<(&'static str, Json)> {
            vec![
                ("self_ref", Json::Str(self_ref)),
                ("parent", parent.json()),
                ("children", refs(children)),
                ("content_layer", s(if furniture { "furniture" } else { "body" })),
            ]
        };
        let texts = self
            .texts
            .iter()
            .enumerate()
            .map(|(k, t)| {
                let mut v = node(NodeRef::Text(k).cref(), &t.parent, &t.children, t.furniture);
                v.push(("label", s(&t.label)));
                v.push(("prov", Json::Arr(t.prov.iter().map(|p| p.json()).collect())));
                v.push(("orig", s(&t.orig)));
                v.push(("text", s(&t.text)));
                if let Some(h) = &t.hyperlink {
                    v.push(("hyperlink", s(h.as_str())));
                }
                match &t.kind {
                    TextKind::Plain => {}
                    TextKind::ListItem { enumerated, marker } => {
                        v.push(("enumerated", Json::Bool(*enumerated)));
                        v.push(("marker", s(marker)));
                    }
                    TextKind::SectionHeader { level } => v.push(("level", i(*level as usize))),
                    TextKind::Code { captions, footnotes } => {
                        v.push(("captions", refs(captions)));
                        v.push(("references", Json::Arr(vec![])));
                        v.push(("footnotes", refs(footnotes)));
                        v.push(("code_language", s("unknown")));
                    }
                }
                obj(v)
            })
            .collect();
        let groups = self
            .groups
            .iter()
            .enumerate()
            .map(|(k, g)| {
                let mut v = node(NodeRef::Group(k).cref(), &g.parent, &g.children, false);
                v.push(("name", s(&g.name)));
                v.push(("label", s(&g.label)));
                obj(v)
            })
            .collect();
        let pictures = self
            .pictures
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let mut v = node(NodeRef::Picture(k).cref(), &p.parent, &p.children, false);
                v.push(("label", s("picture")));
                v.push(("prov", Json::Arr(p.prov.iter().map(|p| p.json()).collect())));
                v.push(("captions", refs(&p.captions)));
                v.push(("references", Json::Arr(vec![])));
                v.push(("footnotes", refs(&p.footnotes)));
                if let Some(im) = &p.image {
                    v.push((
                        "image",
                        obj(vec![
                            ("mimetype", s("image/png")),
                            ("dpi", i(im.dpi as usize)),
                            ("size", obj(vec![("width", f(im.width as f64)), ("height", f(im.height as f64))])),
                            ("uri", s(&im.uri)),
                        ]),
                    ));
                }
                v.push(("annotations", Json::Arr(vec![])));
                obj(v)
            })
            .collect();
        let tables = self
            .tables
            .iter()
            .enumerate()
            .map(|(k, t)| {
                let mut v = node(NodeRef::Table(k).cref(), &t.parent, &t.children, false);
                v.push(("label", s(&t.label)));
                v.push(("prov", Json::Arr(t.prov.iter().map(|p| p.json()).collect())));
                v.push(("captions", refs(&t.captions)));
                v.push(("references", Json::Arr(vec![])));
                v.push(("footnotes", refs(&t.footnotes)));
                v.push((
                    "data",
                    obj(vec![
                        ("table_cells", Json::Arr(t.table_cells.iter().map(cell_json).collect())),
                        ("num_rows", i(t.num_rows)),
                        ("num_cols", i(t.num_cols)),
                        ("orientation", s("rot_0")),
                        // grid is typed list[list[TableCell]]: pydantic serializes rich
                        // cells there with the base schema, so without `ref`.
                        (
                            "grid",
                            Json::Arr(
                                t.grid()
                                    .iter()
                                    .map(|row| Json::Arr(row.iter().map(|c| cell_json(&Cell { cell: c.cell.clone(), rich: None })).collect()))
                                    .collect(),
                            ),
                        ),
                    ]),
                ));
                v.push(("annotations", Json::Arr(vec![])));
                obj(v)
            })
            .collect();
        let root = |name: &str, children: &[NodeRef]| {
            obj(vec![
                ("self_ref", s(&format!("#/{name}"))),
                ("children", refs(children)),
                ("content_layer", s(name)),
                ("name", s("_root_")),
                ("label", s("unspecified")),
            ])
        };
        obj(vec![
            ("schema_name", s("DoclingDocument")),
            ("version", s("1.13.0")),
            ("name", s(&self.name)),
            (
                "origin",
                obj(vec![
                    ("mimetype", s("application/pdf")),
                    ("binary_hash", Json::Int(self.binary_hash as i128)),
                    ("filename", s(&self.filename)),
                ]),
            ),
            ("furniture", root("furniture", &[])),
            ("body", root("body", &self.body)),
            ("groups", Json::Arr(groups)),
            ("texts", Json::Arr(texts)),
            ("pictures", Json::Arr(pictures)),
            ("tables", Json::Arr(tables)),
            ("key_value_items", Json::Arr(vec![])),
            ("form_items", Json::Arr(vec![])),
            (
                "pages",
                Json::Obj(
                    self.pages
                        .iter()
                        .map(|&(no, w, h)| {
                            (no.to_string(), obj(vec![("size", obj(vec![("width", f(w)), ("height", f(h))])), ("page_no", i(no))]))
                        })
                        .collect(),
                ),
            ),
        ])
    }

    /// `json.dumps(export_to_dict())` without spaces (serde's float formatting).
    pub fn to_json_string(&self) -> String {
        serde_json::to_string(&self.to_json()).expect("serializable")
    }

    fn children_mut(&mut self, r: NodeRef) -> &mut Vec<NodeRef> {
        match r {
            NodeRef::Body => &mut self.body,
            NodeRef::Group(k) => &mut self.groups[k].children,
            NodeRef::Text(k) => &mut self.texts[k].children,
            NodeRef::Table(k) => &mut self.tables[k].children,
            NodeRef::Picture(k) => &mut self.pictures[k].children,
        }
    }

    fn is_list_group(&self, r: NodeRef) -> bool {
        matches!(r, NodeRef::Group(k) if self.groups[k].label == "list")
    }

    /// add_group / add_list_group.
    fn add_group(&mut self, label: &str, name: Option<&str>, parent: NodeRef) -> NodeRef {
        let r = NodeRef::Group(self.groups.len());
        self.groups.push(GroupItem { parent, children: vec![], name: name.unwrap_or("group").to_string(), label: label.to_string() });
        self.children_mut(parent).push(r);
        r
    }

    fn push_text(&mut self, parent: NodeRef, t: TextItem) -> NodeRef {
        let r = NodeRef::Text(self.texts.len());
        self.texts.push(t);
        self.children_mut(parent).push(r);
        r
    }

    /// add_text, with its dispatch on the label (list item, heading, code; formula and title stay plain).
    #[allow(clippy::too_many_arguments)]
    fn add_text(
        &mut self,
        label: &str,
        text: &str,
        orig: Option<&str>,
        prov: Option<Prov>,
        parent: NodeRef,
        furniture: bool,
        hyperlink: Option<Hyperlink>,
    ) -> NodeRef {
        match label {
            "list_item" => return self.add_list_item(text, orig, prov, parent, hyperlink),
            "section_header" => return self.add_heading(text, prov, parent, hyperlink),
            "code" => return self.add_code(text, prov, parent, furniture, hyperlink),
            _ => {}
        }
        let orig = orig.filter(|o| !o.is_empty()).unwrap_or(text);
        self.push_text(
            parent,
            TextItem {
                parent,
                children: vec![],
                furniture,
                label: label.to_string(),
                prov: prov.into_iter().collect(),
                orig: orig.to_string(),
                text: text.to_string(),
                hyperlink,
                kind: TextKind::Plain,
            },
        )
    }

    /// add_list_item: under a list group, made on the fly if the parent is not one.
    fn add_list_item(&mut self, text: &str, orig: Option<&str>, prov: Option<Prov>, parent: NodeRef, hyperlink: Option<Hyperlink>) -> NodeRef {
        let parent = if self.is_list_group(parent) { parent } else { self.add_group("list", None, parent) };
        let orig = orig.filter(|o| !o.is_empty()).unwrap_or(text);
        self.push_text(
            parent,
            TextItem {
                parent,
                children: vec![],
                furniture: false,
                label: "list_item".into(),
                prov: prov.into_iter().collect(),
                orig: orig.to_string(),
                text: text.to_string(),
                hyperlink,
                kind: TextKind::ListItem { enumerated: false, marker: String::new() },
            },
        )
    }

    fn add_heading(&mut self, text: &str, prov: Option<Prov>, parent: NodeRef, hyperlink: Option<Hyperlink>) -> NodeRef {
        self.push_text(
            parent,
            TextItem {
                parent,
                children: vec![],
                furniture: false,
                label: "section_header".into(),
                prov: prov.into_iter().collect(),
                orig: text.to_string(),
                text: text.to_string(),
                hyperlink,
                kind: TextKind::SectionHeader { level: 1 },
            },
        )
    }

    fn add_code(&mut self, text: &str, prov: Option<Prov>, parent: NodeRef, furniture: bool, hyperlink: Option<Hyperlink>) -> NodeRef {
        self.push_text(
            parent,
            TextItem {
                parent,
                children: vec![],
                furniture,
                label: "code".into(),
                prov: prov.into_iter().collect(),
                orig: text.to_string(),
                text: text.to_string(),
                hyperlink,
                kind: TextKind::Code { captions: vec![], footnotes: vec![] },
            },
        )
    }

    fn add_picture(&mut self, prov: Prov, parent: NodeRef) -> NodeRef {
        let r = NodeRef::Picture(self.pictures.len());
        self.pictures.push(PictureItem { parent, children: vec![], prov: vec![prov], captions: vec![], footnotes: vec![], image: None });
        self.children_mut(parent).push(r);
        r
    }

    fn add_captioned(&mut self, item: NodeRef, caption: NodeRef, footnote: bool) {
        let (c, fnotes) = match item {
            NodeRef::Text(k) => match &mut self.texts[k].kind {
                TextKind::Code { captions, footnotes } => (captions, footnotes),
                _ => unreachable!("captions only on code, tables, pictures"),
            },
            NodeRef::Table(k) => {
                let t = &mut self.tables[k];
                (&mut t.captions, &mut t.footnotes)
            }
            NodeRef::Picture(k) => {
                let p = &mut self.pictures[k];
                (&mut p.captions, &mut p.footnotes)
            }
            _ => unreachable!("captions only on code, tables, pictures"),
        };
        if footnote { fnotes.push(caption) } else { c.push(caption) }
    }
}

// ---------------------------------------------------------------- list markers

fn is_bullet(c: char) -> bool {
    matches!(c,
        '\u{2022}' | '\u{2023}' | '\u{25E6}' | '\u{2043}' | '\u{204C}' | '\u{204D}' | '\u{2219}' | '\u{25AA}'
        | '\u{25AB}' | '\u{25CF}' | '\u{25CB}' | '-' | '*' | '+' | '\u{B7}' | '\u{25BA}' | '\u{25B6}'
        | '\u{25B8}' | '\u{27A4}' | '\u{27A2}' | '\u{2713}' | '\u{2714}' | '\u{2717}' | '\u{2718}'
        | '\u{F0B7}' | '\u{F0A7}' | '\u{F06E}' | '\u{F076}' | '\u{F0D8}' | '\u{F0E0}' | '\u{F0FC}' | '\u{F0A8}')
}

fn digits(c: &[char], p: usize) -> usize {
    let mut q = p;
    while q < c.len() && super::assemble::text::py_isdecimal(c[q]) {
        q += 1;
    }
    q
}

/// The end positions each numbered pattern can match at the start of `c`, in
/// the regex engine's preference order (greedy first).
fn numbered_ends(k: usize, c: &[char]) -> Vec<usize> {
    let at = |p: usize, ch: char| p < c.len() && c[p] == ch;
    let alpha = |p: usize| p < c.len() && c[p].is_ascii_alphabetic();
    let mut out = Vec::new();
    match k {
        // \d+(?:\.\d+)+\.?
        0 => {
            let d = digits(c, 0);
            if d == 0 {
                return out;
            }
            // Greedy over the (\.\d+) groups; each group's digits greedy too.
            let mut ends = Vec::new();
            let mut p = d;
            while at(p, '.') && digits(c, p + 1) > p + 1 {
                p = digits(c, p + 1);
                ends.push(p);
            }
            for &e in ends.iter().rev() {
                if at(e, '.') {
                    out.push(e + 1);
                }
                out.push(e);
            }
        }
        // \d+\.?[a-zA-Z]\.   and   \d+\.?[a-zA-Z]\)
        1 | 2 => {
            let close = if k == 1 { '.' } else { ')' };
            let d = digits(c, 0);
            if d == 0 {
                return out;
            }
            if at(d, '.') && alpha(d + 1) && at(d + 2, close) {
                out.push(d + 3);
            }
            if alpha(d) && at(d + 1, close) {
                out.push(d + 2);
            }
        }
        // \(\d+\.?[a-zA-Z]\)
        3 => {
            if !at(0, '(') {
                return out;
            }
            let d = digits(c, 1);
            if d == 1 {
                return out;
            }
            if at(d, '.') && alpha(d + 1) && at(d + 2, ')') {
                out.push(d + 3);
            }
            if alpha(d) && at(d + 1, ')') {
                out.push(d + 2);
            }
        }
        // \d+\.   \d+\)
        4 | 5 => {
            let d = digits(c, 0);
            if d > 0 && at(d, if k == 4 { '.' } else { ')' }) {
                out.push(d + 1);
            }
        }
        // \(\d+\)   \[\d+\]
        6 | 7 => {
            let (o, cl) = if k == 6 { ('(', ')') } else { ('[', ']') };
            if at(0, o) {
                let d = digits(c, 1);
                if d > 1 && at(d, cl) {
                    out.push(d + 1);
                }
            }
        }
        // [ivxlcdm]+\.   [IVXLCDM]+\.
        8 | 9 => {
            let set: &[char] = if k == 8 { &['i', 'v', 'x', 'l', 'c', 'd', 'm'] } else { &['I', 'V', 'X', 'L', 'C', 'D', 'M'] };
            let mut q = 0;
            while q < c.len() && set.contains(&c[q]) {
                q += 1;
            }
            if q > 0 && at(q, '.') {
                out.push(q + 1);
            }
        }
        // [a-z]\.  [A-Z]\.  [a-z]\)  [A-Z]\)
        10..=13 => {
            let lower = k == 10 || k == 12;
            let close = if k <= 11 { '.' } else { ')' };
            if !c.is_empty() && (if lower { c[0].is_ascii_lowercase() } else { c[0].is_ascii_uppercase() }) && at(1, close) {
                out.push(2);
            }
        }
        _ => {}
    }
    out
}

/// `re.match(f"^({pattern})\s(.+)", orig, re.DOTALL)` over the bullet, then the
/// numbered patterns: (marker, text, enumerated).
fn match_list_item(orig: &str) -> Option<(String, String, bool)> {
    let c: Vec<char> = orig.chars().collect();
    let tail = |e: usize| -> Option<String> {
        if e < c.len() && py_isspace(c[e]) && e + 1 < c.len() { Some(c[e + 1..].iter().collect()) } else { None }
    };
    if !c.is_empty() && is_bullet(c[0]) {
        if let Some(t) = tail(1) {
            return Some((c[0].to_string(), t, false));
        }
    }
    for k in 0..14 {
        for e in numbered_ends(k, &c) {
            if let Some(t) = tail(e) {
                return Some((c[..e].iter().collect(), t, true));
            }
        }
    }
    None
}

/// ListItemMarkerProcessor.process_list_item.
fn process_list_item(doc: &mut DoclingDocument, r: NodeRef) {
    let NodeRef::Text(k) = r else { return };
    let t = &mut doc.texts[k];
    if let Some((marker, text, enumerated)) = match_list_item(&t.orig) {
        t.text = text;
        t.kind = TextKind::ListItem { enumerated, marker };
    }
}

// ---------------------------------------------------------------- assembly

/// One page Docling could not convert: it still gets a page entry.
#[derive(Clone, Copy, Debug)]
pub struct FailedPage {
    pub page_no: usize,
    pub width: f64,
    pub height: f64,
}

/// `create_file_hash` (sha256) as DocumentOrigin.binary_hash keeps it: the low 64 bits.
pub fn binary_hash(file_bytes: &[u8]) -> u64 {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(file_bytes);
    u64::from_be_bytes(d[24..32].try_into().unwrap())
}

struct Ctx<'a> {
    elements: &'a [Element],
    heights: HashMap<usize, f64>,
    cid_to_rel: HashMap<i64, RoNode>,
    ordered: Vec<(Option<String>, Vec<RoNode>)>,
    captions: HashMap<i64, Vec<i64>>,
    footnotes: HashMap<i64, Vec<i64>>,
    merges: HashMap<i64, Vec<i64>>,
    skippable: HashSet<i64>,
    /// table ref -> [(cell index, picture element indices)], insertion-ordered.
    rich: HashMap<String, Vec<(usize, Vec<usize>)>>,
}

fn bl(b: &BBox, h: f64) -> BBox {
    b.to_bottom_left_origin(h)
}

/// `_add_child_elements`: a picture's or table's child clusters as items under it.
fn add_child_elements(doc: &mut DoclingDocument, cluster: &Cluster, page_no: usize, page_h: f64, parent: NodeRef) {
    for child in &cluster.children {
        let c_bbox = bl(&child.bbox, page_h);
        let c_text = py_strip(&assemble::text::normalize_extracted_text(&assemble::text::cell_text_lines(&child.cells).join(" "))).to_string();
        let prov = Prov { page_no, bbox: c_bbox, charspan: (0, py_len(&c_text)) };
        match child.label.as_str() {
            "list_item" => {
                let r = doc.add_list_item(&c_text, None, Some(prov), parent, None);
                process_list_item(doc, r);
            }
            "section_header" => {
                doc.add_heading(&c_text, Some(prov), parent, None);
            }
            l => {
                let furniture = l == "page_header" || l == "page_footer";
                doc.add_text(l, &c_text, None, Some(prov), parent, furniture, None);
            }
        }
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// `_match_picture_to_table_cell`: (coverage, cell index) of the cell holding the picture.
fn match_picture_to_cell(cells: &[TableCell], pic: &BBox) -> Option<(f64, usize)> {
    let eligible: Vec<(f64, usize)> = cells
        .iter()
        .enumerate()
        .filter_map(|(k, c)| c.bbox.as_ref().map(|b| (pic.intersection_over_self(b), k)))
        .filter(|(cov, _)| *cov >= 0.8)
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let mut rows: Vec<(usize, Vec<f64>)> = Vec::new();
    let mut cols: Vec<(usize, Vec<f64>)> = Vec::new();
    let push = |m: &mut Vec<(usize, Vec<f64>)>, k: usize, v: f64| match m.iter_mut().find(|(i, _)| *i == k) {
        Some(e) => e.1.push(v),
        None => m.push((k, vec![v])),
    };
    for c in cells {
        let Some(b) = &c.bbox else { continue };
        for r in c.start_row_offset_idx..c.end_row_offset_idx {
            push(&mut rows, r, (b.t + b.b) / 2.0);
        }
        for k in c.start_col_offset_idx..c.end_col_offset_idx {
            push(&mut cols, k, (b.l + b.r) / 2.0);
        }
    }
    let px = (pic.l + pic.r) / 2.0;
    let py = (pic.t + pic.b) / 2.0;
    let argmin = |m: &Vec<(usize, Vec<f64>)>, x: f64| -> usize {
        let mut best: Option<(usize, f64)> = None;
        for (k, v) in m {
            let d = (median(v.clone()) - x).abs();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((*k, d));
            }
        }
        best.unwrap().0
    };
    let (row, col) = (argmin(&rows, py), argmin(&cols, px));
    let logical: Vec<(f64, usize)> = eligible
        .iter()
        .copied()
        .filter(|&(_, k)| {
            let c = &cells[k];
            c.start_row_offset_idx <= row && row < c.end_row_offset_idx && c.start_col_offset_idx <= col && col < c.end_col_offset_idx
        })
        .collect();
    let pool = if logical.is_empty() { &eligible } else { &logical };
    // max over (coverage, index) tuples.
    let mut best = pool[0];
    for &m in &pool[1..] {
        if m.0 > best.0 || (m.0 == best.0 && m.1 > best.1) {
            best = m;
        }
    }
    Some(best)
}

/// `_match_table_pictures`.
fn match_table_pictures(elements: &[Element], excluded: &HashSet<String>) -> HashMap<String, Vec<(usize, Vec<usize>)>> {
    let mut out: HashMap<String, Vec<(usize, Vec<usize>)>> = HashMap::new();
    for (pi, pic) in elements.iter().enumerate() {
        if !matches!(pic.kind, Kind::Figure) || excluded.contains(&pic.element_ref()) {
            continue;
        }
        let mut best: Option<(f64, usize, usize)> = None;
        for (ti, tab) in elements.iter().enumerate() {
            let Kind::Table(t) = &tab.kind else { continue };
            if tab.page_no != pic.page_no || pic.cluster.bbox.intersection_over_self(&t.cluster.bbox) < 0.8 {
                continue;
            }
            if let Some((cov, cell)) = match_picture_to_cell(&t.table_cells, &pic.cluster.bbox) {
                if best.is_none_or(|b| cov > b.0) {
                    best = Some((cov, ti, cell));
                }
            }
        }
        if let Some((_, ti, cell)) = best {
            let cells = out.entry(elements[ti].element_ref()).or_default();
            match cells.iter_mut().find(|(c, _)| *c == cell) {
                Some(e) => e.1.push(pi),
                None => cells.push((cell, vec![pi])),
            }
        }
    }
    out
}

impl Ctx<'_> {
    fn add_related(&self, doc: &mut DoclingDocument, cid: i64, item: NodeRef) {
        let page_h = self.heights[&self.cid_to_rel[&cid].page_no];
        for (map, footnote) in [(&self.captions, false), (&self.footnotes, true)] {
            for c in map.get(&cid).into_iter().flatten() {
                let e = &self.elements[self.cid_to_rel[c].elem];
                let text = e.text().unwrap_or("");
                let prov = Prov { page_no: e.page_no, bbox: bl(&e.cluster.bbox, page_h), charspan: (0, py_len(text)) };
                let r = doc.add_text(&e.label, text, None, Some(prov), item, false, e.hyperlink().cloned());
                doc.add_captioned(item, r, footnote);
            }
        }
    }

    fn materialize(&self, doc: &mut DoclingDocument, parent_ref: Option<&String>, parent: NodeRef) {
        let split_lists = matches!(parent, NodeRef::Group(k) if doc.groups[k].label == "form_area");
        let mut current_list: Option<NodeRef> = None;
        let siblings = &self.ordered.iter().find(|(p, _)| p.as_ref() == parent_ref).unwrap().1;
        for rel in siblings.iter().filter(|r| !self.skippable.contains(&r.cid)) {
            let e = &self.elements[rel.elem];
            let page_h = self.heights[&e.page_no];
            if split_lists && !(matches!(e.kind, Kind::Text { .. }) && e.label == "list_item") {
                current_list = None;
            }
            match &e.kind {
                Kind::Text { text, hyperlink } => {
                    let prov = Prov { page_no: e.page_no, bbox: bl(&e.cluster.bbox, page_h), charspan: (0, py_len(text)) };
                    if e.label == "code" {
                        let r = doc.add_code(text, Some(prov), parent, false, None);
                        self.add_related(doc, rel.cid, r);
                        continue;
                    }
                    let item = match e.label.as_str() {
                        "list_item" => {
                            let list = match current_list {
                                Some(l) => l,
                                None => {
                                    let l = doc.add_group("list", Some("list"), parent);
                                    current_list = Some(l);
                                    l
                                }
                            };
                            let r = doc.add_list_item(text, None, Some(prov), list, hyperlink.clone());
                            process_list_item(doc, r);
                            r
                        }
                        "section_header" => {
                            current_list = None;
                            doc.add_heading(text, Some(prov), parent, hyperlink.clone())
                        }
                        "formula" => {
                            current_list = None;
                            doc.add_text("formula", "", Some(text), Some(prov), parent, false, None)
                        }
                        l => {
                            current_list = None;
                            let furniture = l == "page_header" || l == "page_footer";
                            doc.add_text(l, text, None, Some(prov), parent, furniture, hyperlink.clone())
                        }
                    };
                    for m in self.merges.get(&rel.cid).into_iter().flatten() {
                        let me = &self.elements[self.cid_to_rel[m].elem];
                        merge_elements(doc, item, me, page_h);
                    }
                }
                Kind::Table(t) => {
                    let (nr, nc, cells) = if t.num_rows == 0 && t.num_cols == 0 {
                        let n = if t.cluster.children.is_empty() { 0 } else { 1 };
                        (n, n, vec![])
                    } else {
                        (t.num_rows, t.num_cols, t.table_cells.iter().map(|c| Cell { cell: c.clone(), rich: None }).collect())
                    };
                    let r = NodeRef::Table(doc.tables.len());
                    doc.tables.push(TableItem {
                        parent,
                        children: vec![],
                        label: t.cluster.label.clone(),
                        prov: vec![Prov { page_no: t.page_no, bbox: bl(&t.cluster.bbox, self.heights[&t.page_no]), charspan: (0, 0) }],
                        captions: vec![],
                        footnotes: vec![],
                        table_cells: cells,
                        num_rows: nr,
                        num_cols: nc,
                    });
                    doc.children_mut(parent).push(r);
                    self.add_related(doc, rel.cid, r);
                    // _add_table_children
                    let tpage_h = self.heights[&t.page_no];
                    if let Some(by_cell) = self.rich.get(&rel_ref(rel, self)).filter(|v| !v.is_empty()) {
                        for (cell_index, pics) in by_cell {
                            let NodeRef::Table(tk) = r else { unreachable!() };
                            let cell = doc.tables[tk].table_cells[*cell_index].cell.clone();
                            let name = format!("rich_cell_group_{}_{}_{}", doc.tables.len(), cell.start_col_offset_idx, cell.start_row_offset_idx);
                            let g = doc.add_group("unspecified", Some(&name), r);
                            if !cell.text.is_empty() {
                                let first = &self.elements[pics[0]];
                                let cb = cell.bbox.unwrap_or(first.cluster.bbox);
                                let prov = Prov { page_no: first.page_no, bbox: bl(&cb, tpage_h), charspan: (0, py_len(&cell.text)) };
                                doc.add_text("text", &cell.text, None, Some(prov), g, false, None);
                            }
                            for &pi in pics {
                                let p = &self.elements[pi];
                                let pr = doc.add_picture(Prov { page_no: p.page_no, bbox: bl(&p.cluster.bbox, tpage_h), charspan: (0, 0) }, g);
                                add_child_elements(doc, &p.cluster, p.page_no, self.heights[&p.page_no], pr);
                            }
                            doc.tables[tk].table_cells[*cell_index].rich = Some(g);
                        }
                    }
                    if t.num_rows == 0 && t.num_cols == 0 && !t.cluster.children.is_empty() {
                        let name = format!("rich_cell_group_{}_0_0", doc.tables.len());
                        let g = doc.add_group("unspecified", Some(&name), r);
                        add_child_elements(doc, &t.cluster, t.page_no, tpage_h, g);
                        let NodeRef::Table(tk) = r else { unreachable!() };
                        let mut cell = empty_cell(0, 0);
                        cell.rich = Some(g);
                        doc.tables[tk].table_cells.push(cell);
                    }
                }
                Kind::Figure => {
                    let r = doc.add_picture(Prov { page_no: e.page_no, bbox: bl(&e.cluster.bbox, page_h), charspan: (0, 0) }, parent);
                    self.add_related(doc, rel.cid, r);
                    add_child_elements(doc, &e.cluster, e.page_no, page_h, r);
                }
                Kind::Container => {
                    let label = if e.label == "form" { "form_area" } else { "key_value_area" };
                    let g = doc.add_group(label, None, parent);
                    let my_ref = e.element_ref();
                    self.materialize(doc, Some(&my_ref), g);
                }
            }
        }
    }
}

fn rel_ref(rel: &RoNode, ctx: &Ctx) -> String {
    ctx.elements[rel.elem].element_ref()
}

/// `_TOKEN_BEFORE_HYPHEN_RE = r"(\w+)-$"`, searched: the word before a final hyphen.
fn token_before_hyphen(text: &[char]) -> Option<String> {
    let n = text.len();
    let h = if n >= 1 && text[n - 1] == '-' {
        n - 1
    } else if n >= 2 && text[n - 1] == '\n' && text[n - 2] == '-' {
        n - 2
    } else {
        return None;
    };
    let mut s = h;
    while s > 0 && assemble::text::py_word(text[s - 1]) {
        s -= 1;
    }
    if s == h { None } else { Some(text[s..h].iter().collect()) }
}

/// `_merge_elements`: append a continuation paragraph to the item.
fn merge_elements(doc: &mut DoclingDocument, item: NodeRef, merged: &Element, page_h: f64) {
    let NodeRef::Text(k) = item else { return };
    let mtext = merged.text().unwrap_or("").to_string();
    let t = &mut doc.texts[k];
    let tlen = py_len(&t.text);
    let prov = Prov { page_no: merged.page_no, bbox: bl(&merged.cluster.bbox, page_h), charspan: (tlen + 1, tlen + 1 + py_len(&mtext)) };
    let cont = py_lstrip(&mtext).to_string();
    let chars: Vec<char> = t.text.chars().collect();
    let token = token_before_hyphen(&chars);
    let first = cont.chars().next();
    let belongs = match &token {
        Some(tok) => {
            py_len(tok) == 1
                || first.is_some_and(py_isdigit)
                || (tok.chars().last().unwrap().is_uppercase() && first.is_some_and(|c| c.is_lowercase()))
        }
        None => false,
    };
    let drop_last = |s: &str| -> String {
        let mut c: Vec<char> = s.chars().collect();
        c.pop();
        c.into_iter().collect()
    };
    if t.text.ends_with('\u{AD}') || (t.text.ends_with('-') && !belongs && first.is_some_and(|c| c.is_lowercase())) {
        t.text = drop_last(&t.text) + &mtext;
        t.orig = drop_last(&t.orig) + &mtext;
    } else if belongs {
        t.text.push_str(&cont);
        t.orig.push_str(&cont);
    } else {
        t.text = format!("{} {}", t.text, mtext);
        t.orig = format!("{} {}", t.orig, mtext);
    }
    t.prov.push(prov);
    if t.hyperlink.as_ref() != merged.hyperlink() {
        t.hyperlink = None;
    }
}

/// The reading-order nodes of the assembled elements (`_assembled_to_readingorder_elements`).
pub fn readingorder_elements(elements: &[Element], sizes: &HashMap<usize, (f64, f64)>) -> Vec<RoNode> {
    elements
        .iter()
        .enumerate()
        .map(|(k, e)| {
            let (w, h) = sizes[&e.page_no];
            let b = e.cluster.bbox.to_bottom_left_origin(h);
            RoNode {
                cid: k as i64,
                elem: k,
                text: e.text().unwrap_or("").to_string(),
                page_no: e.page_no,
                page_w: w,
                page_h: h,
                label: e.label.clone(),
                l: b.l,
                r: b.r,
                b: b.b,
                t: b.t,
                sep: None,
            }
        })
        .collect()
}

/// Crop a picture's box from the scale-2 page image as `PIL.Image.crop` does
/// (coordinates rounded half to even, black outside the page).
fn crop(img: &image::RgbImage, x0: i64, y0: i64, x1: i64, y1: i64) -> image::RgbImage {
    let (w, h) = ((x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32);
    image::RgbImage::from_fn(w, h, |x, y| {
        let (sx, sy) = (x0 + x as i64, y0 + y as i64);
        if sx >= 0 && sy >= 0 && (sx as u32) < img.width() && (sy as u32) < img.height() {
            *img.get_pixel(sx as u32, sy as u32)
        } else {
            image::Rgb([0, 0, 0])
        }
    })
}

fn png_data_uri(img: &image::RgbImage) -> String {
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf)
        .write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8)
        .expect("PNG encoding to memory");
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&buf))
}
use image::ImageEncoder;

/// Build the DoclingDocument Docling's standard PDF pipeline makes from these
/// pages (each with its post-processed clusters, table predictions, parsed page
/// and scale-2 image), as `DocumentConverter.convert(...).document`.
///
/// - `file_name`: the input's file name (origin.filename; the stem becomes `name`).
/// - `binary_hash`: [`binary_hash`] of the whole input file.
/// - `failed`: pages of the requested range that are not in `pages`; they get
///   only a page entry, after the converted pages, as `_add_failed_pages_to_document`.
///
/// Serialize with [`DoclingDocument::to_json`] or [`DoclingDocument::to_json_string`].
pub fn build_document(pages: &[PageState], file_name: &str, binary_hash: u64, failed: &[FailedPage]) -> DoclingDocument {
    let elements: Vec<Element> = pages.iter().flat_map(assemble::assemble_page).collect();
    build_from_elements(pages, elements, file_name, binary_hash, failed)
}

/// [`build_document`] from already assembled elements (`assemble::assemble_page`
/// over the pages, in page order).
pub fn build_from_elements(
    pages: &[PageState],
    elements: Vec<Element>,
    file_name: &str,
    binary_hash: u64,
    failed: &[FailedPage],
) -> DoclingDocument {
    let sizes: HashMap<usize, (f64, f64)> = pages.iter().map(|p| (p.page_no, (p.width, p.height))).collect();
    let heights: HashMap<usize, f64> = sizes.iter().map(|(k, v)| (*k, v.1)).collect();
    let nodes = readingorder_elements(&elements, &sizes);

    // Page separators from each page's vector geometry.
    let mut separators = Vec::new();
    for p in pages {
        let on_page: Vec<RoNode> = nodes.iter().filter(|n| n.page_no == p.page_no).cloned().collect();
        separators.extend(reading_order::build_page_separators(p.page_no, p.width, p.height, &on_page, &p.page.shape_lines, &p.page.shape_boxes));
    }

    // Containers and their children.
    let refs: Vec<String> = elements.iter().map(|e| e.element_ref()).collect();
    let mut parent_of: HashMap<String, String> = HashMap::new();
    let mut ordered: Vec<(Option<String>, Vec<RoNode>)> = vec![(None, vec![])];
    for e in &elements {
        if !matches!(e.kind, Kind::Container) {
            continue;
        }
        let cref = e.element_ref();
        ordered.push((Some(cref.clone()), vec![]));
        for child in &e.cluster.children {
            parent_of.insert(format!("#/{}/{}", e.page_no, child.id), cref.clone());
        }
    }
    for n in &nodes {
        let p = parent_of.get(&refs[n.elem]).cloned();
        ordered.iter_mut().find(|(k, _)| *k == p).unwrap().1.push(n.clone());
    }
    for (p, sib) in ordered.iter_mut() {
        if sib.len() > 1 {
            *sib = reading_order::predict_reading_order(sib, if p.is_none() { Some(&separators) } else { None });
        }
    }

    // Leaves in order, for captions and footnotes.
    fn leaves(ordered: &[(Option<String>, Vec<RoNode>)], parent: Option<&String>, elements: &[Element], out: &mut Vec<RoNode>) {
        let sib = &ordered.iter().find(|(p, _)| p.as_ref() == parent).unwrap().1;
        for n in sib {
            if matches!(elements[n.elem].kind, Kind::Container) {
                let r = elements[n.elem].element_ref();
                leaves(ordered, Some(&r), elements, out);
            } else {
                out.push(n.clone());
            }
        }
    }
    let mut relation = Vec::new();
    leaves(&ordered, None, &elements, &mut relation);
    let captions = reading_order::predict_to_captions(&relation);
    let footnotes = reading_order::predict_to_footnotes(&relation);
    let mut merges: HashMap<i64, Vec<i64>> = HashMap::new();
    for (_, sib) in &ordered {
        if sib.len() > 1 {
            merges.extend(reading_order::predict_merges(sib));
        }
    }

    let ro_elements: Vec<&RoNode> = ordered.iter().flat_map(|(_, v)| v.iter()).collect();
    let cid_to_rel: HashMap<i64, RoNode> = ro_elements.iter().map(|r| (r.cid, (*r).clone())).collect();
    let excluded: HashSet<String> = ro_elements
        .iter()
        .filter(|r| captions.contains_key(&r.cid) || footnotes.contains_key(&r.cid))
        .map(|r| refs[r.elem].clone())
        .collect();
    let rich = match_table_pictures(&elements, &excluded);
    let rich_refs: HashSet<String> =
        rich.values().flat_map(|cells| cells.iter().flat_map(|(_, p)| p.iter().map(|&k| refs[k].clone()))).collect();
    let mut skippable: HashSet<i64> =
        captions.values().chain(footnotes.values()).chain(merges.values()).flatten().copied().collect();
    skippable.extend(ro_elements.iter().filter(|r| rich_refs.contains(&refs[r.elem])).map(|r| r.cid));

    let path = std::path::Path::new(file_name);
    let mut doc = DoclingDocument {
        name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        filename: file_name.to_string(),
        binary_hash,
        body: vec![],
        groups: vec![],
        texts: vec![],
        pictures: vec![],
        tables: vec![],
        pages: pages.iter().map(|p| (p.page_no, p.width, p.height)).collect(),
    };
    let ctx = Ctx {
        elements: &elements,
        heights,
        cid_to_rel,
        ordered,
        captions,
        footnotes,
        merges,
        skippable,
        rich,
    };
    ctx.materialize(&mut doc, None, NodeRef::Body);

    // Picture images, cropped from the scale-2 page image.
    let scale = 2.0;
    for p in doc.pictures.iter_mut() {
        let prov = &p.prov[0];
        let Some(page) = pages.iter().find(|q| q.page_no == prov.page_no) else { continue };
        let Some(img) = &page.image2 else { continue };
        let cb = prov.bbox.scaled(scale).to_top_left_origin(page.height * scale);
        let [x0, y0, x1, y1] = cb.as_tuple().map(|v| v.round_ties_even() as i64);
        let pixels = crop(img, x0, y0, x1, y1);
        p.image = Some(ImageRef {
            dpi: (72.0 * scale) as u32,
            width: pixels.width(),
            height: pixels.height(),
            uri: png_data_uri(&pixels),
            pixels,
        });
    }

    // _add_failed_pages_to_document.
    let mut missing: Vec<FailedPage> = failed.iter().copied().filter(|f| !doc.pages.iter().any(|p| p.0 == f.page_no)).collect();
    missing.sort_by_key(|f| f.page_no);
    doc.pages.extend(missing.iter().map(|f| (f.page_no, f.width, f.height)));
    doc
}
