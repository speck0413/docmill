//! TFPredictor.predict after the network: CellMatcher (tf_cell_matcher.py), the
//! MatchingPostProcessor (matching_post_processor.py), _generate_tf_response,
//! _merge_tf_output and _compress_row_col_indexes. Ported statement by statement with
//! the same float64 arithmetic and the same iteration orders, since every tie and
//! every threshold decides which cell a word lands in.

use super::otsl;
use std::collections::{HashMap, HashSet};

/// A word (Docling "token"): id, text and [l, t, r, b] in scale-2 page pixels, top-left origin.
#[derive(Clone, Debug)]
pub struct Pdf {
    pub id: i64,
    pub text: String,
    pub bbox: [f64; 4],
}

/// A table cell dict of CellMatcher._build_table_cells and the post-processor.
#[derive(Clone, Debug)]
struct TCell {
    cell_id: i64,
    row_id: i64,
    column_id: i64,
    bbox: [f64; 4],
    cell_class: i64,
    label: String,
    colspan: Option<i64>,
    rowspan: Option<i64>,
}

/// One match: the table cell and its iopdf (intersection match) or orphan "post" score.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Match {
    table_cell_id: i64,
    score: f64,
}

/// A dict keyed by pdf cell id, kept in insertion order as Python's dict is.
#[derive(Clone, Debug, Default)]
struct Matches {
    keys: Vec<i64>,
    lists: HashMap<i64, Vec<Match>>,
}

impl Matches {
    fn contains(&self, k: i64) -> bool {
        self.lists.contains_key(&k)
    }
    fn entry(&mut self, k: i64) -> &mut Vec<Match> {
        if !self.lists.contains_key(&k) {
            self.keys.push(k);
        }
        self.lists.entry(k).or_default()
    }
    fn set(&mut self, k: i64, v: Vec<Match>) {
        *self.entry(k) = v;
    }
    fn iter(&self) -> impl Iterator<Item = (i64, &Vec<Match>)> {
        self.keys.iter().map(|k| (*k, &self.lists[k]))
    }
    fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// One cell of the TFPredictor response after _merge_tf_output and the index compression.
#[derive(Clone, Debug)]
pub struct TfCell {
    pub bbox: [f64; 4],
    pub row_span: i64,
    pub col_span: i64,
    pub start_row_offset_idx: i64,
    pub end_row_offset_idx: i64,
    pub start_col_offset_idx: i64,
    pub end_col_offset_idx: i64,
    /// The tokens of the words matched to the cell, in pdf cell id order.
    pub tokens: Vec<String>,
    /// The pdf cell id of each token.
    pub token_ids: Vec<i64>,
    pub column_header: bool,
    pub row_header: bool,
    pub row_section: bool,
}

/// Python's round() on a float: half to even.
fn py_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

/// statistics.median
fn median(v: &[f64]) -> f64 {
    let mut d = v.to_vec();
    d.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = d.len();
    if n % 2 == 1 { d[n / 2] } else { (d[n / 2 - 1] + d[n / 2]) / 2.0 }
}

/// tf_cell_matcher.find_intersection
fn find_intersection(b1: &[f64; 4], b2: &[f64; 4]) -> Option<[f64; 4]> {
    if b1[2] < b2[0] || b2[2] < b1[0] || b1[1] > b2[3] || b2[1] > b1[3] {
        return None;
    }
    Some([b1[0].max(b2[0]), b1[1].max(b2[1]), b1[2].min(b2[2]), b1[3].min(b2[3])])
}

/// Python's max(a, b) / min(a, b) on floats: the first argument unless the second is
/// strictly greater / smaller (f64::max differs only for NaN, which cannot occur here,
/// but keep the order explicit).
fn pmax(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}
fn pmin(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// CellMatcher._translate_bboxes: [0, 1] table-image boxes to page pixels.
fn translate_bboxes(tb: &[f64; 4], boxes: &[[f64; 4]]) -> Vec<[f64; 4]> {
    let w = tb[2] - tb[0];
    let h = tb[3] - tb[1];
    boxes
        .iter()
        .map(|b| {
            // t_mask + m * b, columns reordered [0, 3, 2, 1]
            let p = [tb[0] + w * b[0], tb[3] + (-h) * b[3], tb[0] + w * b[2], tb[3] + (-h) * b[1]];
            let t_height = tb[3];
            [p[0], t_height - p[3] + tb[1], p[2], t_height - p[1] + tb[1]]
        })
        .collect()
}

/// CellMatcher._build_table_cells in OTSL mode.
fn build_table_cells(html: &[String], rs: &[String], bboxes: &[[f64; 4]], classes: &[i64]) -> anyhow::Result<Vec<TCell>> {
    let spans = otsl::html_spans(html)?;
    let mut cells = Vec::new();
    let (mut cell_id, mut row_id, mut column_id) = (0i64, 0i64, 0i64);
    for tag in rs {
        if tag == "nl" {
            row_id += 1;
            column_id = 0;
        }
        if ["fcel", "ecel", "xcel", "ched", "rhed", "srow"].contains(&tag.as_str()) {
            let bbox = bboxes.get(cell_id as usize).copied().unwrap_or([0.0; 4]);
            let cell_class = classes.get(cell_id as usize).copied().unwrap_or(2);
            let (c, r) = spans.get(&cell_id).copied().unwrap_or((0, 0));
            cells.push(TCell {
                cell_id,
                row_id,
                column_id,
                bbox,
                cell_class,
                label: tag.clone(),
                colspan: (c > 0).then_some(c),
                rowspan: (r > 0).then_some(r),
            });
            cell_id += 1;
        }
        if tag != "nl" {
            column_id += 1;
        }
    }
    Ok(cells)
}

/// CellMatcher._intersection_over_pdf_match
fn intersection_match(cells: &[TCell], pdf: &[Pdf]) -> Matches {
    let areas: Vec<f64> = pdf.iter().map(|p| (p.bbox[2] - p.bbox[0]) * (p.bbox[3] - p.bbox[1])).collect();
    let mut m = Matches::default();
    for c in cells {
        for (j, p) in pdf.iter().enumerate() {
            let Some(i) = find_intersection(&c.bbox, &p.bbox) else { continue };
            let ia = (i[2] - i[0]) * (i[3] - i[1]);
            let mut iopdf = 0.0;
            if areas[j] > 0.0 {
                iopdf = ia / areas[j];
            }
            if iopdf > 0.0 {
                let mt = Match { table_cell_id: c.cell_id, score: iopdf };
                let list = m.entry(p.id);
                if !list.contains(&mt) {
                    list.push(mt);
                }
            }
        }
    }
    m
}

/// Everything CellMatcher.match_cells and MatchingPostProcessor.process produce that
/// _generate_tf_response reads.
struct Matched {
    table_cells: Vec<TCell>,
    matches: Matches,
    pdf_cells: Vec<Pdf>,
}

fn dimension(cells: &[TCell]) -> (i64, i64, i64) {
    let (mut columns, mut rows, mut max_id) = (1, 1, 0);
    for c in cells {
        if c.column_id > columns {
            columns = c.column_id;
        }
        if c.row_id > rows {
            rows = c.row_id;
        }
        if c.cell_id > max_id {
            max_id = c.cell_id;
        }
    }
    (columns + 1, rows + 1, max_id)
}

/// _get_good_bad_cells_in_column. A good cell is listed once per (pdf cell, match) that
/// names it, as the Python loop appends it.
fn good_bad(cells: &[TCell], column: i64, matches: &Matches) -> (Vec<TCell>, Vec<TCell>) {
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for c in cells.iter().filter(|c| c.column_id == column) {
        let mut bad_match = true;
        let allow = c.cell_class > 1;
        for (_, list) in matches.iter() {
            if allow {
                for m in list {
                    if m.table_cell_id == c.cell_id {
                        good.push(c.clone());
                        bad_match = false;
                    }
                }
            }
        }
        if bad_match {
            bad.push(c.clone());
        }
    }
    (good, bad)
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Middle,
    Right,
}

fn find_alignment(cells: &[TCell]) -> Align {
    if cells.is_empty() {
        return Align::Left;
    }
    let lefts: Vec<f64> = cells.iter().map(|c| c.bbox[0]).collect();
    let rights: Vec<f64> = cells.iter().map(|c| c.bbox[2]).collect();
    let middles: Vec<f64> = cells.iter().map(|c| (c.bbox[0] + c.bbox[2]) / 2.0).collect();
    let spread = |v: &[f64]| v.iter().copied().fold(v[0], pmax) - v.iter().copied().fold(v[0], pmin);
    let deltas = [spread(&lefts), spread(&middles), spread(&rights)];
    let min = deltas.iter().copied().fold(deltas[0], pmin);
    match deltas.iter().position(|d| *d == min).unwrap() {
        0 => Align::Left,
        1 => Align::Middle,
        _ => Align::Right,
    }
}

/// _get_median_pos_size: (median_x, median_width) are all process() uses.
fn median_pos_size(cells: &[TCell], align: Align) -> (f64, f64, f64, f64) {
    let (mut xs, mut ys, mut ws, mut hs) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for c in cells {
        if c.rowspan.is_none() && c.colspan.is_none() && c.cell_class > 1 {
            let x = match align {
                Align::Left => c.bbox[0],
                Align::Middle => (c.bbox[2] + c.bbox[0]) / 2.0,
                Align::Right => c.bbox[2],
            };
            xs.push(x);
            ys.push(c.bbox[1]);
            ws.push(c.bbox[2] - c.bbox[0]);
            hs.push(c.bbox[3] - c.bbox[1]);
        }
    }
    let med = |v: &Vec<f64>, d: f64| if v.is_empty() { d } else { median(v) };
    (med(&xs, 0.0), med(&ys, 0.0), med(&ws, 1.0), med(&hs, 1.0))
}

/// _move_cells_to_left_pos with rescale=False, as process() calls it.
fn move_cells(cells: &[TCell], median_x: f64, align: Align) -> Vec<TCell> {
    cells
        .iter()
        .map(|c| {
            let [x1, y1, x2, y2] = c.bbox;
            let ow = x2 - x1;
            let (nx1, nx2) = match align {
                Align::Left => (median_x, median_x + ow),
                Align::Middle => {
                    let a = median_x - ow / 2.0;
                    (a, a + ow)
                }
                Align::Right => (median_x - ow, median_x),
            };
            TCell { bbox: [nx1, y1, nx2, y2], ..c.clone() }
        })
        .collect()
}

/// _deduplicate_cells
fn deduplicate(tab_columns: i64, cells: &[TCell], iou: &Matches, ioc: &Matches) -> (Vec<TCell>, Matches) {
    let mut pdf_in_cols: Vec<Vec<i64>> = Vec::new();
    let mut scores: Vec<f64> = Vec::new();
    for col in 0..tab_columns {
        let col_cells: Vec<i64> = cells.iter().filter(|c| c.column_id == col).map(|c| c.cell_id).collect();
        let (mut s_iou, mut s_ioc) = (0.0f64, 0.0f64);
        let mut ids: HashSet<i64> = HashSet::new();
        for (k, list) in iou.iter() {
            for m in list {
                if col_cells.contains(&m.table_cell_id) {
                    s_iou += m.score;
                    ids.insert(k);
                }
            }
        }
        for (k, list) in ioc.iter() {
            for m in list {
                if col_cells.contains(&m.table_cell_id) {
                    s_ioc += m.score;
                    ids.insert(k);
                }
            }
        }
        pdf_in_cols.push(ids.into_iter().collect());
        scores.push(s_iou + s_ioc);
    }
    let mut eliminate = Vec::new();
    for cl in 0..(tab_columns - 1).max(0) as usize {
        let (a, b) = (&pdf_in_cols[cl], &pdf_in_cols[cl + 1]);
        let inter = a.iter().filter(|x| b.contains(x)).count();
        let mut prc = 0.0;
        if !a.is_empty() {
            prc = inter as f64 / a.len() as f64;
        }
        if prc > 0.6 {
            if scores[cl] >= scores[cl + 1] {
                eliminate.push(cl as i64 + 1);
            }
            if scores[cl + 1] > scores[cl] {
                eliminate.push(cl as i64);
            }
        }
    }
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    for c in cells {
        if eliminate.contains(&c.column_id) {
            removed.push(c.cell_id);
        } else {
            kept.push(c.clone());
        }
    }
    let mut new = Matches::default();
    for (k, list) in ioc.iter() {
        let l: Vec<Match> = list.iter().filter(|m| !removed.contains(&m.table_cell_id)).copied().collect();
        if !l.is_empty() {
            new.set(k, l);
        }
    }
    (kept, new)
}

/// _do_final_asignment: each pdf cell keeps its highest iopdf match (the first on ties).
fn final_assignment(ioc: &Matches) -> Matches {
    let mut new = Matches::default();
    for (k, list) in ioc.iter() {
        let mut best = list[0];
        for m in &list[1..] {
            if m.score > best.score {
                best = *m;
            }
        }
        new.set(k, vec![best]);
    }
    new
}

fn merge_two(a: &[f64; 4], b: &[f64; 4]) -> [f64; 4] {
    [pmin(a[0], b[0]), pmin(a[1], b[1]), pmax(a[2], b[2]), pmax(a[3], b[3])]
}

/// _align_table_cells_to_pdf: each matched table cell takes the union of its words' boxes;
/// cells without a match are dropped.
fn align_to_pdf(cells: &[TCell], pdf: &[Pdf], matches: &Matches) -> Vec<TCell> {
    let pdf_box: HashMap<i64, [f64; 4]> = pdf.iter().map(|p| (p.id, p.bbox)).collect();
    let mut by_id: HashMap<i64, &TCell> = HashMap::new();
    for c in cells {
        by_id.insert(c.cell_id, c);
    }
    let mut new: Vec<TCell> = Vec::new();
    for (k, list) in matches.iter() {
        let mut ids: Vec<i64> = Vec::new();
        for m in list {
            if !ids.contains(&m.table_cell_id) {
                ids.push(m.table_cell_id);
            }
        }
        let Some(b) = pdf_box.get(&k) else { continue };
        for id in ids {
            let Some(c) = by_id.get(&id) else { continue };
            new.push(TCell { bbox: *b, ..(*c).clone() });
        }
    }
    let mut boxes: HashMap<i64, Vec<[f64; 4]>> = HashMap::new();
    for c in &new {
        boxes.entry(c.cell_id).or_default().push(c.bbox);
    }
    let mut out = Vec::new();
    let mut done = HashSet::new();
    for mut c in new {
        if !done.insert(c.cell_id) {
            continue;
        }
        let bs = &boxes[&c.cell_id];
        if bs.len() > 1 {
            let f = |i: usize, mx: bool| {
                let mut v = bs[0][i];
                for b in &bs[1..] {
                    v = if mx { pmax(v, b[i]) } else { pmin(v, b[i]) };
                }
                v
            };
            c.bbox = [f(0, false), f(1, false), f(2, true), f(3, true)];
        }
        out.push(c);
    }
    out
}

/// _attach_orphan_to_cell
#[allow(clippy::too_many_arguments)]
fn attach_orphan(
    pdf_id: i64,
    row: i64,
    col: i64,
    confidence: f64,
    pdf_bbox: [f64; 4],
    cells: &mut Vec<TCell>,
    matches: &mut Matches,
    max_cell_id: &mut i64,
) {
    let mut id = -1;
    if let Some(t) = cells.iter().find(|c| c.row_id == row && c.column_id == col) {
        id = t.cell_id;
        for c in cells.iter_mut() {
            if c.cell_id == id {
                c.bbox = merge_two(&c.bbox, &pdf_bbox);
            }
        }
    }
    if id < 0 {
        *max_cell_id += 1;
        id = *max_cell_id;
        cells.push(TCell {
            bbox: pdf_bbox,
            cell_id: id,
            column_id: col,
            label: "body".into(),
            row_id: row,
            cell_class: 2,
            colspan: None,
            rowspan: None,
        });
    }
    matches.set(pdf_id, vec![Match { table_cell_id: id, score: confidence }]);
}

/// The band bookkeeping of _pick_orphan_cells, shared by rows and columns.
#[derive(Default)]
struct Bands {
    ids: Vec<Vec<i64>>,
    depth: Vec<Vec<i64>>,
    bbox: Vec<Vec<[f64; 4]>>,
    used_ids: Vec<i64>,
    used_band: Vec<usize>,
}

impl Bands {
    /// One band's pass over the orphans; `inside` decides whether a word falls in it.
    fn scan(&mut self, band: usize, lo: f64, hi: f64, pdf: &[Pdf], matches: &Matches, rows: bool) {
        let (mut ids, mut depths, mut boxes) = (Vec::new(), Vec::new(), Vec::new());
        for p in pdf {
            if matches.contains(p.id) {
                continue;
            }
            let (a, b) = if rows { (p.bbox[1], p.bbox[3]) } else { (p.bbox[0], p.bbox[2]) };
            let centroid_band = (hi + lo) / 2.0;
            let centroid_cell = (b + a) / 2.0;
            let mut within = false;
            let mut depth = -1.0;
            if a >= lo && a <= hi {
                depth = (centroid_band - centroid_cell).abs();
                within = true;
            }
            if b >= lo && b <= hi {
                depth = (centroid_band - centroid_cell).abs();
                within = true;
            }
            let spans = if rows { a <= lo && b >= hi } else { a < lo && b > hi };
            if spans {
                depth = (centroid_band - centroid_cell).abs();
                within = true;
            }
            if !within {
                continue;
            }
            if let Some(ui) = self.used_ids.iter().position(|x| *x == p.id) {
                let i1 = self.used_band[ui];
                if self.ids.len() > i1 {
                    let i2 = self.ids[i1].iter().position(|x| *x == p.id).expect("orphan listed in its band");
                    if py_round(depth) < self.depth[i1][i2] {
                        self.ids[i1].remove(i2);
                        self.depth[i1].remove(i2);
                        self.bbox[i1].remove(i2);
                        self.used_ids.remove(ui);
                        self.used_band.remove(ui);
                        self.used_ids.push(p.id);
                        self.used_band.push(band);
                        ids.push(p.id);
                        depths.push(py_round(depth));
                        boxes.push(p.bbox);
                    }
                }
            } else {
                self.used_ids.push(p.id);
                self.used_band.push(band);
                ids.push(p.id);
                depths.push(py_round(depth));
                boxes.push(p.bbox);
            }
        }
        self.ids.push(ids);
        self.depth.push(depths);
        self.bbox.push(boxes);
    }
}

/// _pick_orphan_cells: words no cell claimed join the row and column bands they fall in.
fn pick_orphans(
    tab_rows: i64,
    tab_cols: i64,
    mut max_cell_id: i64,
    cells: &mut Vec<TCell>,
    pdf: &[Pdf],
    matches: &mut Matches,
) {
    let pdf_by_id: HashMap<i64, &Pdf> = pdf.iter().map(|p| (p.id, p)).collect();
    let mut rows = Bands::default();
    let mut row_centroids: Vec<(i64, f64)> = Vec::new();
    for row in 0..tab_rows {
        let (mut y1s, mut y2s) = (Vec::new(), Vec::new());
        for c in cells.iter() {
            if c.row_id == row && c.rowspan.is_none() && c.cell_class > 1 {
                y1s.push(c.bbox[1]);
                y2s.push(c.bbox[3]);
            }
        }
        let lo = if y1s.is_empty() { -1.0 } else { y1s.iter().copied().fold(y1s[0], pmin) };
        let hi = if y2s.is_empty() { -1.0 } else { y2s.iter().copied().fold(y2s[0], pmax) };
        if lo >= 0.0 && hi >= 0.0 {
            row_centroids.push((row, (lo + hi) / 2.0));
        }
        rows.scan(row as usize, lo, hi, pdf, matches, true);
    }
    let mut cols = Bands::default();
    let mut col_centroids: Vec<(i64, f64)> = Vec::new();
    for col in 0..tab_cols {
        let (mut x1s, mut x2s) = (Vec::new(), Vec::new());
        for c in cells.iter() {
            if c.column_id == col && c.colspan.is_none() && c.cell_class > 1 {
                x1s.push(c.bbox[0]);
                x2s.push(c.bbox[2]);
            }
        }
        let lo = if x1s.is_empty() { -1.0 } else { x1s.iter().copied().fold(x1s[0], pmin) };
        let hi = if x2s.is_empty() { -1.0 } else { x2s.iter().copied().fold(x2s[0], pmax) };
        if lo >= 0.0 && hi >= 0.0 {
            col_centroids.push((col, (lo + hi) / 2.0));
        }
        cols.scan(col as usize, lo, hi, pdf, matches, false);
    }
    // First minimum, as min() over the dict items.
    let nearest = |cs: &Vec<(i64, f64)>, v: f64| -> (i64, f64) {
        let mut best = (cs[0].0, (v - cs[0].1).abs());
        for &(k, c) in &cs[1..] {
            let d = (v - c).abs();
            if d < best.1 {
                best = (k, d);
            }
        }
        best
    };
    let mut row_of: HashMap<i64, i64> = HashMap::new();
    let mut row_ids: Vec<i64> = Vec::new();
    for (r, ids) in rows.ids.iter().enumerate() {
        for id in ids {
            row_ids.push(*id);
            row_of.insert(*id, r as i64);
        }
    }
    row_ids.sort();
    for &id in &row_ids {
        let new_row = row_of[&id];
        let (new_col, confidence, bbox);
        if let Some(ui) = cols.used_ids.iter().position(|x| *x == id) {
            new_col = cols.used_band[ui] as i64;
            let di = cols.ids[new_col as usize].iter().position(|x| *x == id).expect("orphan in its column");
            confidence = cols.depth[new_col as usize][di] as f64;
            bbox = cols.bbox[new_col as usize][di];
        } else {
            let Some(p) = pdf_by_id.get(&id) else { continue };
            if col_centroids.is_empty() {
                continue;
            }
            bbox = p.bbox;
            let (c, d) = nearest(&col_centroids, (bbox[0] + bbox[2]) / 2.0);
            new_col = c;
            confidence = (-py_round(d) - 1) as f64;
        }
        attach_orphan(id, new_row, new_col, confidence, bbox, cells, matches, &mut max_cell_id);
    }
    let mut col_only = cols.used_ids.clone();
    col_only.sort();
    for id in col_only {
        if row_ids.contains(&id) || matches.contains(id) {
            continue;
        }
        let ui = cols.used_ids.iter().position(|x| *x == id).unwrap();
        let new_col = cols.used_band[ui] as i64;
        let Some(p) = pdf_by_id.get(&id) else { continue };
        if row_centroids.is_empty() {
            continue;
        }
        let (r, d) = nearest(&row_centroids, (p.bbox[1] + p.bbox[3]) / 2.0);
        attach_orphan(id, r, new_col, (-py_round(d) - 1) as f64, p.bbox, cells, matches, &mut max_cell_id);
    }
}

/// MatchingPostProcessor.process with correct_overlapping_cells=False.
fn post_process(table_cells: Vec<TCell>, pdf_cells: Vec<Pdf>, matches: Matches) -> Matched {
    let pdf: Vec<Pdf> = pdf_cells.into_iter().filter(|p| !p.text.is_empty()).collect();
    let matches = if matches.is_empty() { intersection_match(&table_cells, &pdf) } else { matches };
    let (tab_columns, tab_rows, max_cell_id) = dimension(&table_cells);
    let mut fixed = Vec::new();
    for col in 0..tab_columns {
        let (good, bad) = good_bad(&table_cells, col, &matches);
        let align = find_alignment(&good);
        let (median_x, _, _, _) = median_pos_size(&good, align);
        let moved = move_cells(&bad, median_x, align);
        fixed.extend(good);
        fixed.extend(moved);
    }
    fixed.sort_by_key(|c| c.cell_id);
    let ioc = intersection_match(&fixed, &pdf);
    let (dedup_cells, dedup_matches) = deduplicate(tab_columns, &fixed, &matches, &ioc);
    let mut final_matches = final_assignment(&dedup_matches);
    let mut dedup_sorted = dedup_cells;
    dedup_sorted.sort_by_key(|c| c.cell_id);
    let mut aligned =
        if pdf.len() > 300 { dedup_sorted } else { align_to_pdf(&dedup_sorted, &pdf, &final_matches) };
    pick_orphans(tab_rows, tab_columns, max_cell_id, &mut aligned, &pdf, &mut final_matches);
    Matched { table_cells: aligned, matches: final_matches, pdf_cells: pdf }
}

/// What TFPredictor.predict hands to multi_table_predict: the merged response cells,
/// before index compression. `bboxes`/`classes` are the network's boxes ([0, 1] of the
/// table image, x1 y1 x2 y2) and argmax classes; `tb` is the scaled table box.
pub fn predict_cells(
    rs: &[String],
    mut bboxes: Vec<[f64; 4]>,
    classes: Vec<i64>,
    tb: &[f64; 4],
    tokens: &[Pdf],
) -> anyhow::Result<Vec<TfCell>> {
    let html = otsl::otsl_to_html(rs);
    // _check_bbox_sync / _remove_bbox_span_desync
    let mut count_td = 0;
    for h in &html {
        if h == "<td>" || h == ">" {
            count_td += 1;
        }
        if ["fcel", "ecel", "ched", "rhed", "srow"].contains(&h.as_str()) {
            count_td += 1;
        }
    }
    if bboxes.len() != count_td {
        let mut idx = 0usize;
        let mut del = Vec::new();
        for h in &html {
            if h == "<td>" {
                idx += 1;
            }
            if h == ">" {
                idx += 1;
                del.push(idx);
            }
        }
        bboxes = bboxes.into_iter().enumerate().filter(|(i, _)| !del.contains(i)).map(|(_, b)| b).collect();
    }
    if bboxes.is_empty() {
        return Ok(Vec::new());
    }
    let page_boxes = translate_bboxes(tb, &bboxes);
    let table_cells = build_table_cells(&html, rs, &page_boxes, &classes)?;
    let pdf_cells: Vec<Pdf> = tokens.to_vec();
    let matches = if pdf_cells.is_empty() { Matches::default() } else { intersection_match(&table_cells, &pdf_cells) };
    let matched = if tokens.is_empty() {
        Matched { table_cells, matches, pdf_cells }
    } else {
        post_process(table_cells, pdf_cells, matches)
    };
    Ok(merge_response(&matched)?)
}

/// _generate_tf_response, the sort by cell_id, then _merge_tf_output.
fn merge_response(m: &Matched) -> anyhow::Result<Vec<TfCell>> {
    struct Item {
        cell_id: i64,
        cell: TfCell,
    }
    let mut items = Vec::new();
    for (pdf_id, list) in m.matches.iter() {
        let mut cell = TfCell {
            bbox: [0.0; 4],
            row_span: 1,
            col_span: 1,
            start_row_offset_idx: -1,
            end_row_offset_idx: -1,
            start_col_offset_idx: -1,
            end_col_offset_idx: -1,
            tokens: Vec::new(),
            token_ids: Vec::new(),
            column_header: false,
            row_header: false,
            row_section: false,
        };
        let mut has_bbox = false;
        for mt in list {
            let Some(t) = m.table_cells.iter().find(|c| c.cell_id == mt.table_cell_id) else { continue };
            if t.label == "ched" {
                cell.column_header = true;
            }
            if t.label == "rhed" {
                cell.row_header = true;
            }
            if t.label == "srow" {
                cell.row_section = true;
            }
            cell.start_col_offset_idx = t.column_id;
            cell.end_col_offset_idx = t.column_id + 1;
            cell.start_row_offset_idx = t.row_id;
            cell.end_row_offset_idx = t.row_id + 1;
            if let Some(c) = t.colspan {
                cell.col_span = c;
                cell.end_col_offset_idx = t.column_id + c;
            }
            if let Some(r) = t.rowspan {
                cell.row_span = r;
                cell.end_row_offset_idx = t.row_id + r;
            }
            cell.bbox = t.bbox;
            has_bbox = true;
        }
        if !has_bbox {
            anyhow::bail!("TableFormer matched a word to a table cell that no longer exists");
        }
        items.push(Item { cell_id: pdf_id, cell });
    }
    items.sort_by_key(|i| i.cell_id);
    let mut keys: Vec<(i64, i64)> = Vec::new();
    let mut map: HashMap<(i64, i64), TfCell> = HashMap::new();
    for it in items {
        let key = (it.cell.start_col_offset_idx, it.cell.start_row_offset_idx);
        let matched: Vec<&Pdf> = m.pdf_cells.iter().filter(|p| p.id == it.cell_id).collect();
        let tokens: Vec<String> = matched.iter().map(|p| p.text.clone()).collect();
        let ids: Vec<i64> = matched.iter().map(|p| p.id).collect();
        if let Some(c) = map.get_mut(&key) {
            c.tokens.extend(tokens);
            c.token_ids.extend(ids);
        } else {
            let mut c = it.cell;
            c.tokens = tokens;
            c.token_ids = ids;
            keys.push(key);
            map.insert(key, c);
        }
    }
    Ok(keys.into_iter().map(|k| map.remove(&k).unwrap()).collect())
}

/// TFPredictor._compress_row_col_indexes; returns (num_cols, num_rows).
pub fn compress_indexes(cells: &mut [TfCell]) -> (i64, i64) {
    let mut cols: Vec<i64> = cells.iter().map(|c| c.start_col_offset_idx).collect();
    let mut rows: Vec<i64> = cells.iter().map(|c| c.start_row_offset_idx).collect();
    cols.sort();
    cols.dedup();
    rows.sort();
    rows.dedup();
    let bisect = |v: &Vec<i64>, x: i64| v.partition_point(|e| *e < x) as i64;
    let (mut nc, mut nr) = (0, 0);
    for c in cells.iter_mut() {
        let end_col = bisect(&cols, c.start_col_offset_idx + c.col_span);
        let end_row = bisect(&rows, c.start_row_offset_idx + c.row_span);
        let start_col = bisect(&cols, c.start_col_offset_idx);
        let start_row = bisect(&rows, c.start_row_offset_idx);
        c.start_col_offset_idx = start_col;
        c.end_col_offset_idx = end_col;
        c.col_span = end_col - start_col;
        c.start_row_offset_idx = start_row;
        c.end_row_offset_idx = end_row;
        c.row_span = end_row - start_row;
        nc = nc.max(end_col);
        nr = nr.max(end_row);
    }
    (nc, nr)
}
