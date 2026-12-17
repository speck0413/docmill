//! docling/utils/layout_postprocessor.py (LayoutPostprocessor) and the layout
//! score of docling/models/stages/layout/layout_postprocessing_model.py, with
//! Docling's options: keep_empty_clusters=False, skip_cell_assignment=False,
//! create_orphan_clusters=True.
//!
//! Python mutates shared Cluster objects; here clusters live in one arena
//! (`Vec<Cluster>`, addressed by position) so the same aliasing holds. The
//! R-tree indexes (libspatialindex, closed-box intersection) keep the boxes the
//! clusters had when they were inserted, also after a cluster's box changes;
//! `SpatialIndex` keeps those boxes too.

use super::geom::{BBox, Origin, TextCell};
use super::types::Cluster;
use std::collections::{HashMap, HashSet};

fn is_container(l: &str) -> bool {
    matches!(l, "form" | "key_value_region")
}
fn is_table(l: &str) -> bool {
    matches!(l, "table" | "document_index")
}
fn is_wrapper(l: &str) -> bool {
    is_container(l) || is_table(l)
}
fn is_special(l: &str) -> bool {
    is_wrapper(l) || l == "picture"
}

fn confidence_threshold(label: &str) -> f64 {
    match label {
        "caption" | "footnote" | "formula" | "list_item" | "page_footer" | "page_header" | "picture"
        | "table" | "text" => 0.5,
        "section_header" | "title" | "code" | "checkbox_selected" | "checkbox_unselected" | "form"
        | "key_value_region" | "document_index" => 0.45,
        // Python raises KeyError for a label outside CONFIDENCE_THRESHOLDS.
        other => panic!("no layout confidence threshold for label {other}"),
    }
}

/// Python's `not text.strip()`: str.isspace also counts U+001C..U+001F.
fn py_blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

#[derive(Clone, Copy)]
struct Params {
    area_threshold: f64,
    conf_threshold: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Regular,
    Picture,
    Wrapper,
}

impl Kind {
    fn params(self) -> Params {
        match self {
            Kind::Regular => Params { area_threshold: 1.3, conf_threshold: 0.05 },
            Kind::Picture => Params { area_threshold: 2.0, conf_threshold: 0.3 },
            Kind::Wrapper => Params { area_threshold: 2.0, conf_threshold: 0.2 },
        }
    }
}

/// spatial.ordered_bounds.
fn ordered_bounds(b: &BBox) -> [f64; 4] {
    [py_min(b.l, b.r), py_min(b.t, b.b), py_max(b.l, b.r), py_max(b.t, b.b)]
}

fn has_positive_area(b: &BBox) -> bool {
    let [l, t, r, bo] = ordered_bounds(b);
    l < r && t < bo
}

/// spatial.ordered_bounding_box.
fn ordered_bounding_box(b: &BBox) -> BBox {
    let [l, low, r, high] = ordered_bounds(b);
    let (t, bo) = if b.coord_origin == Origin::BottomLeft { (high, low) } else { (low, high) };
    BBox { l, t, r, b: bo, coord_origin: b.coord_origin }
}

/// Python's min(a, b) / max(a, b): the first argument unless the second is strictly smaller / larger.
fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}
fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// The R-tree of SpatialClusterIndex: cluster ids with the boxes they were inserted with.
struct SpatialIndex {
    items: Vec<(usize, [f64; 4])>,
}

impl SpatialIndex {
    fn new<'a>(clusters: impl Iterator<Item = &'a Cluster>) -> Self {
        SpatialIndex { items: clusters.map(|c| (c.id, ordered_bounds(&c.bbox))).collect() }
    }
    /// Ids whose stored box meets `b` (closed intervals, as libspatialindex).
    fn candidates(&self, b: &BBox) -> HashSet<usize> {
        let q = ordered_bounds(b);
        self.items
            .iter()
            .filter(|(_, s)| !(s[0] > q[2] || s[2] < q[0] || s[1] > q[3] || s[3] < q[1]))
            .map(|(id, _)| *id)
            .collect()
    }
}

fn check_overlap(b1: &BBox, b2: &BBox, overlap: f64, containment: f64) -> bool {
    let b1 = ordered_bounding_box(b1);
    let b2 = ordered_bounding_box(b2);
    if !has_positive_area(&b1) || !has_positive_area(&b2) {
        return false;
    }
    let iou = b1.intersection_over_union(&b2);
    let c1 = b1.intersection_over_self(&b2);
    let c2 = b2.intersection_over_self(&b1);
    iou > overlap || c1 > containment || c2 > containment
}

/// UnionFind over ids. Groups come out in the order their first member was
/// inserted, members in insertion order, as the Python dicts give them; which
/// element becomes the root does not change that.
struct UnionFind {
    order: Vec<usize>,
    parent: HashMap<usize, usize>,
    rank: HashMap<usize, usize>,
}

impl UnionFind {
    fn new(ids: &[usize]) -> Self {
        UnionFind {
            order: ids.to_vec(),
            parent: ids.iter().map(|&i| (i, i)).collect(),
            rank: ids.iter().map(|&i| (i, 0)).collect(),
        }
    }
    fn find(&mut self, x: usize) -> usize {
        let p = self.parent[&x];
        if p != x {
            let root = self.find(p);
            self.parent.insert(x, root);
        }
        self.parent[&x]
    }
    fn union(&mut self, x: usize, y: usize) {
        let (rx, ry) = (self.find(x), self.find(y));
        if rx == ry {
            return;
        }
        let (kx, ky) = (self.rank[&rx], self.rank[&ry]);
        if kx > ky {
            self.parent.insert(ry, rx);
        } else if kx < ky {
            self.parent.insert(rx, ry);
        } else {
            self.parent.insert(ry, rx);
            *self.rank.get_mut(&rx).unwrap() += 1;
        }
    }
    fn groups(&mut self) -> Vec<Vec<usize>> {
        let mut keys: Vec<usize> = Vec::new();
        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for elem in self.order.clone() {
            let root = self.find(elem);
            groups
                .entry(root)
                .or_insert_with(|| {
                    keys.push(root);
                    Vec::new()
                })
                .push(elem);
        }
        keys.into_iter().map(|k| groups.remove(&k).unwrap()).collect()
    }
}

fn dedup_cells(cells: Vec<TextCell>) -> Vec<TextCell> {
    let mut seen = HashSet::new();
    cells.into_iter().filter(|c| seen.insert(c.index)).collect()
}

fn sort_cells(mut cells: Vec<TextCell>) -> Vec<TextCell> {
    cells.sort_by_key(|c| c.index); // stable, as Python's sorted
    cells
}

/// _sort_clusters(mode="id"): (first cell index or sys.maxsize, top, left), stable.
fn sort_clusters_by_id(clusters: &mut [Cluster]) {
    let key = |c: &Cluster| (c.cells.iter().map(|x| x.index).min().unwrap_or(i64::MAX as usize), c.bbox.t, c.bbox.l);
    clusters.sort_by(|a, b| {
        let (ka, kb) = (key(a), key(b));
        ka.0.cmp(&kb.0)
            .then(ka.1.partial_cmp(&kb.1).unwrap_or(std::cmp::Ordering::Equal))
            .then(ka.2.partial_cmp(&kb.2).unwrap_or(std::cmp::Ordering::Equal))
    });
}

struct Processor<'a> {
    cells: &'a [TextCell],
    page_area: f64,
    /// Every cluster the Python objects stand for, by position.
    arena: Vec<Cluster>,
    all_ids_max: Option<usize>,
    regular_index: SpatialIndex,
    picture_index: SpatialIndex,
    wrapper_index: SpatialIndex,
}

impl Processor<'_> {
    fn index_of(&self, kind: Kind) -> &SpatialIndex {
        match kind {
            Kind::Regular => &self.regular_index,
            Kind::Picture => &self.picture_index,
            Kind::Wrapper => &self.wrapper_index,
        }
    }

    fn should_prefer(&self, cand: usize, other: usize, p: Params) -> bool {
        let (c, o) = (&self.arena[cand], &self.arena[other]);
        if c.label == "list_item" && o.label == "text" {
            let ratio = c.bbox.area() / o.bbox.area();
            if (1.0 - ratio).abs() < 0.2 {
                return true;
            }
        }
        if c.label == "code" && o.bbox.intersection_over_self(&c.bbox) > 0.8 {
            return true;
        }
        let ratio = c.bbox.area() / o.bbox.area();
        let conf_diff = o.confidence - c.confidence;
        !(ratio <= p.area_threshold && conf_diff > p.conf_threshold)
    }

    fn select_best(&self, group: &[usize], p: Params) -> usize {
        let mut best: Option<usize> = None;
        for &cand in group {
            if group.iter().all(|&other| other == cand || self.should_prefer(cand, other, p)) {
                match best {
                    None => best = Some(cand),
                    Some(b) => {
                        let (c, bb) = (&self.arena[cand], &self.arena[b]);
                        if c.bbox.area() > bb.bbox.area() && bb.confidence - c.confidence <= p.conf_threshold {
                            best = Some(cand);
                        }
                    }
                }
            }
        }
        best.unwrap_or(group[0])
    }

    /// _remove_overlapping_clusters over arena positions.
    fn remove_overlapping(&mut self, clusters: Vec<usize>, kind: Kind) -> Vec<usize> {
        if clusters.is_empty() {
            return clusters;
        }
        let ids: Vec<usize> = clusters.iter().map(|&i| self.arena[i].id).collect();
        let by_id: HashMap<usize, usize> = ids.iter().copied().zip(clusters.iter().copied()).collect();
        let mut uf = UnionFind::new(&ids);
        for &pos in &clusters {
            let c = &self.arena[pos];
            let mut cands = self.index_of(kind).candidates(&c.bbox);
            cands.retain(|id| by_id.contains_key(id));
            cands.remove(&c.id);
            let hits: Vec<usize> = cands
                .into_iter()
                .filter(|other| check_overlap(&c.bbox, &self.arena[by_id[other]].bbox, 0.8, 0.8))
                .collect();
            let cid = c.id;
            for other in hits {
                uf.union(cid, other);
            }
        }
        let p = kind.params();
        let mut result = Vec::new();
        for group in uf.groups() {
            if group.len() == 1 {
                result.push(by_id[&group[0]]);
                continue;
            }
            let members: Vec<usize> = group.iter().map(|id| by_id[id]).collect();
            let best = self.select_best(&members, p);
            let mut cells = std::mem::take(&mut self.arena[best].cells);
            for &m in &members {
                if m != best {
                    cells.extend(self.arena[m].cells.iter().cloned());
                }
            }
            self.arena[best].cells = sort_cells(dedup_cells(cells));
            result.push(best);
        }
        result
    }

    fn assign_cells(&mut self, clusters: &[usize]) {
        for &c in clusters {
            self.arena[c].cells.clear();
        }
        let order: HashMap<usize, usize> = clusters.iter().enumerate().map(|(o, &c)| (self.arena[c].id, o)).collect();
        let by_id: HashMap<usize, usize> = clusters.iter().map(|&c| (self.arena[c].id, c)).collect();
        let index = SpatialIndex::new(clusters.iter().map(|&c| &self.arena[c]));
        for cell in self.cells {
            if py_blank(&cell.text) {
                continue;
            }
            let cb = cell.rect.to_bounding_box();
            if cb.area() <= 0.0 {
                continue;
            }
            let mut best_overlap = 0.2;
            let mut best: Option<usize> = None;
            let mut cands: Vec<usize> = index.candidates(&cb).into_iter().filter(|id| by_id.contains_key(id)).collect();
            cands.sort_by_key(|id| order[id]);
            for id in cands {
                let pos = by_id[&id];
                let r = cb.intersection_over_self(&ordered_bounding_box(&self.arena[pos].bbox));
                if r > best_overlap {
                    best_overlap = r;
                    best = Some(pos);
                }
            }
            if let Some(pos) = best {
                self.arena[pos].cells.push(cell.clone());
            }
        }
        for &c in clusters {
            let cells = std::mem::take(&mut self.arena[c].cells);
            self.arena[c].cells = dedup_cells(cells);
        }
    }

    fn adjust_bboxes(&mut self, clusters: &[usize]) {
        for &c in clusters {
            let cl = &mut self.arena[c];
            if cl.cells.is_empty() {
                continue;
            }
            let boxes: Vec<BBox> = cl.cells.iter().map(|x| x.rect.to_bounding_box()).collect();
            let min = |f: fn(&BBox) -> f64| boxes.iter().skip(1).map(f).fold(f(&boxes[0]), py_min);
            let max = |f: fn(&BBox) -> f64| boxes.iter().skip(1).map(f).fold(f(&boxes[0]), py_max);
            let cells_bbox = BBox::tl(min(|b| b.l), min(|b| b.t), max(|b| b.r), max(|b| b.b));
            if matches!(cl.label.as_str(), "table" | "checkbox_selected" | "checkbox_unselected") {
                cl.bbox = BBox::tl(
                    py_min(cl.bbox.l, cells_bbox.l),
                    py_min(cl.bbox.t, cells_bbox.t),
                    py_max(cl.bbox.r, cells_bbox.r),
                    py_max(cl.bbox.b, cells_bbox.b),
                );
            } else {
                cl.bbox = cells_bbox;
            }
        }
    }

    fn process_regular(&mut self, regular: Vec<usize>) -> Vec<usize> {
        let mut clusters: Vec<usize> = regular
            .into_iter()
            .filter(|&c| self.arena[c].confidence >= confidence_threshold(&self.arena[c].label))
            .collect();
        for &c in &clusters {
            if self.arena[c].label == "title" {
                self.arena[c].label = "section_header".into();
            }
        }
        self.assign_cells(&clusters);
        clusters.retain(|&c| !self.arena[c].cells.is_empty() || self.arena[c].label == "formula");
        let assigned: HashSet<usize> =
            clusters.iter().flat_map(|&c| self.arena[c].cells.iter().map(|x| x.index)).collect();
        let unassigned: Vec<TextCell> =
            self.cells.iter().filter(|c| !assigned.contains(&c.index) && !py_blank(&c.text)).cloned().collect();
        let next_id = self.all_ids_max.unwrap_or(0) + 1;
        for (i, cell) in unassigned.into_iter().enumerate() {
            self.arena.push(Cluster {
                id: next_id + i,
                label: "text".into(),
                bbox: cell.rect.to_bounding_box(),
                confidence: cell.confidence,
                cells: vec![cell],
                children: Vec::new(),
            });
            clusters.push(self.arena.len() - 1);
        }
        let mut prev = clusters.len() + 1;
        for _ in 0..3 {
            if prev == clusters.len() {
                break;
            }
            prev = clusters.len();
            self.adjust_bboxes(&clusters);
            clusters = self.remove_overlapping(clusters, Kind::Regular);
        }
        clusters
    }

    /// _set_cluster_children. Children are snapshots of the arena clusters:
    /// nothing changes those afterwards but re-sorting their sorted cells.
    fn set_children(&mut self, cluster: usize, children: Vec<usize>) {
        if children.is_empty() {
            return;
        }
        let mut kids: Vec<Cluster> = children.iter().map(|&c| self.arena[c].clone()).collect();
        sort_clusters_by_id(&mut kids);
        let cl = &mut self.arena[cluster];
        if is_container(&cl.label) {
            let min = |f: fn(&Cluster) -> f64| kids.iter().skip(1).map(f).fold(f(&kids[0]), py_min);
            let max = |f: fn(&Cluster) -> f64| kids.iter().skip(1).map(f).fold(f(&kids[0]), py_max);
            cl.bbox = BBox::tl(min(|c| c.bbox.l), min(|c| c.bbox.t), max(|c| c.bbox.r), max(|c| c.bbox.b));
        }
        let cells: Vec<TextCell> = kids.iter().flat_map(|k| k.cells.iter().cloned()).collect();
        cl.cells = sort_cells(dedup_cells(cells));
        cl.children = kids;
    }

    /// The container chosen for `child`: min over (area, -confidence, id), first minimum wins.
    fn parent_of(&self, child: usize, conts: &[usize]) -> Option<usize> {
        let key = |x: usize| (self.arena[x].bbox.area(), -self.arena[x].confidence, self.arena[x].id);
        let mut best: Option<usize> = None;
        for &p in conts {
            if self.arena[child].bbox.intersection_over_self(&self.arena[p].bbox) <= 0.8 {
                continue;
            }
            match best {
                None => best = Some(p),
                Some(b) => {
                    let (kp, kb) = (key(p), key(b));
                    if kp.0 < kb.0 || (kp.0 == kb.0 && (kp.1 < kb.1 || (kp.1 == kb.1 && kp.2 < kb.2))) {
                        best = Some(p);
                    }
                }
            }
        }
        best.map(|b| self.arena[b].id)
    }

    fn process_special(&mut self, special: Vec<usize>, regular: &[usize]) -> Vec<usize> {
        let mut sc: Vec<usize> = special
            .into_iter()
            .filter(|&c| self.arena[c].confidence >= confidence_threshold(&self.arena[c].label))
            .collect();
        if self.page_area > 0.0 {
            sc.retain(|&c| !(self.arena[c].label == "picture" && self.arena[c].bbox.area() / self.page_area > 0.90));
        }
        let pics: Vec<usize> = sc.iter().copied().filter(|&c| self.arena[c].label == "picture").collect();
        let pics = self.remove_overlapping(pics, Kind::Picture);
        let tables: Vec<usize> = sc.iter().copied().filter(|&c| is_table(&self.arena[c].label)).collect();
        let tables = self.remove_overlapping(tables, Kind::Wrapper);
        let conts: Vec<usize> = sc.iter().copied().filter(|&c| is_container(&self.arena[c].label)).collect();
        let conts = self.remove_overlapping(conts, Kind::Wrapper);

        let sc = self.cross_type_overlaps(pics.iter().chain(&tables).chain(&conts).copied().collect());
        let pics: Vec<usize> = sc.iter().copied().filter(|&c| self.arena[c].label == "picture").collect();
        let tables: Vec<usize> = sc.iter().copied().filter(|&c| is_table(&self.arena[c].label)).collect();
        let conts: Vec<usize> = sc.iter().copied().filter(|&c| is_container(&self.arena[c].label)).collect();

        let nested: Vec<usize> = tables.iter().chain(&pics).copied().collect();
        for &n in &nested {
            let kids: Vec<usize> = regular
                .iter()
                .copied()
                .filter(|&r| self.arena[r].bbox.intersection_over_self(&self.arena[n].bbox) > 0.8)
                .collect();
            self.set_children(n, kids);
        }
        let mut parent_by_child: HashMap<usize, usize> = HashMap::new();
        for &n in &nested {
            if let Some(p) = self.parent_of(n, &conts) {
                parent_by_child.insert(self.arena[n].id, p);
            }
        }
        let nested_regular: HashSet<usize> =
            nested.iter().flat_map(|&n| self.arena[n].children.iter().map(|c| c.id)).collect();
        let mut parent_by_regular: HashMap<usize, usize> = HashMap::new();
        for &r in regular {
            if nested_regular.contains(&self.arena[r].id) {
                continue;
            }
            if let Some(p) = self.parent_of(r, &conts) {
                parent_by_regular.insert(self.arena[r].id, p);
            }
        }
        for &c in &conts {
            let cid = self.arena[c].id;
            let nested_kids =
                nested.iter().copied().filter(|&n| parent_by_child.get(&self.arena[n].id) == Some(&cid));
            let direct: Vec<usize> =
                regular.iter().copied().filter(|&r| parent_by_regular.get(&self.arena[r].id) == Some(&cid)).collect();
            let all: Vec<usize> = direct.into_iter().chain(nested_kids).collect();
            self.set_children(c, all);
        }
        pics.into_iter().chain(tables).chain(conts).collect()
    }

    fn resolve_pairs(&self, losers: &[usize], winners: &[usize]) -> HashSet<usize> {
        let mut drop = HashSet::new();
        for &l in losers {
            for &w in winners {
                let (lc, wc) = (&self.arena[l], &self.arena[w]);
                if lc.bbox.intersection_over_union(&wc.bbox) <= 0.8 {
                    continue;
                }
                if lc.confidence - wc.confidence < 0.1 {
                    drop.insert(lc.id);
                    break;
                }
            }
        }
        drop
    }

    fn cross_type_overlaps(&self, sc: Vec<usize>) -> Vec<usize> {
        let of = |l: &str| -> Vec<usize> { sc.iter().copied().filter(|&c| self.arena[c].label == l).collect() };
        let tables = of("table");
        let docs = of("document_index");
        let pics = of("picture");
        let conts: Vec<usize> = sc.iter().copied().filter(|&c| is_container(&self.arena[c].label)).collect();
        let mut remove = self.resolve_pairs(&tables, &docs);
        let td: Vec<usize> = tables.iter().chain(&docs).copied().collect();
        remove.extend(self.resolve_pairs(&pics, &td));
        let surviving: Vec<usize> =
            tables.iter().chain(&docs).chain(&pics).copied().filter(|&c| !remove.contains(&self.arena[c].id)).collect();
        remove.extend(self.resolve_pairs(&conts, &surviving));
        sc.into_iter().filter(|&c| !remove.contains(&self.arena[c].id)).collect()
    }
}

/// LayoutPostprocessor(page, clusters, options).postprocess() for one page.
/// `cells` are the page's line cells (page.cells); `raw` the layout model's clusters.
pub fn postprocess(raw: Vec<Cluster>, cells: &[TextCell], page_width: f64, page_height: f64) -> Vec<Cluster> {
    let all_ids_max = raw.iter().map(|c| c.id).max();
    let regular: Vec<usize> = (0..raw.len()).filter(|&i| !is_special(&raw[i].label)).collect();
    let special: Vec<usize> = (0..raw.len()).filter(|&i| is_special(&raw[i].label)).collect();
    let mut p = Processor {
        cells,
        page_area: page_width * page_height,
        regular_index: SpatialIndex::new(regular.iter().map(|&i| &raw[i])),
        picture_index: SpatialIndex::new(special.iter().map(|&i| &raw[i]).filter(|c| c.label == "picture")),
        wrapper_index: SpatialIndex::new(special.iter().map(|&i| &raw[i]).filter(|c| is_wrapper(&c.label))),
        arena: raw,
        all_ids_max,
    };
    let regular = p.process_regular(regular);
    let special = p.process_special(special, &regular);
    let contained: HashSet<usize> = special
        .iter()
        .filter(|&&s| is_table(&p.arena[s].label) || p.arena[s].label == "picture")
        .flat_map(|&s| p.arena[s].children.iter().map(|c| c.id))
        .collect();
    let mut out: Vec<Cluster> = regular
        .iter()
        .filter(|&&r| !contained.contains(&p.arena[r].id))
        .chain(special.iter())
        .map(|&i| p.arena[i].clone())
        .collect();
    sort_clusters_by_id(&mut out);
    for c in &mut out {
        c.cells = sort_cells(std::mem::take(&mut c.cells));
        for k in &mut c.children {
            k.cells = sort_cells(std::mem::take(&mut k.cells));
        }
    }
    out
}

/// LayoutPostprocessingModel._update_layout_score: numpy mean of the
/// post-processed clusters' confidences, 0.0 when there are none.
pub fn layout_score(clusters: &[Cluster]) -> f64 {
    if clusters.is_empty() {
        return 0.0;
    }
    let v: Vec<f64> = clusters.iter().map(|c| c.confidence).collect();
    super::numpy::mean(&v)
}
