//! Excel workbooks the way Docling 2.157 reads them: a port of
//! `docling/backend/msexcel_backend.py`, with openpyxl's loading rules
//! (`load_workbook(data_only=True)`) where the backend relies on them.
//! Builds the DoclingDocument items directly, like `dochtml`.
use super::*;
use anyhow::{Context, Result};
use roxmltree::{Document as Xml, Node};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Read;

mod chart;
mod pyval;
mod rich;
use pyval::Val;
use rich::rich_value_images;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

// ---------------------------------------------------------------- the package

pub(crate) struct Zip<'a> {
    z: zip::ZipArchive<Cursor<&'a [u8]>>,
    names: HashSet<String>,
}
impl<'a> Zip<'a> {
    fn new(data: &'a [u8]) -> Result<Self> {
        let z = zip::ZipArchive::new(Cursor::new(data))?;
        let names = z.file_names().map(String::from).collect();
        Ok(Zip { z, names })
    }
    pub(crate) fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }
    pub(crate) fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        let part = self.z.by_name(name)?;
        let limit = 256usize << 20;
        limits::check(
            Limit::ExpandedBytes,
            usize::try_from(part.size()).unwrap_or(usize::MAX),
            limit,
        )?;
        let mut b = vec![];
        part.take(limit as u64 + 1).read_to_end(&mut b)?;
        limits::check(Limit::ExpandedBytes, b.len(), limit)?;
        Ok(b)
    }
    pub(crate) fn text(&mut self, name: &str) -> Result<String> {
        let b = self.read(name)?;
        Ok(match String::from_utf8(b) {
            Ok(s) => s,
            Err(e) => {
                let b = e.into_bytes();
                // UTF-16 parts carry a byte order mark.
                if b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]) {
                    let (s, _) = if b[0] == 0xff {
                        encoding_rs::UTF_16LE.decode_with_bom_removal(&b[2..])
                    } else {
                        encoding_rs::UTF_16BE.decode_with_bom_removal(&b[2..])
                    };
                    s.into_owned()
                } else {
                    anyhow::bail!("{name} is not UTF-8")
                }
            }
        })
    }
}

pub(crate) fn local<'a>(n: Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}
/// Element children with this local name, as openpyxl's `from_tree` matches them.
pub(crate) fn kids<'a, 'b>(n: Node<'a, 'b>, name: &'b str) -> impl Iterator<Item = Node<'a, 'b>> {
    n.children()
        .filter(move |c| c.is_element() && local(*c) == name)
}
/// The last such child: a single-valued `Typed` field keeps the last one.
pub(crate) fn kid<'a, 'b>(n: Node<'a, 'b>, name: &'b str) -> Option<Node<'a, 'b>> {
    kids(n, name).last()
}
/// An attribute without a namespace.
pub(crate) fn att<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.namespace().is_none() && a.name() == name)
        .map(|a| a.value())
}
pub(crate) fn rel_att<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.namespace() == Some(REL) && a.name() == name)
        .map(|a| a.value())
}
/// lxml's `.text`: the text before the first child element.
pub(crate) fn lead_text<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    n.first_child()
        .filter(|c| c.is_text())
        .and_then(|c| c.text())
}
fn parse_xml(s: &str) -> Result<Xml<'_>> {
    Ok(Xml::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: u32::MAX,
            ..Default::default()
        },
    )?)
}

#[derive(Clone, Debug)]
pub(crate) struct Rel {
    pub id: String,
    pub typ: String,
    pub target: String,
}

fn normpath(path: &str) -> String {
    let abs = path.starts_with('/');
    let mut out: Vec<&str> = vec![];
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|l| *l != "..") {
                    out.pop();
                } else if !abs {
                    out.push("..")
                }
            }
            _ => out.push(p),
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
pub(crate) fn rels_path(path: &str) -> String {
    let (folder, obj) = path.rsplit_once('/').unwrap_or(("", path));
    if folder.is_empty() {
        format!("_rels/{obj}.rels")
    } else {
        format!("{folder}/_rels/{obj}.rels")
    }
}
/// openpyxl's `get_dependents`: targets made absolute within the package.
pub(crate) fn dependents(z: &mut Zip, rels: &str) -> Result<Vec<Rel>> {
    let s = z.text(rels)?;
    let doc = parse_xml(&s)?;
    let folder = rels.rsplit_once('/').map_or("", |(f, _)| f);
    let parent = folder.rsplit_once('/').map_or("", |(p, _)| p);
    let mut out = vec![];
    for r in kids(doc.root_element(), "Relationship") {
        let target = att(r, "Target").unwrap_or("");
        let target = if att(r, "TargetMode") == Some("External") {
            target.to_owned()
        } else if let Some(t) = target.strip_prefix('/') {
            t.to_owned()
        } else if parent.is_empty() {
            normpath(target)
        } else {
            normpath(&format!("{parent}/{target}"))
        };
        out.push(Rel {
            id: att(r, "Id").unwrap_or("").to_owned(),
            typ: att(r, "Type").unwrap_or("").to_owned(),
            target,
        });
    }
    Ok(out)
}
fn deps_of(z: &mut Zip, part: &str) -> Result<Vec<Rel>> {
    let p = rels_path(part);
    if z.has(&p) {
        dependents(z, &p)
    } else {
        Ok(vec![])
    }
}

// ---------------------------------------------------------------- the workbook

#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub value: Option<Val>,
    pub error: bool,
    style: usize,
    pub merged: bool,
}
impl Cell {
    fn empty(merged: bool) -> Cell {
        Cell {
            value: None,
            error: false,
            style: 0,
            merged,
        }
    }
}

pub(crate) struct Sheet {
    pub title: String,
    hidden: bool,
    pub chartsheet: bool,
    pub cells: BTreeMap<(i64, i64), Cell>,
    merged: Vec<[i64; 4]>,
    rels: Vec<Rel>,
    part: String,
}
impl Sheet {
    fn create(&mut self, row: i64, col: i64) -> &mut Cell {
        self.cells
            .entry((row, col))
            .or_insert_with(|| Cell::empty(false))
    }
}

pub(crate) struct Workbook {
    pub sheets: Vec<Sheet>,
    xf_formats: Vec<i64>,
    formats: Vec<String>,
    date_styles: HashSet<usize>,
    delta_styles: HashSet<usize>,
    mac: bool,
    active: usize,
    /// Images placed in cells, by `vm` index.
    rich: HashMap<i64, CellImage>,
}
impl Workbook {
    pub(crate) fn number_format(&self, style: usize) -> String {
        let id = self.xf_formats.get(style).copied().unwrap_or(0);
        if id < 164 {
            pyval::builtin_format(id).unwrap_or("General").to_owned()
        } else {
            self.formats
                .get((id - 164) as usize)
                .cloned()
                .unwrap_or_else(|| "General".into())
        }
    }
    pub(crate) fn sheet(&self, title: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.title == title)
    }
}

const WORKBOOK_TYPES: [&str; 4] = [
    "application/vnd.ms-excel.template.macroEnabled.main+xml",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml",
    "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
];

fn coordinate(s: &str) -> Option<(i64, i64)> {
    let t = s.strip_prefix('$').unwrap_or(s);
    let letters = t.bytes().take_while(u8::is_ascii_alphabetic).count();
    if !(1..=3).contains(&letters) {
        return None;
    }
    let rest = &t[letters..];
    let rest = rest.strip_prefix('$').unwrap_or(rest);
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut col = 0i64;
    for b in t[..letters].bytes() {
        col = col * 26 + (b.to_ascii_uppercase() - b'A' + 1) as i64;
    }
    Some((rest.parse().ok()?, col))
}
/// `range_boundaries`: (min_col, min_row, max_col, max_row), each optional.
pub(crate) fn range_boundaries(s: &str) -> Option<[Option<i64>; 4]> {
    let part = |p: &str| -> Option<(Option<i64>, Option<i64>)> {
        let t = p.strip_prefix('$').unwrap_or(p);
        let letters = t.bytes().take_while(u8::is_ascii_alphabetic).count();
        if letters > 3 {
            return None;
        }
        let rest = &t[letters..];
        let rest = rest.strip_prefix('$').unwrap_or(rest);
        if !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let col = (letters > 0).then(|| {
            t[..letters].bytes().fold(0i64, |c, b| {
                c * 26 + (b.to_ascii_uppercase() - b'A' + 1) as i64
            })
        });
        let row = if rest.is_empty() {
            None
        } else {
            Some(rest.parse().ok()?)
        };
        Some((col, row))
    };
    let (a, b) = match s.split_once(':') {
        Some((a, b)) => (part(a)?, Some(part(b)?)),
        None => (part(s)?, None),
    };
    let (min_col, min_row) = a;
    let (max_col, max_row) = match b {
        Some(b) => b,
        None => (min_col, min_row),
    };
    if min_col.is_none() && min_row.is_none() && max_col.is_none() && max_row.is_none() {
        return None;
    }
    Some([min_col, min_row, max_col, max_row])
}

/// openpyxl's `Text.content`: the plain `t`, then each run's `t`.
fn text_content(n: Node) -> String {
    let mut s = String::new();
    if let Some(t) = kid(n, "t") {
        s += lead_text(t).unwrap_or("");
    }
    for r in kids(n, "r") {
        if let Some(t) = kid(r, "t") {
            s += lead_text(t).unwrap_or("");
        }
    }
    s
}

struct Budget {
    remaining: i64,
}
impl Budget {
    /// `_RangeBudget.fit` on (min_row, min_col, max_row, max_col).
    fn fit(&mut self, r: [i64; 4], bounds: Option<[i64; 4]>) -> [i64; 4] {
        let covered = |r: [i64; 4]| {
            let (w, h) = (r[3] - r[1] + 1, r[2] - r[0] + 1);
            if w <= 0 || h <= 0 { 0 } else { w * h - 1 }
        };
        let mut r = r;
        let mut c = covered(r);
        if c <= self.remaining {
            self.remaining -= c;
            return r;
        }
        if let Some(b) = bounds {
            r = [
                r[0],
                r[1],
                r[0].max(r[2].min(b[2])),
                r[1].max(r[3].min(b[3])),
            ];
            c = covered(r);
        }
        if c > self.remaining {
            r = [r[0], r[1], r[0], r[1]];
            c = 0;
        }
        self.remaining -= c;
        r
    }
}

/// (min_row, min_col, max_row, max_col) of the cells with a value.
fn value_bounds(cells: &BTreeMap<(i64, i64), Cell>) -> Option<[i64; 4]> {
    let mut b: Option<[i64; 4]> = None;
    for (&(r, c), cell) in cells {
        if cell.value.is_none() {
            continue;
        }
        b = Some(match b {
            None => [r, c, r, c],
            Some(b) => [b[0].min(r), b[1].min(c), b[2].max(r), b[3].max(c)],
        });
    }
    b
}

const ERROR_CODES: [&str; 7] = [
    "#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A",
];

/// `Cell.value = text`, as a hyperlink sets it.
fn set_string(cell: &mut Cell, s: &str) -> Result<()> {
    let s: String = s.chars().take(32767).collect();
    anyhow::ensure!(
        !s.chars()
            .any(|c| matches!(c as u32, 0..=8 | 0x0b..=0x0c | 0x0e..=0x1f)),
        "illegal character in a hyperlink"
    );
    cell.error = ERROR_CODES.contains(&s.as_str()) && !(s.len() > 1 && s.starts_with('='));
    cell.value = Some(Val::Str(s));
    Ok(())
}

pub(crate) fn load(z: &mut Zip, options: &Options) -> Result<Workbook> {
    let ct = z.text("[Content_Types].xml")?;
    let ct = parse_xml(&ct)?;
    let overrides: Vec<(String, String)> = kids(ct.root_element(), "Override")
        .map(|o| {
            (
                att(o, "PartName").unwrap_or("").to_owned(),
                att(o, "ContentType").unwrap_or("").to_owned(),
            )
        })
        .collect();
    let find = |t: &str| {
        overrides
            .iter()
            .find(|(_, c)| c == t)
            .map(|(p, _)| p.trim_start_matches('/').to_owned())
    };
    let _ = PKG;
    let wb_part = WORKBOOK_TYPES
        .iter()
        .find_map(|t| find(t))
        .or_else(|| {
            kids(ct.root_element(), "Default")
                .any(|d| WORKBOOK_TYPES.contains(&att(d, "ContentType").unwrap_or("")))
                .then(|| "xl/workbook.xml".to_owned())
        })
        .context("the file holds no workbook part")?;
    // Shared strings
    let mut shared = vec![];
    if let Some(p) =
        find("application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml")
    {
        let s = z.text(&p)?;
        let doc = parse_xml(&s)?;
        for si in doc
            .descendants()
            .filter(|n| n.tag_name().namespace() == Some(MAIN) && local(*n) == "si")
        {
            shared.push(text_content(si).replace("x005F_", ""));
        }
    }
    // Workbook part
    let s = z.text(&wb_part)?;
    let doc = parse_xml(&s)?;
    let root = doc.root_element();
    let active = kid(root, "bookViews")
        .and_then(|b| kids(b, "workbookView").find_map(|v| att(v, "activeTab")))
        .and_then(|a| a.trim().parse().ok())
        .unwrap_or(0);
    let mac = kid(root, "workbookPr")
        .and_then(|p| att(p, "date1904"))
        .is_some_and(|v| matches!(v, "1" | "true"));
    let wb_rels = deps_of(z, &wb_part)?;
    let entries: Vec<(String, String, Option<String>)> = kid(root, "sheets")
        .map(|s| {
            kids(s, "sheet")
                .map(|n| {
                    (
                        att(n, "name").unwrap_or("").to_owned(),
                        att(n, "state").unwrap_or("visible").to_owned(),
                        rel_att(n, "id").map(String::from),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    // Styles
    let mut xf_formats = vec![0i64];
    let mut formats: Vec<String> = vec![];
    let mut date_styles = HashSet::new();
    let mut delta_styles = HashSet::new();
    if z.has("xl/styles.xml") {
        let s = z.text("xl/styles.xml")?;
        let doc = parse_xml(&s)?;
        let root = doc.root_element();
        let mut custom: HashMap<i64, String> = HashMap::new();
        if let Some(n) = kid(root, "numFmts") {
            for f in kids(n, "numFmt") {
                if let Some(id) = att(f, "numFmtId").and_then(|v| v.trim().parse().ok()) {
                    custom.insert(id, att(f, "formatCode").unwrap_or("").to_owned());
                }
            }
        }
        let xfs: Vec<i64> = kid(root, "cellXfs")
            .map(|n| {
                kids(n, "xf")
                    .map(|x| {
                        att(x, "numFmtId")
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !xfs.is_empty() {
            xf_formats.clear();
            for (idx, mut id) in xfs.into_iter().enumerate() {
                let fmt = if let Some(f) = custom.get(&id) {
                    if let Some(b) = pyval::builtin_reverse(f) {
                        id = b;
                    } else {
                        let at = formats.iter().position(|x| x == f).unwrap_or_else(|| {
                            formats.push(f.clone());
                            formats.len() - 1
                        });
                        id = at as i64 + 164;
                    }
                    Some(f.clone())
                } else {
                    pyval::builtin_format(id).map(String::from)
                };
                if let Some(f) = fmt {
                    if pyval::is_date_format(&f) {
                        date_styles.insert(idx);
                    }
                    if pyval::is_timedelta_format(&f) {
                        delta_styles.insert(idx);
                    }
                }
                xf_formats.push(id);
            }
        }
    }
    let mut wb = Workbook {
        sheets: vec![],
        xf_formats,
        formats,
        date_styles,
        delta_styles,
        mac,
        active,
        rich: rich_value_images(z, &wb_rels).unwrap_or_default(),
    };
    let rel_by_id: HashMap<&str, &Rel> = wb_rels.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut merged_budget = Budget { remaining: 100_000 };
    let mut link_budget = Budget { remaining: 10_000 };
    let total = entries.len();
    options.check(Limit::Pages, total as u64)?;
    for (name, state, id) in entries {
        options.check_cancelled()?;
        let Some(id) = id.filter(|i| !i.is_empty()) else {
            continue;
        };
        let rel = *rel_by_id
            .get(id.as_str())
            .context("missing sheet relationship")?;
        if !z.has(&rel.target) {
            continue;
        }
        let rels = deps_of(z, &rel.target)?;
        if rel.typ.contains("chartsheet") {
            wb.sheets.push(Sheet {
                title: name,
                hidden: false,
                chartsheet: true,
                cells: BTreeMap::new(),
                merged: vec![],
                rels,
                part: rel.target.clone(),
            });
            continue;
        }
        let mut sheet = Sheet {
            title: name,
            hidden: state != "visible",
            chartsheet: false,
            cells: BTreeMap::new(),
            merged: vec![],
            rels,
            part: rel.target.clone(),
        };
        let xml = z.text(&rel.target)?;
        read_sheet(
            &wb,
            &mut sheet,
            &xml,
            &shared,
            &mut merged_budget,
            &mut link_budget,
        )?;
        wb.sheets.push(sheet);
    }
    Ok(wb)
}

fn read_sheet(
    wb: &Workbook,
    sheet: &mut Sheet,
    xml: &str,
    shared: &[String],
    merged_budget: &mut Budget,
    link_budget: &mut Budget,
) -> Result<()> {
    let doc = parse_xml(xml)?;
    let main = |n: &Node, name: &str| n.tag_name().namespace() == Some(MAIN) && local(*n) == name;
    let mut row_counter = 0i64;
    let mut merge_refs: Vec<String> = vec![];
    let mut links: Vec<(String, Option<String>, Option<String>)> = vec![];
    let mut expanded = 0usize;
    for n in doc.descendants().filter(|n| n.is_element()) {
        if main(&n, "mergeCells") {
            merge_refs = kids(n, "mergeCell")
                .filter_map(|m| att(m, "ref").map(String::from))
                .collect();
        } else if main(&n, "hyperlinks") {
            links = kids(n, "hyperlink")
                .map(|h| {
                    (
                        att(h, "ref").unwrap_or("").to_owned(),
                        rel_att(h, "id").map(String::from),
                        att(h, "location").map(String::from),
                    )
                })
                .collect();
        } else if main(&n, "row") {
            row_counter = match att(n, "r") {
                Some(r) => match r.trim().parse::<i64>() {
                    Ok(v) => v,
                    Err(_) => {
                        let f: f64 = r.trim().parse().context("invalid row number")?;
                        anyhow::ensure!(f.fract() == 0.0, "invalid row number");
                        f as i64
                    }
                },
                None => row_counter + 1,
            };
            let mut col_counter = 0i64;
            for c in n.children().filter(|c| c.is_element()) {
                let t = att(c, "t").unwrap_or("n");
                let style: usize = match att(c, "s") {
                    Some(s) if !s.is_empty() => s.trim().parse().context("invalid style id")?,
                    _ => 0,
                };
                anyhow::ensure!(
                    style < wb.xf_formats.len(),
                    "a cell refers to a missing style"
                );
                let (row, col) = match att(c, "r") {
                    Some(r) => {
                        let (row, col) = coordinate(r).context("invalid cell coordinate")?;
                        col_counter = col;
                        (row, col)
                    }
                    None => {
                        col_counter += 1;
                        (row_counter, col_counter)
                    }
                };
                let raw = if t == "inlineStr" {
                    None
                } else {
                    c.children()
                        .find(|v| main(v, "v"))
                        .and_then(lead_text)
                        .filter(|s| !s.is_empty())
                };
                let mut error = t == "e";
                let value = match raw {
                    Some(v) => match t {
                        "n" => {
                            let num = if v.contains(['.', 'E', 'e']) {
                                Val::float(v)
                            } else {
                                Val::int(v)
                            }
                            .context("invalid number")?;
                            if wb.date_styles.contains(&style) {
                                match pyval::from_excel(
                                    &num,
                                    wb.mac,
                                    wb.delta_styles.contains(&style),
                                ) {
                                    Some(d) => Some(d),
                                    None => {
                                        error = true;
                                        Some(Val::Str("#VALUE!".into()))
                                    }
                                }
                            } else {
                                Some(num)
                            }
                        }
                        "s" => Some(Val::Str(
                            shared
                                .get(v.trim().parse::<usize>().context("invalid string index")?)
                                .context("missing shared string")?
                                .clone(),
                        )),
                        "b" => Some(Val::Bool(
                            v.trim().parse::<i64>().context("invalid boolean")? != 0,
                        )),
                        "d" => pyval::from_iso(v),
                        _ => Some(Val::Str(v.to_owned())),
                    },
                    None if t == "inlineStr" => c
                        .children()
                        .find(|v| main(v, "is"))
                        .map(|is| Val::Str(text_content(is))),
                    None => None,
                };
                if let Some(Val::Str(s)) = &value {
                    expanded = expanded.saturating_add(s.len() + 64);
                    limits::check(Limit::ExpandedBytes, expanded, limits::TEXT_LIMIT)?;
                }
                sheet.cells.insert(
                    (row, col),
                    Cell {
                        value,
                        error,
                        style,
                        merged: false,
                    },
                );
            }
        }
    }
    let bounds = if merge_refs.is_empty() && !links.iter().any(|l| l.0.contains(':')) {
        None
    } else {
        value_bounds(&sheet.cells)
    };
    for r in &merge_refs {
        let Some([Some(c1), Some(r1), Some(c2), Some(r2)]) = range_boundaries(r) else {
            anyhow::bail!("invalid merged range {r}")
        };
        sheet.create(r1, c1);
        let [_, _, r2, c2] = merged_budget.fit([r1, c1, r2, c2], bounds);
        limits::check(Limit::TableCells, sheet.cells.len(), 8 * limits::CELL_LIMIT)?;
        for row in r1..=r2 {
            for col in c1..=c2 {
                if (row, col) != (r1, c1) {
                    sheet.cells.insert((row, col), Cell::empty(true));
                }
            }
        }
        let range = [r1, c1, r2, c2];
        if !sheet.merged.contains(&range) {
            sheet.merged.push(range);
        }
    }
    for (reference, id, location) in links {
        let target = match id {
            Some(id) => Some(
                sheet
                    .rels
                    .iter()
                    .find(|r| r.id == id)
                    .context("unknown hyperlink relationship")?
                    .target
                    .clone(),
            ),
            None => None,
        };
        let text = target.or(location);
        if reference.contains(':') {
            let Some([Some(c1), Some(r1), Some(c2), Some(r2)]) = range_boundaries(&reference)
            else {
                continue;
            };
            let [r1, c1, r2, c2] = link_budget.fit([r1, c1, r2, c2], bounds);
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let cell = sheet.create(row, col);
                    if !cell.merged
                        && cell.value.is_none()
                        && let Some(t) = &text
                    {
                        set_string(cell, t)?;
                    }
                }
            }
        } else {
            let Some((row, col)) = coordinate(&reference) else {
                continue;
            };
            let mut at = (row, col);
            if sheet.create(row, col).merged {
                at = sheet
                    .merged
                    .iter()
                    .find(|m| (m[0]..=m[2]).contains(&row) && (m[1]..=m[3]).contains(&col))
                    .map(|m| (m[0], m[1]))
                    .context("a hyperlink on a merged cell outside its range")?;
            }
            let cell = sheet.create(at.0, at.1);
            if cell.value.is_none()
                && let Some(t) = &text
            {
                set_string(cell, t)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the document

pub(crate) struct Doc {
    pub texts: Vec<V>,
    pub groups: Vec<V>,
    pub tables: Vec<V>,
    pub pictures: Vec<V>,
    pub body: Vec<V>,
}
impl Doc {
    fn coll(&mut self, r: &str) -> (&mut Vec<V>, usize) {
        let (c, i) = r.trim_start_matches("#/").split_once('/').unwrap();
        let i = i.parse().unwrap();
        (
            match c {
                "texts" => &mut self.texts,
                "groups" => &mut self.groups,
                "tables" => &mut self.tables,
                _ => &mut self.pictures,
            },
            i,
        )
    }
    pub(crate) fn node(&mut self, r: &str) -> &mut V {
        let (c, i) = self.coll(r);
        &mut c[i]
    }
    pub(crate) fn add(
        &mut self,
        coll: &str,
        parent: Option<&str>,
        mut item: V,
        layer: &str,
    ) -> String {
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
        item["content_layer"] = json!(layer);
        match coll {
            "texts" => self.texts.push(item),
            "groups" => self.groups.push(item),
            "tables" => self.tables.push(item),
            _ => self.pictures.push(item),
        }
        match parent {
            None => self.body.push(json!({"$ref": r})),
            Some(p) => self.node(p)["children"]
                .as_array_mut()
                .unwrap()
                .push(json!({"$ref": r})),
        }
        r
    }
}
pub(crate) fn prov(page: usize, l: f64, t: f64, r: f64, b: f64, len: usize) -> V {
    json!([{"page_no":page,"bbox":{"l":l,"t":t,"r":r,"b":b,"coord_origin":"TOPLEFT"},"charspan":[0,len]}])
}
fn cell_prov(page: usize, col: i64, row: i64, cs: i64, rs: i64) -> V {
    prov(
        page,
        col as f64,
        row as f64,
        (col + cs) as f64,
        (row + rs) as f64,
        0,
    )
}
pub(crate) fn table_cell(
    text: &str,
    r: i64,
    c: i64,
    rs: i64,
    cs: i64,
    col_head: bool,
    row_head: bool,
) -> V {
    json!({"row_span":rs,"col_span":cs,"start_row_offset_idx":r,"end_row_offset_idx":r+rs,"start_col_offset_idx":c,"end_col_offset_idx":c+cs,"text":text,"column_header":col_head,"row_header":row_head,"row_section":false,"fillable":false})
}

#[derive(Clone)]
struct ExcelCell {
    row: i64,
    col: i64,
    text: String,
    row_span: i64,
    col_span: i64,
    image: Option<CellImage>,
}
/// An image placed in a cell: its archive member and alternative text.
#[derive(Clone, Debug)]
pub(crate) struct CellImage {
    target: String,
    alt: Option<String>,
}
struct ExcelTable {
    col: i64,
    row: i64,
    num_rows: i64,
    num_cols: i64,
    data: Vec<ExcelCell>,
}

struct MergedIndex {
    spans: HashMap<(i64, i64), (i64, i64)>,
    bounds: Option<[i64; 4]>,
}
impl MergedIndex {
    fn new(sheet: &Sheet, vb: Option<[i64; 4]>) -> Self {
        let mut spans = HashMap::new();
        let mut bounds: Option<[i64; 4]> = None;
        let mut remaining = 1000i64;
        for &m in &sheet.merged {
            let mut r = m;
            if let Some(b) = vb {
                let rows = r[2].min(b[2]) - r[0].max(b[0]);
                let cols = r[3].min(b[3]) - r[1].max(b[1]);
                let inside = if rows >= 0 && cols >= 0 {
                    (rows + 1) * (cols + 1)
                } else {
                    0
                };
                let outside = (r[3] - r[1] + 1) * (r[2] - r[0] + 1) - inside;
                if outside <= remaining {
                    remaining -= outside
                } else {
                    r = [
                        r[0],
                        r[1],
                        r[0].max(r[2].min(b[2])),
                        r[1].max(r[3].min(b[3])),
                    ];
                }
            }
            spans
                .entry((r[0] - 1, r[1] - 1))
                .or_insert((r[2] - r[0] + 1, r[3] - r[1] + 1));
            bounds = Some(match bounds {
                None => r,
                Some(b) => [
                    b[0].min(r[0]),
                    b[1].min(r[1]),
                    b[2].max(r[2]),
                    b[3].max(r[3]),
                ],
            });
        }
        MergedIndex { spans, bounds }
    }
}

struct Conv<'w> {
    wb: &'w Workbook,
    doc: Doc,
    fill_budget: i64,
    assets: Vec<Asset>,
    stem: String,
    chart_rows: HashMap<String, i64>,
    created: HashMap<usize, (i64, i64)>,
    cell_images: HashMap<(i64, i64), CellImage>,
    cell_refs: HashMap<String, Option<usize>>,
}

const FILL_RATIO: i64 = 4;

impl Conv<'_> {
    fn fill_fits(&mut self, empty: i64, content: i64) -> bool {
        let extra = empty - FILL_RATIO * content;
        if extra <= 0 {
            return true;
        }
        if extra > self.fill_budget {
            return false;
        }
        self.fill_budget -= extra;
        true
    }

    fn find_tables(&mut self, sheet: &Sheet) -> Result<Vec<ExcelTable>> {
        let vb = value_bounds(&sheet.cells);
        let index = MergedIndex::new(sheet, vb);
        let regions: Vec<[i64; 4]> = [vb, index.bounds].into_iter().flatten().collect();
        let bounds = if regions.is_empty() {
            [1, 1, 1, 1]
        } else {
            [
                regions.iter().map(|r| r[0]).min().unwrap(),
                regions.iter().map(|r| r[1]).min().unwrap(),
                regions.iter().map(|r| r[2]).max().unwrap(),
                regions.iter().map(|r| r[3]).max().unwrap(),
            ]
        };
        let (max_row, max_col) = (bounds[2], bounds[3]);
        let mut value_cols: HashMap<i64, Vec<i64>> = HashMap::new();
        let coords: Vec<(i64, i64)> = sheet
            .cells
            .keys()
            .copied()
            .filter(|&(r, c)| {
                (bounds[0]..=bounds[2]).contains(&r) && (bounds[1]..=bounds[3]).contains(&c)
            })
            .collect();
        for &(r, c) in &coords {
            if sheet.cells[&(r, c)].value.is_some() {
                value_cols.entry(r - 1).or_default().push(c - 1);
            }
        }
        let has_content = |r: i64, c: i64| -> bool {
            if r < 0 || c < 0 || r >= max_row || c >= max_col {
                return false;
            }
            match sheet.cells.get(&(r + 1, c + 1)) {
                None => index.spans.contains_key(&(r, c)),
                Some(cell) => {
                    cell.value.is_some() || cell.merged || index.spans.contains_key(&(r, c))
                }
            }
        };
        let mut visited: HashSet<(i64, i64)> = HashSet::new();
        let mut tables = vec![];
        let mut positions = 0usize;
        for &(r1, c1) in &coords {
            let (ri, rj) = (r1 - 1, c1 - 1);
            if sheet.cells[&(r1, c1)].value.is_none() || visited.contains(&(ri, rj)) {
                continue;
            }
            // Flood fill, gap tolerance 0.
            let mut queue = VecDeque::from([(ri, rj)]);
            let mut cells: HashSet<(i64, i64)> = HashSet::from([(ri, rj)]);
            let (mut min_r, mut max_r, mut min_c, mut max_c) = (ri, ri, rj, rj);
            while let Some((r, c)) = queue.pop_front() {
                min_r = min_r.min(r);
                max_r = max_r.max(r);
                min_c = min_c.min(c);
                max_c = max_c.max(c);
                for (dr, dc) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
                    let (nr, nc) = (r + dr, c + dc);
                    if cells.contains(&(nr, nc)) {
                        continue;
                    }
                    if has_content(nr, nc) {
                        cells.insert((nr, nc));
                        queue.push_back((nr, nc));
                    }
                }
            }
            let content = cells.len() as i64;
            let empty = (max_r + 1 - min_r) * (max_c + 1 - min_c) - content;
            let rects = if self.fill_fits(empty, content) {
                vec![[min_r, max_r, min_c, max_c]]
            } else {
                split_region(&cells)
            };
            for rect in rects {
                positions = positions
                    .saturating_add(((rect[1] - rect[0] + 1) * (rect[3] - rect[2] + 1)) as usize);
                limits::check(Limit::TableCells, positions, 8 * limits::CELL_LIMIT)?;
                let t = self.extract(sheet, rect, &index);
                for row in t.row..t.row + t.num_rows {
                    if let Some(cols) = value_cols.get(&row) {
                        for &c in cols {
                            if (t.col..t.col + t.num_cols).contains(&c) {
                                visited.insert((row, c));
                            }
                        }
                    }
                }
                tables.push(t);
            }
        }
        Ok(tables)
    }

    fn extract(&self, sheet: &Sheet, rect: [i64; 4], index: &MergedIndex) -> ExcelTable {
        let [min_r, max_r, min_c, max_c] = rect;
        let mut data = vec![];
        for ri in min_r..=max_r {
            for rj in min_c..=max_c {
                let cell = sheet.cells.get(&(ri + 1, rj + 1));
                if cell.is_some_and(|c| c.merged) {
                    continue;
                }
                let image = cell
                    .filter(|c| c.error)
                    .and_then(|_| self.cell_images.get(&(ri, rj)).cloned());
                let text = match cell {
                    _ if image.is_some() => String::new(),
                    Some(Cell {
                        value: Some(v),
                        style,
                        ..
                    }) => pyval::format_value(v, &self.wb.number_format(*style)),
                    _ => String::new(),
                };
                let (rs, cs) = index.spans.get(&(ri, rj)).copied().unwrap_or((1, 1));
                data.push(ExcelCell {
                    row: ri - min_r,
                    col: rj - min_c,
                    text,
                    image,
                    row_span: rs.min(max_r + 1 - ri).max(1),
                    col_span: cs.min(max_c + 1 - rj).max(1),
                });
            }
        }
        ExcelTable {
            col: min_c,
            row: min_r,
            num_rows: max_r + 1 - min_r,
            num_cols: max_c + 1 - min_c,
            data,
        }
    }

    fn sheet(&mut self, z: &mut Zip, si: usize, page: usize) -> Result<()> {
        let wb = self.wb;
        let sheet = &wb.sheets[si];
        let layer = if sheet.hidden { "invisible" } else { "body" };
        let group = self.doc.add(
            "groups",
            None,
            json!({"name": sheet.title, "label": "sheet"}),
            layer,
        );
        if !sheet.chartsheet {
            self.cell_images = self.find_cell_images(z, sheet);
            for table in self.find_tables(sheet)? {
                let (title, table) = split_section_label(table);
                if let Some(t) = title {
                    let p = cell_prov(page, table.col + t.col, table.row - 1, t.col_span, 1);
                    self.doc.add(
                        "texts",
                        Some(&group),
                        json!({"label":"text","prov":p,"orig":t.text,"text":t.text}),
                        layer,
                    );
                }
                let item = self.doc.add(
                    "tables",
                    Some(&group),
                    json!({"label":"table","prov":cell_prov(page, table.col, table.row, table.num_cols, table.num_rows),
                        "captions":[],"references":[],"footnotes":[],"annotations":[],
                        "data":{"table_cells":[],"num_rows":table.num_rows,"num_cols":table.num_cols}}),
                    layer,
                );
                let mut cells = vec![];
                for c in &table.data {
                    let mut cell = table_cell(
                        &c.text,
                        c.row,
                        c.col,
                        c.row_span,
                        c.col_span,
                        c.row == 0,
                        false,
                    );
                    if let Some(image) = &c.image {
                        let p = cell_prov(
                            page,
                            table.col + c.col,
                            table.row + c.row,
                            c.col_span,
                            c.row_span,
                        );
                        let picture = self.cell_picture(image, &item, p, layer);
                        cell["ref"] = json!({"$ref": picture});
                    }
                    cells.push(cell);
                }
                self.doc.node(&item)["data"]["table_cells"] = V::Array(cells);
            }
            self.images(z, sheet, &group, page, layer)?;
        }
        chart::charts(self, z, si, &group, page, layer)?;
        // Sort the sheet's children by their top row (stable).
        let children = self.doc.node(&group)["children"]
            .as_array()
            .unwrap()
            .clone();
        let mut keyed: Vec<(f64, V)> = children
            .into_iter()
            .map(|c| {
                let r = c["$ref"].as_str().unwrap().to_owned();
                let item = self.doc.node(&r);
                let top = item["prov"]
                    .as_array()
                    .and_then(|p| p.iter().find(|p| p["page_no"] == json!(page)))
                    .and_then(|p| p["bbox"]["t"].as_f64())
                    .unwrap_or(f64::INFINITY);
                (top, c)
            })
            .collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.doc.node(&group)["children"] = V::Array(keyed.into_iter().map(|k| k.1).collect());
        Ok(())
    }

    fn images(
        &mut self,
        z: &mut Zip,
        sheet: &Sheet,
        group: &str,
        page: usize,
        layer: &str,
    ) -> Result<()> {
        let drawing_type = format!("{REL}/drawing");
        let image_type = format!("{REL}/image");
        for rel in sheet.rels.iter().filter(|r| r.typ == drawing_type) {
            let Some(drawing) = Drawing::read(z, &rel.target)? else {
                continue;
            };
            for (embed, anchor) in drawing.blips {
                let dep = drawing
                    .deps
                    .iter()
                    .find(|d| d.id == embed)
                    .context("unknown image relationship")?;
                if dep.typ != image_type {
                    continue;
                }
                let bytes = z.read(&dep.target)?;
                let Some(img) = raster(&bytes) else { continue };
                let i = self.assets.len();
                let Ok(asset) = Asset::encode(&self.stem, i, &img) else {
                    continue;
                };
                let (w, h) = (asset.width, asset.height);
                self.assets.push(asset);
                self.doc.add(
                    "pictures",
                    Some(group),
                    json!({"label":"picture","prov":prov(page, anchor[0] as f64, anchor[1] as f64, anchor[2] as f64, anchor[3] as f64, 0),
                        "captions":[],"references":[],"footnotes":[],"annotations":[],
                        "image":{"mimetype":"image/png","dpi":72,"size":{"width":w as f64,"height":h as f64},"uri":format!("docmill-asset:{i}")}}),
                    layer,
                );
            }
        }
        Ok(())
    }
}

/// An image openpyxl keeps and Pillow's raster decoders then read.
fn raster(bytes: &[u8]) -> Option<image::DynamicImage> {
    use image::ImageFormat::*;
    let f = image::guess_format(bytes).ok()?;
    if !matches!(f, Png | Jpeg | Gif | Bmp | Tiff | WebP) {
        return None;
    }
    match image::load_from_memory_with_format(bytes, f) {
        Ok(img) => Some(img),
        Err(_) if f == Tiff => crate::paltiff::load(bytes).map(|(img, _)| img),
        Err(_) => None,
    }
}

/// A drawing part: its blips and chart references with their anchors,
/// in openpyxl's order (absolute, then one-cell, then two-cell anchors).
pub(crate) struct Drawing {
    pub blips: Vec<(String, [i64; 4])>,
    pub charts: Vec<(String, [i64; 4])>,
    pub deps: Vec<Rel>,
}
impl Drawing {
    pub(crate) fn read(z: &mut Zip, path: &str) -> Result<Option<Drawing>> {
        let s = z.text(path)?;
        let doc = parse_xml(&s)?;
        let root = doc.root_element();
        let point = |n: Option<Node>| -> (i64, i64) {
            let get = |k| {
                n.and_then(|n| kid(n, k))
                    .and_then(lead_text)
                    .and_then(|t| t.trim().parse().ok())
                    .unwrap_or(0)
            };
            (get("col"), get("row"))
        };
        let mut blips = vec![];
        let mut charts = vec![];
        for kind in ["absoluteAnchor", "oneCellAnchor", "twoCellAnchor"] {
            for a in kids(root, kind) {
                let (fc, fr) = point(kid(a, "from"));
                let bbox = match kind {
                    "twoCellAnchor" => {
                        let (tc, tr) = point(kid(a, "to"));
                        [fc, fr, tc + 1, tr + 1]
                    }
                    "oneCellAnchor" => [fc, fr, fc + 1, fr + 1],
                    _ => [0, 0, 0, 0],
                };
                if let Some(g) = kid(a, "graphicFrame")
                    && let Some(c) = kid(g, "graphic")
                        .and_then(|g| kid(g, "graphicData"))
                        .and_then(|g| kid(g, "chart"))
                    && let Some(id) = rel_att(c, "id")
                {
                    charts.push((id.to_owned(), bbox));
                }
                let pic = kid(a, "pic").or_else(|| kid(a, "grpSp").and_then(|g| kid(g, "pic")));
                if let Some(blip) = pic
                    .and_then(|p| kid(p, "blipFill"))
                    .and_then(|b| kid(b, "blip"))
                    && let Some(embed) = rel_att(blip, "embed").filter(|e| !e.is_empty())
                {
                    blips.push((embed.to_owned(), bbox));
                }
            }
        }
        let deps = deps_of(z, path)?;
        Ok(Some(Drawing {
            blips,
            charts,
            deps,
        }))
    }
}

fn split_region(cells: &HashSet<(i64, i64)>) -> Vec<[i64; 4]> {
    let mut by_row: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for &(r, c) in cells {
        by_row.entry(r).or_default().push(c);
    }
    let mut rects = vec![];
    let mut band: Option<[i64; 4]> = None;
    let mut count = 0i64;
    let mut first_cols: Vec<i64> = vec![];
    let close = |band: Option<[i64; 4]>, count: i64, first: &[i64], rects: &mut Vec<[i64; 4]>| {
        let Some(b) = band else { return };
        let area = (b[1] + 1 - b[0]) * (b[3] + 1 - b[2]);
        if area - count <= FILL_RATIO * count {
            rects.push(b);
            return;
        }
        let (mut start, mut prev) = (first[0], first[0]);
        for &c in &first[1..] {
            if c - prev > 1 {
                rects.push([b[0], b[1], start, prev]);
                start = c;
            }
            prev = c;
        }
        rects.push([b[0], b[1], start, prev]);
    };
    for (row, mut cols) in by_row {
        cols.sort_unstable();
        if let Some(b) = band {
            let grown = [
                b[0],
                row,
                b[2].min(cols[0]),
                b[3].max(*cols.last().unwrap()),
            ];
            let gc = count + cols.len() as i64;
            let area = (grown[1] + 1 - grown[0]) * (grown[3] + 1 - grown[2]);
            if area - gc <= FILL_RATIO * gc {
                band = Some(grown);
                count = gc;
                continue;
            }
            close(band, count, &first_cols, &mut rects);
        }
        band = Some([row, row, cols[0], *cols.last().unwrap()]);
        count = cols.len() as i64;
        first_cols = cols;
    }
    close(band, count, &first_cols, &mut rects);
    rects
}

fn split_section_label(t: ExcelTable) -> (Option<ExcelCell>, ExcelTable) {
    if t.num_rows < 2 || t.num_cols < 2 {
        return (None, t);
    }
    let first: Vec<&ExcelCell> = t
        .data
        .iter()
        .filter(|c| c.row == 0 && (!pyval_strip(&c.text).is_empty() || c.image.is_some()))
        .collect();
    if first.len() != 1 {
        return (None, t);
    }
    let title = first[0].clone();
    if title.col != 0 || title.row_span != 1 || title.col_span <= 1 || title.col_span > t.num_cols {
        return (None, t);
    }
    let heads = t
        .data
        .iter()
        .filter(|c| c.row == 1 && !pyval_strip(&c.text).is_empty() && c.col_span == 1)
        .count();
    if heads < 2 {
        return (None, t);
    }
    let data = t
        .data
        .into_iter()
        .filter(|c| c.row > 0)
        .map(|mut c| {
            c.row -= 1;
            c
        })
        .collect();
    (
        Some(title),
        ExcelTable {
            col: t.col,
            row: t.row + 1,
            num_rows: t.num_rows - 1,
            num_cols: t.num_cols,
            data,
        },
    )
}
fn pyval_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

pub fn read(d: &mut Document, data: &[u8], options: &Options) -> Result<()> {
    let mut z = Zip::new(data)?;
    let wb = load(&mut z, options)?;
    let mut conv = Conv {
        wb: &wb,
        doc: Doc {
            texts: vec![],
            groups: vec![],
            tables: vec![],
            pictures: vec![],
            body: vec![],
        },
        fill_budget: 100_000,
        assets: vec![],
        stem: d.name.clone(),
        chart_rows: HashMap::new(),
        created: HashMap::new(),
        cell_images: HashMap::new(),
        cell_refs: HashMap::new(),
    };
    let mut pages = serde_json::Map::new();
    let total = wb.sheets.len();
    for si in 0..total {
        options.check_cancelled()?;
        let page = si + 1;
        let (texts, tables, pictures) = (
            conv.doc.texts.len(),
            conv.doc.tables.len(),
            conv.doc.pictures.len(),
        );
        conv.sheet(&mut z, si, page)?;
        let (mut w, mut h) = (0f64, 0f64);
        for item in conv.doc.texts[texts..]
            .iter()
            .chain(&conv.doc.tables[tables..])
            .chain(&conv.doc.pictures[pictures..])
        {
            for p in item["prov"].as_array().into_iter().flatten() {
                if p["page_no"] == json!(page) {
                    w = w.max(p["bbox"]["r"].as_f64().unwrap_or(0.));
                    h = h.max(p["bbox"]["b"].as_f64().unwrap_or(0.));
                }
            }
        }
        pages.insert(
            page.to_string(),
            json!({"size":{"width":w,"height":h},"page_no":page}),
        );
        options.completed(page, total)?;
    }
    let Conv { doc, assets, .. } = conv;
    d.assets = assets;
    d.graph = Some(json!({
        "texts": doc.texts, "groups": doc.groups, "tables": doc.tables,
        "pictures": doc.pictures, "body": doc.body, "pages": pages,
    }));
    Ok(())
}
