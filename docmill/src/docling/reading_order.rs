//! Docling's rule-based reading order (docling/models/postprocessing/reading_order_rb.py):
//! page separators from vector rules, the per-page ordering graph, caption and
//! footnote assignment, and paragraph merges. Boxes are bottom-left, as there.
//!
//! The R-tree queries return candidates in insertion order, which is what
//! libspatialindex does while a page has no more than 100 nodes (one leaf). The
//! order only affects the order of the up/down lists before they are sorted,
//! and so ties of the non-transitive `__lt__`.

pub mod pysort;

use super::assemble::text::{py_isspace, py_strip};
use pysort::py_sort;
use std::collections::{HashMap, HashSet};

const EPS: f64 = 1.0e-3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

/// A reading-order node: a page element (PageElement) or a page rule (SeparatorElement).
#[derive(Clone, Debug)]
pub struct RoNode {
    pub cid: i64,
    /// Index of the assembled element; usize::MAX for a separator.
    pub elem: usize,
    pub text: String,
    pub page_no: usize,
    pub page_w: f64,
    pub page_h: f64,
    pub label: String,
    pub l: f64,
    pub r: f64,
    pub b: f64,
    pub t: f64,
    pub sep: Option<Orientation>,
}

impl RoNode {
    fn width(&self) -> f64 {
        self.r - self.l
    }
    fn height(&self) -> f64 {
        (self.t - self.b).abs()
    }
    fn is_element(&self) -> bool {
        self.sep.is_none()
    }
    fn is_hsep(&self) -> bool {
        self.sep == Some(Orientation::Horizontal)
    }
    fn is_graphic(&self) -> bool {
        self.is_element() && GRAPHIC_LABELS.contains(&self.label.as_str())
    }
    fn is_strictly_left_of(&self, o: &RoNode) -> bool {
        (self.r + EPS) < o.l
    }
    fn is_strictly_above(&self, o: &RoNode) -> bool {
        (self.b + EPS) > o.t
    }
    fn overlaps_horizontally(&self, o: &RoNode) -> bool {
        !(self.r <= o.l || o.r <= self.l)
    }
    fn overlaps_vertically(&self, o: &RoNode) -> bool {
        !(self.t <= o.b || o.t <= self.b)
    }
    fn overlaps(&self, o: &RoNode) -> bool {
        self.overlaps_horizontally(o) && self.overlaps_vertically(o)
    }
    fn overlaps_vertically_with_iou(&self, o: &RoNode, iou: f64) -> bool {
        if self.overlaps_vertically(o) {
            let u0 = self.b.min(o.b);
            let u1 = self.t.max(o.t);
            let i0 = self.b.max(o.b);
            let i1 = self.t.min(o.t);
            (i1 - i0) / (u1 - u0) > iou
        } else {
            false
        }
    }
    fn follows_maintext_order(&self, o: &RoNode) -> bool {
        self.is_element() && self.cid + 1 == o.cid
    }
    /// PageElement.__lt__ / SeparatorElement.__lt__.
    fn lt(&self, o: &RoNode) -> bool {
        if self.page_no == o.page_no {
            if self.overlaps_horizontally(o) { self.b > o.b } else { self.l < o.l }
        } else {
            self.page_no < o.page_no
        }
    }
}

/// Python's `min`/`max` of two floats: the first argument unless the second is strictly beyond.
fn pmax(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}
fn pmin(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

const GRAPHIC_LABELS: [&str; 3] = ["table", "picture", "code"];

// ---------------------------------------------------------------- separators

const MIN_H_SEP_LEN_NORM: f64 = 0.08;
const MIN_V_SEP_LEN_NORM: f64 = 0.05;
const MAX_FILLED_RULE_THICKNESS: f64 = 3.5;
const SEP_MERGE_TOL: f64 = 1.0;
const AXIS_ALIGN_TOL: f64 = 1.0e-3;
const MAX_SEP_CANDIDATES: usize = 5000;

fn sep_node(page_no: usize, w: f64, h: f64, o: Orientation, l: f64, r: f64, b: f64, t: f64) -> RoNode {
    RoNode {
        cid: 0,
        elem: usize::MAX,
        text: String::new(),
        page_no,
        page_w: w,
        page_h: h,
        label: String::new(),
        l,
        r,
        b,
        t,
        sep: Some(o),
    }
}

fn candidate_separator(bb: &super::geom::BBox, page_no: usize, w: f64, h: f64, allow_thickness: bool) -> Option<RoNode> {
    let b = bb.to_bottom_left_origin(h);
    let max_t = if allow_thickness { MAX_FILLED_RULE_THICKNESS } else { AXIS_ALIGN_TOL };
    let (bw, bh) = (b.width(), b.height());
    let horizontal = bh <= max_t && bw > bh;
    let vertical = bw <= max_t && bh > bw;
    if horizontal {
        let left = pmax(0.0, b.l);
        let right = pmin(w, b.r);
        if left >= right {
            return None;
        }
        let y = (b.b + b.t) / 2.0;
        return Some(sep_node(page_no, w, h, Orientation::Horizontal, left, right, y, y));
    }
    if vertical {
        let bottom = pmax(0.0, b.b);
        let top = pmin(h, b.t);
        if bottom >= top {
            return None;
        }
        let x = (b.l + b.r) / 2.0;
        return Some(sep_node(page_no, w, h, Orientation::Vertical, x, x, bottom, top));
    }
    None
}

fn can_merge(a: &RoNode, b: &RoNode) -> bool {
    if a.sep != b.sep {
        return false;
    }
    if a.is_hsep() {
        (a.b - b.b).abs() <= SEP_MERGE_TOL && b.l <= a.r + SEP_MERGE_TOL && a.l <= b.r + SEP_MERGE_TOL
    } else {
        (a.l - b.l).abs() <= SEP_MERGE_TOL && b.b <= a.t + SEP_MERGE_TOL && a.b <= b.t + SEP_MERGE_TOL
    }
}

fn merge_once(candidates: Vec<RoNode>) -> Vec<RoNode> {
    let key = |s: &RoNode| -> (u8, f64, f64) {
        if s.is_hsep() { (0, s.b, s.l) } else { (1, s.l, s.b) }
    };
    let mut ordered = candidates;
    // Python's stable sort on a total key.
    ordered.sort_by(|x, y| key(x).partial_cmp(&key(y)).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<RoNode> = Vec::new();
    for c in ordered {
        match merged.iter().position(|m| can_merge(m, &c)) {
            None => merged.push(c),
            Some(i) => {
                let m = &mut merged[i];
                if c.is_hsep() {
                    let y = (m.b + c.b) / 2.0;
                    m.l = pmin(m.l, c.l);
                    m.r = pmax(m.r, c.r);
                    m.b = y;
                    m.t = y;
                } else {
                    let x = (m.l + c.l) / 2.0;
                    m.b = pmin(m.b, c.b);
                    m.t = pmax(m.t, c.t);
                    m.l = x;
                    m.r = x;
                }
            }
        }
    }
    merged
}

fn long_enough(s: &RoNode) -> bool {
    if s.is_hsep() { s.r - s.l >= MIN_H_SEP_LEN_NORM * s.page_w } else { s.t - s.b >= MIN_V_SEP_LEN_NORM * s.page_h }
}

fn crosses_content(s: &RoNode, elems: &[RoNode]) -> bool {
    for e in elems {
        if py_strip(&e.text).is_empty() && !GRAPHIC_LABELS.contains(&e.label.as_str()) {
            continue;
        }
        if s.is_hsep() {
            if e.b + EPS < s.b && s.b < e.t - EPS && e.l < s.r && s.l < e.r {
                return true;
            }
        } else if e.l + EPS < s.l && s.l < e.r - EPS && e.b < s.t && s.b < e.t {
            return true;
        }
    }
    false
}

fn inside_graphic(s: &RoNode, elems: &[RoNode]) -> bool {
    elems.iter().any(|e| {
        GRAPHIC_LABELS.contains(&e.label.as_str())
            && e.l - EPS <= s.l
            && s.r <= e.r + EPS
            && e.b - EPS <= s.b
            && s.t <= e.t + EPS
    })
}

fn content_on_both_sides(s: &RoNode, elems: &[RoNode]) -> bool {
    let st: Vec<&RoNode> =
        elems.iter().filter(|e| !py_strip(&e.text).is_empty() || GRAPHIC_LABELS.contains(&e.label.as_str())).collect();
    if s.is_hsep() {
        let above = st.iter().any(|e| e.b >= s.b && e.l < s.r && s.l < e.r);
        let below = st.iter().any(|e| e.t <= s.t && e.l < s.r && s.l < e.r);
        return above && below;
    }
    let left = st.iter().any(|e| e.r <= s.l && e.b < s.t && s.b < e.t);
    let right = st.iter().any(|e| e.l >= s.r && e.b < s.t && s.b < e.t);
    left && right
}

/// build_page_separators: trustworthy rules from the page's vector lines
/// (`shape_lines`) and filled boxes (`shape_boxes`), both top-left.
pub fn build_page_separators(
    page_no: usize,
    w: f64,
    h: f64,
    elements: &[RoNode],
    shape_lines: &[super::geom::BBox],
    shape_boxes: &[super::geom::BBox],
) -> Vec<RoNode> {
    let mut candidates = Vec::new();
    for (boxes, thick) in [(shape_lines, false), (shape_boxes, true)] {
        for bb in boxes {
            if let Some(c) = candidate_separator(bb, page_no, w, h, thick) {
                candidates.push(c);
            }
        }
    }
    if candidates.len() > MAX_SEP_CANDIDATES {
        return vec![];
    }
    loop {
        let n = candidates.len();
        candidates = merge_once(candidates);
        if candidates.len() == n {
            break;
        }
    }
    let accepted: Vec<RoNode> = candidates
        .into_iter()
        .filter(|s| long_enough(s) && !crosses_content(s, elements) && !inside_graphic(s, elements) && content_on_both_sides(s, elements))
        .collect();
    accepted
        .into_iter()
        .enumerate()
        .map(|(i, mut s)| {
            s.cid = -(i as i64 + 1);
            s
        })
        .collect()
}

// ---------------------------------------------------------------- page order

const H_DILATION_NORM: f64 = 0.15;
const V_OVERLAP_IOU: f64 = 0.8;
const RTREE_PAD: f64 = 0.1;
const NEAR_V_OVERLAP_NORM: f64 = 0.0025;
const LEFT_EDGE_ALIGN_NORM: f64 = 0.01;
const INTERRUPT_PAD: f64 = 1.0;

#[derive(Default)]
struct State {
    h2i: HashMap<i64, usize>,
    l2r: HashMap<usize, usize>,
    r2l: HashMap<usize, usize>,
    up: Vec<Vec<usize>>,
    dn: Vec<Vec<usize>>,
    heads: Vec<usize>,
}

/// rtree `intersection((x0, y0, x1, y1))` over nodes inserted as (l, b, r, t), closed intervals.
fn rtree(nodes: &[RoNode], x0: f64, y0: f64, x1: f64, y1: f64) -> impl Iterator<Item = usize> + '_ {
    nodes
        .iter()
        .enumerate()
        .filter(move |(_, n)| n.l <= x1 && n.r >= x0 && n.b <= y1 && n.t >= y0)
        .map(|(i, _)| i)
}

fn has_vsep_between(a: &RoNode, b: &RoNode, vseps: Option<&[RoNode]>) -> bool {
    let Some(vs) = vseps else { return false };
    let ob = pmax(a.b, b.b);
    let ot = pmin(a.t, b.t);
    if ob >= ot {
        return false;
    }
    let gl = pmin(a.r, b.r);
    let gr = pmax(a.l, b.l);
    vs.iter().any(|s| gl <= s.l && s.l <= gr && s.b < ot && ob < s.t)
}

fn has_element_between(nodes: &[RoNode], li: usize, ri: usize) -> bool {
    let (l, r) = (&nodes[li], &nodes[ri]);
    let ob = pmax(l.b, r.b);
    let ot = pmin(l.t, r.t);
    nodes.iter().enumerate().any(|(k, e)| {
        k != li && k != ri && e.is_element() && l.r < e.r && e.l < r.l && ob < e.t && e.b < ot
    })
}

fn init_l2r(nodes: &[RoNode], st: &mut State, vseps: Option<&[RoNode]>) {
    st.l2r.clear();
    st.r2l.clear();
    for (i, a) in nodes.iter().enumerate() {
        for (j, b) in nodes.iter().enumerate() {
            if a.follows_maintext_order(b)
                && a.is_strictly_left_of(b)
                && a.overlaps_vertically_with_iou(b, V_OVERLAP_IOU)
                && !has_vsep_between(a, b, vseps)
                && !has_element_between(nodes, i, j)
            {
                st.l2r.insert(i, j);
                st.r2l.insert(j, i);
            }
        }
    }
}

fn has_sequence_interruption(nodes: &[RoNode], i: usize, j: usize) -> bool {
    let (pi, pj) = (&nodes[i], &nodes[j]);
    let mut x0 = pmin(pi.l, pj.l) - INTERRUPT_PAD;
    let mut x1 = pmax(pi.r, pj.r) + INTERRUPT_PAD;
    let mut y0 = pj.t;
    let mut y1 = pi.b;
    (y0, y1) = (pmin(y0, y1), pmax(y0, y1));
    (x0, x1) = (pmin(x0, x1), pmax(x0, x1));
    for w in rtree(nodes, x0, y0, x1, y1) {
        if w == i || w == j {
            continue;
        }
        let pw = &nodes[w];
        let (hi, hj) = (pi.is_hsep(), pj.is_hsep());
        let overlaps = if hi != hj {
            let lane = if hi { pj } else { pi };
            lane.overlaps_horizontally(pw)
        } else {
            pi.overlaps_horizontally(pw) || pj.overlaps_horizontally(pw)
        };
        if overlaps && pi.is_strictly_above(pw) && pw.is_strictly_above(pj) {
            return true;
        }
    }
    false
}

fn init_ud(nodes: &[RoNode], st: &mut State) {
    let n = nodes.len();
    st.up = vec![Vec::new(); n];
    st.dn = vec![Vec::new(); n];
    for j in 0..n {
        let pj = &nodes[j];
        if let Some(&lp) = st.r2l.get(&j) {
            if !st.dn[lp].contains(&j) {
                st.dn[lp].push(j);
            }
            if !st.up[j].contains(&lp) {
                st.up[j].push(lp);
            }
        }
        let cands: Vec<usize> = rtree(nodes, pj.l - RTREE_PAD, pj.t, pj.r + RTREE_PAD, f64::INFINITY).collect();
        for mut i in cands {
            if i == j {
                continue;
            }
            let pi = &nodes[i];
            if !(pi.is_strictly_above(pj) && pi.overlaps_horizontally(pj)) {
                continue;
            }
            if !has_sequence_interruption(nodes, i, j) {
                while let Some(&k) = st.l2r.get(&i) {
                    i = k;
                }
                st.dn[i].push(j);
                st.up[j].push(i);
            }
        }
    }
    let cid_to_index: HashMap<i64, usize> =
        nodes.iter().enumerate().filter(|(_, e)| e.is_element()).map(|(k, e)| (e.cid, k)).collect();
    for (i, upper) in nodes.iter().enumerate() {
        if !upper.is_element() || upper.is_graphic() {
            continue;
        }
        let Some(&j) = cid_to_index.get(&(upper.cid + 1)) else { continue };
        let lower = &nodes[j];
        if !lower.is_element() || lower.is_graphic() {
            continue;
        }
        let tol = upper.page_h * NEAR_V_OVERLAP_NORM;
        if (upper.l - lower.l).abs() < upper.page_w * LEFT_EDGE_ALIGN_NORM
            && upper.b < lower.t
            && lower.t <= upper.b + tol
            && upper.t > lower.t
            && upper.b > lower.b
            && !st.dn[i].contains(&j)
        {
            st.dn[i].push(j);
            st.up[j].push(i);
        }
    }
}

fn one_to_one(st: &State, upper: usize, lower: usize) -> bool {
    st.dn[upper].len() == 1 && st.dn[upper][0] == lower && st.up[lower].len() == 1 && st.up[lower][0] == upper
}

fn clamp_dilation(e: &RoNode, mut x0: f64, mut x1: f64, vseps: Option<&[RoNode]>) -> (f64, f64) {
    let Some(vs) = vseps else { return (x0, x1) };
    for s in vs {
        if s.t <= e.b || e.t <= s.b {
            continue;
        }
        if x0 < s.l && s.l <= e.l {
            x0 = pmax(x0, s.l);
        }
        if e.r <= s.l && s.l < x1 {
            x1 = pmin(x1, s.l);
        }
    }
    (x0, x1)
}

fn horizontal_dilation(nodes: &[RoNode], st: &State, vseps: Option<&[RoNode]>) -> Vec<RoNode> {
    let mut dil = nodes.to_vec();
    let th = if nodes.is_empty() { 0.0 } else { H_DILATION_NORM * nodes[0].page_w };
    for i in 0..dil.len() {
        let pi = dil[i].clone();
        if pi.is_hsep() {
            continue;
        }
        let (mut x0, y0, mut x1, y1) = (pi.l, pi.b, pi.r, pi.t);
        if let Some(&ui) = st.up[i].first() {
            let pu = &nodes[ui];
            if !pu.is_hsep() && one_to_one(st, ui, i) {
                let (a, b) = clamp_dilation(&pi, pmin(x0, pu.l), pmax(x1, pu.r), vseps);
                if (x0 - a) > th || (b - x1) > th {
                    continue;
                }
                x0 = a;
                x1 = b;
            }
        }
        if let Some(&di) = st.dn[i].first() {
            let pd = &nodes[di];
            if !pd.is_hsep() && one_to_one(st, i, di) {
                let (a, b) = clamp_dilation(&pi, pmin(x0, pd.l), pmax(x1, pd.r), vseps);
                if (x0 - a) > th || (b - x1) > th {
                    continue;
                }
                x0 = a;
                x1 = b;
            }
        }
        let mut probe = pi.clone();
        probe.l = x0;
        probe.b = y0;
        probe.r = x1;
        probe.t = y1;
        let overlaps = nodes.iter().enumerate().any(|(j, pj)| j != i && pj.overlaps(&probe));
        if !overlaps {
            dil[i].l = x0;
            dil[i].b = y0;
            dil[i].r = x1;
            dil[i].t = y1;
        }
    }
    dil
}

fn is_separated_above(nodes: &[RoNode], upper: &RoNode, lower: &RoNode) -> bool {
    if upper.overlaps_horizontally(lower) || !upper.is_strictly_above(lower) {
        return false;
    }
    let (y0, y1) = if upper.b < lower.t { (upper.b, lower.t) } else { (lower.t, upper.b) };
    let (x0, x1) = (pmin(upper.l, lower.l), pmax(upper.r, lower.r));
    for w in rtree(nodes, x0, y0, x1, y1) {
        let pw = &nodes[w];
        if pw.cid == upper.cid || pw.cid == lower.cid {
            continue;
        }
        if upper.is_strictly_above(pw)
            && pw.is_strictly_above(lower)
            && pw.overlaps_horizontally(upper)
            && pw.overlaps_horizontally(lower)
        {
            return true;
        }
    }
    false
}

fn find_heads(nodes: &[RoNode], st: &mut State) {
    let mut heads: Vec<usize> = (0..nodes.len()).filter(|&k| st.up[k].is_empty()).collect();
    py_sort(&mut heads, |&a, &b| {
        let (l, r) = (&nodes[a], &nodes[b]);
        // compare(l, r) < 0
        if is_separated_above(nodes, l, r) {
            return true;
        }
        if is_separated_above(nodes, r, l) {
            return false;
        }
        l.lt(r)
    });
    st.heads = heads.into_iter().map(|k| st.h2i[&nodes[k].cid]).collect();
}

fn sort_ud(nodes: &[RoNode], st: &mut State) {
    for map in [&mut st.up, &mut st.dn] {
        for list in map.iter_mut() {
            py_sort(list, |&a, &b| nodes[a].lt(&nodes[b]));
            for k in list.iter_mut() {
                *k = st.h2i[&nodes[*k].cid];
            }
        }
    }
}

fn dfs_up(j: usize, visited: &[bool], st: &State) -> usize {
    let mut k = j;
    let mut walked: HashSet<usize> = HashSet::from([j]);
    loop {
        let next = st.up[k].iter().copied().find(|&i| !visited[i] && !walked.contains(&i));
        match next {
            Some(i) => {
                k = i;
                walked.insert(i);
            }
            None => return k,
        }
    }
}

fn dfs_down(j: usize, order: &mut Vec<usize>, visited: &mut [bool], st: &State) {
    let mut stack: Vec<(usize, usize)> = vec![(j, 0)]; // (node whose dn list, offset)
    while let Some(&(node, offset)) = stack.last() {
        let inds = &st.dn[node];
        let mut found = false;
        if offset < inds.len() {
            for (new_offset, &i) in inds[offset..].iter().enumerate() {
                let k = dfs_up(i, visited, st);
                if !visited[k] {
                    order.push(k);
                    visited[k] = true;
                    stack.last_mut().unwrap().1 = new_offset + 1;
                    stack.push((k, 0));
                    found = true;
                    break;
                }
            }
        }
        if !found {
            stack.pop();
        }
    }
}

/// `_predict_page`: one page's nodes in reading order.
fn predict_page(nodes: Vec<RoNode>, vseps: Option<&[RoNode]>) -> Vec<RoNode> {
    let mut st = State::default();
    for (i, e) in nodes.iter().enumerate() {
        st.h2i.insert(e.cid, i);
    }
    init_l2r(&nodes, &mut st, vseps);
    init_ud(&nodes, &mut st);
    let dil = horizontal_dilation(&nodes, &st, vseps);
    init_ud(&dil, &mut st);
    find_heads(&nodes, &mut st);
    sort_ud(&nodes, &mut st);
    let mut order = Vec::new();
    let mut visited = vec![false; nodes.len()];
    for &j in &st.heads.clone() {
        if !visited[j] {
            order.push(j);
            visited[j] = true;
            dfs_down(j, &mut order, &mut visited, &st);
        }
    }
    order.into_iter().map(|k| nodes[k].clone()).collect()
}

/// `predict_reading_order`: per page, headers, then body (with the page's
/// horizontal separators as nodes and vertical ones as barriers), then footers.
pub fn predict_reading_order(elements: &[RoNode], separators: Option<&[RoNode]>) -> Vec<RoNode> {
    let mut page_nos: Vec<usize> = elements.iter().map(|e| e.page_no).collect();
    if let Some(s) = separators {
        page_nos.extend(s.iter().map(|e| e.page_no));
    }
    page_nos.sort();
    page_nos.dedup();
    let mut out = Vec::new();
    for &p in &page_nos {
        let on = |lab: Option<&str>| -> Vec<RoNode> {
            elements
                .iter()
                .filter(|e| {
                    e.page_no == p
                        && match lab {
                            Some(l) => e.label == l,
                            None => e.label != "page_header" && e.label != "page_footer",
                        }
                })
                .cloned()
                .collect()
        };
        let seps: Vec<RoNode> = separators.map(|s| s.iter().filter(|x| x.page_no == p).cloned().collect()).unwrap_or_default();
        let vseps: Vec<RoNode> = seps.iter().filter(|s| s.sep == Some(Orientation::Vertical)).cloned().collect();
        let mut body = on(None);
        body.extend(seps.iter().filter(|s| s.is_hsep()).cloned());
        out.extend(predict_page(on(Some("page_header")), None));
        out.extend(predict_page(body, Some(&vseps)).into_iter().filter(|n| n.is_element()));
        out.extend(predict_page(on(Some("page_footer")), None));
    }
    out
}

fn by_page(sorted: &[RoNode]) -> Vec<Vec<&RoNode>> {
    let mut pages: Vec<usize> = Vec::new();
    let mut groups: Vec<Vec<&RoNode>> = Vec::new();
    for e in sorted {
        match pages.iter().position(|&p| p == e.page_no) {
            Some(k) => groups[k].push(e),
            None => {
                pages.push(e.page_no);
                groups.push(vec![e]);
            }
        }
    }
    groups
}

fn shortest_box_gap(a: &RoNode, b: &RoNode) -> f64 {
    let xu = pmax(0.0, pmax(a.r, b.r) - pmin(a.l, b.l));
    let yu = pmax(0.0, pmax(a.t, b.t) - pmin(a.b, b.b));
    let dx = pmax(0.0, xu - a.width() - b.width());
    let dy = pmax(0.0, yu - a.height() - b.height());
    dx.hypot(dy)
}

/// `predict_to_captions`: graphic cid -> [caption cid], matched per page by augmenting paths.
pub fn predict_to_captions(sorted: &[RoNode]) -> HashMap<i64, Vec<i64>> {
    let mut out = HashMap::new();
    for page in by_page(sorted) {
        // _rank_caption_candidates
        let mut preferred: Vec<(i64, Vec<i64>)> = Vec::new();
        for (ind, cap) in page.iter().enumerate() {
            if cap.label != "caption" {
                continue;
            }
            let preceding: Vec<&RoNode> = page[..ind].iter().rev().take_while(|e| e.is_graphic()).copied().collect();
            let following: Vec<&RoNode> = page[ind + 1..].iter().take_while(|e| e.is_graphic()).copied().collect();
            let mut ranked: Vec<(i64, (f64, u8))> = Vec::new();
            for (side, run) in [(0u8, &preceding), (1u8, &following)] {
                for g in run.iter() {
                    let v = (shortest_box_gap(cap, g), side);
                    match ranked.iter_mut().find(|(c, _)| *c == g.cid) {
                        Some(e) => e.1 = v,
                        None => ranked.push((g.cid, v)),
                    }
                }
            }
            ranked.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            preferred.push((cap.cid, ranked.into_iter().map(|(c, _)| c).collect()));
        }
        let pref = |cid: i64| -> &Vec<i64> { &preferred.iter().find(|(c, _)| *c == cid).unwrap().1 };
        // _find_to_captions with _match_caption
        let mut matched: Vec<(i64, i64)> = Vec::new(); // graphic -> caption, insertion-ordered
        for (cid, _) in &preferred {
            let mut seen: HashSet<i64> = HashSet::new();
            let mut stack: Vec<(i64, usize)> = vec![(*cid, 0)];
            let mut chain: Vec<(i64, i64)> = Vec::new();
            let mut result: Option<Vec<(i64, i64)>> = None;
            while let Some(&(claimant, pos)) = stack.last() {
                let cands = pref(claimant);
                let mut p = pos;
                let mut g = None;
                while p < cands.len() {
                    let c = cands[p];
                    p += 1;
                    if !seen.contains(&c) {
                        g = Some(c);
                        break;
                    }
                }
                stack.last_mut().unwrap().1 = p;
                let Some(g) = g else {
                    stack.pop();
                    chain.pop();
                    continue;
                };
                seen.insert(g);
                chain.push((g, claimant));
                match matched.iter().find(|(k, _)| *k == g) {
                    None => {
                        let mut m = matched.clone();
                        for &(k, v) in &chain {
                            match m.iter_mut().find(|(kk, _)| *kk == k) {
                                Some(e) => e.1 = v,
                                None => m.push((k, v)),
                            }
                        }
                        result = Some(m);
                        break;
                    }
                    Some(&(_, held_by)) => stack.push((held_by, 0)),
                }
            }
            if let Some(m) = result.filter(|m| !m.is_empty()) {
                matched = m;
            }
        }
        for (g, c) in matched {
            out.insert(g, vec![c]);
        }
    }
    out
}

/// `predict_to_footnotes`: each table or picture takes the footnotes right after it.
pub fn predict_to_footnotes(sorted: &[RoNode]) -> HashMap<i64, Vec<i64>> {
    let mut out: HashMap<i64, Vec<i64>> = HashMap::new();
    for page in by_page(sorted) {
        for (ind, e) in page.iter().enumerate() {
            if e.label == "table" || e.label == "picture" {
                let mut k = ind + 1;
                while k < page.len() && page[k].label == "footnote" {
                    out.entry(e.cid).or_default().push(page[k].cid);
                    k += 1;
                }
            }
        }
    }
    out
}

/// `re.fullmatch(r".+([a-z,\-­])(\s*)", text)`.
fn ends_mergeable(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let Some(k) = chars.iter().rposition(|&c| !py_isspace(c)) else { return false };
    let c = chars[k];
    (c.is_ascii_lowercase() || c == ',' || c == '-' || c == '\u{AD}') && k >= 1 && !chars[..k].contains(&'\n')
}

/// `re.fullmatch(r"(\s*[a-zA-ZÀ-ɏ])(.+)", text)`.
fn starts_mergeable(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let Some(k) = chars.iter().position(|&c| !py_isspace(c)) else { return false };
    let c = chars[k];
    (c.is_ascii_alphabetic() || ('\u{C0}'..='\u{24F}').contains(&c)) && k + 1 < chars.len() && !chars[k + 1..].contains(&'\n')
}

/// `predict_merges`: text cid -> the text cids that continue its paragraph.
pub fn predict_merges(sorted: &[RoNode]) -> Vec<(i64, Vec<i64>)> {
    const SKIP: [&str; 6] = ["page_header", "page_footer", "table", "picture", "caption", "footnote"];
    let mut merges = Vec::new();
    let mut curr: isize = -1;
    for (ind, e) in sorted.iter().enumerate() {
        if ind as isize <= curr {
            continue;
        }
        if e.label != "text" {
            continue;
        }
        let mut list = Vec::new();
        let mut check = ind;
        loop {
            let mut p1 = check + 1;
            while p1 < sorted.len() && SKIP.contains(&sorted[p1].label.as_str()) {
                p1 += 1;
            }
            if p1 < sorted.len()
                && sorted[p1].label == e.label
                && (sorted[check].page_no != sorted[p1].page_no || sorted[check].is_strictly_left_of(&sorted[p1]))
            {
                if ends_mergeable(&sorted[check].text) && starts_mergeable(&sorted[p1].text) {
                    list.push(sorted[p1].cid);
                    curr = p1 as isize;
                    check = p1;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if !list.is_empty() {
            merges.push((e.cid, list));
        }
    }
    merges
}
