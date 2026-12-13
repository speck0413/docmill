//! Cell assignment and region arbitration following layout_postprocessor.py.
use super::{Page, figures::union, heron::Region};
use Label::*;
type Rect = [f32; 4];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Label {
    Caption,
    Footnote,
    Formula,
    List,
    Footer,
    Header,
    Picture,
    Section,
    Table,
    Text,
    Title,
    Index,
    Code,
    Checked,
    Unchecked,
    Form,
    KeyValue,
}
pub(super) const LABELS: [Label; 17] = [
    Caption, Footnote, Formula, List, Footer, Header, Picture, Section, Table, Text, Title, Index,
    Code, Checked, Unchecked, Form, KeyValue,
];
impl Label {
    pub fn threshold(self) -> f32 {
        match self {
            Section | Title | Index | Code | Checked | Unchecked | Form | KeyValue => 0.45,
            _ => 0.5,
        }
    }
    fn class(self) -> usize {
        match self {
            Picture => 1,
            Table | Index => 2,
            Form | KeyValue => 3,
            _ => 0,
        }
    }
}
#[derive(Debug, Clone)]
pub(super) struct Cluster {
    pub label: Label,
    pub rect: Rect,
    pub cells: Vec<usize>,
    pub children: Vec<Cluster>,
    score: f32,
}
fn area(b: Rect) -> f32 {
    (b[2] - b[0]).max(0.) * (b[3] - b[1]).max(0.)
}
fn intersection(a: Rect, b: Rect) -> f32 {
    area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ])
}
pub(super) fn coverage(a: Rect, b: Rect) -> f32 {
    intersection(a, b) / area(a).max(1e-8)
}
fn overlaps(a: Rect, b: Rect) -> bool {
    intersection(a, b) > 0.8 * area(a).min(area(b))
}
fn loses(a: &Cluster, b: &Cluster) -> bool {
    let i = intersection(a.rect, b.rect);
    i > 0.8 * (area(a.rect) + area(b.rect) - i) && a.score - b.score < 0.1
}

#[cfg(test)]
#[test]
fn arbitration() {
    let r = |label, score, rect| Region { label, score, rect };
    let a = [10., 10., 100., 100.];
    let b = [15., 15., 90., 90.];
    let page = Page {
        width: 200.,
        height: 200.,
        ..Default::default()
    };
    let found = [
        r(6, 0.95, a),
        r(6, 0.88, b),
        r(8, 0.90, a),
        r(6, 0.98, [0., 0., 199., 199.]),
    ];
    let out = process(&page, &found, &[]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].label, Table);
    // The page's own frame outlines the full-page picture: a drawing sheet.
    let out = process(&page, &found, &[[2., 2., 197., 197.]]);
    assert!(out.iter().any(|c| c.label == Picture && c.rect[2] > 190.));
    assert_eq!(LABELS[7].threshold(), 0.45);
}
fn merge(input: Vec<Cluster>, class: usize) -> Vec<Cluster> {
    let (ratio, delta) = match class {
        0 => (1.3, 0.05),
        1 => (2., 0.3),
        _ => (2., 0.2),
    };
    // Connected components, including transitive overlaps. Visit in score order.
    let mut seen = vec![false; input.len()];
    let mut out = vec![];
    for start in 0..input.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut group = vec![start];
        let mut cursor = 0;
        while cursor < group.len() {
            let r = input[group[cursor]].rect;
            for (i, c) in input.iter().enumerate() {
                if !seen[i] && overlaps(r, c.rect) {
                    seen[i] = true;
                    group.push(i)
                }
            }
            cursor += 1;
        }
        group.sort_unstable();
        let mut best = &input[start];
        let mut found = false;
        for &i in &group {
            let a = &input[i];
            if group.iter().all(|&j| {
                let b = &input[j];
                let scale = area(a.rect) / area(b.rect).max(1e-8);
                (a.label == List && b.label == Text && (scale - 1.).abs() < 0.2)
                    || (a.label == Code && coverage(b.rect, a.rect) > 0.8)
                    || scale > ratio
                    || b.score - a.score <= delta
            }) && (!found || area(a.rect) > area(best.rect) && best.score - a.score <= delta)
            {
                best = a;
                found = true;
            }
        }
        let mut result = best.clone();
        result.cells = group
            .iter()
            .flat_map(|&j| input[j].cells.iter().copied())
            .collect();
        result.cells.sort_unstable();
        result.cells.dedup();
        out.push(result);
    }
    out
}
fn nest(c: &mut Cluster, children: Vec<Cluster>) {
    c.cells = children
        .iter()
        .flat_map(|p| p.cells.iter().copied())
        .collect();
    c.cells.sort_unstable();
    c.cells.dedup();
    c.children = children;
}
// A picture filling the page is normally a scan or a page rendered as one
// image. Keep it when the page's own linework outlines the same drawing,
// as on a full-page drawing sheet.
pub(super) fn process(page: &Page, detections: &[Region], drawn: &[Rect]) -> Vec<Cluster> {
    let mut groups: [Vec<Cluster>; 4] = Default::default();
    for r in detections {
        let mut label = LABELS[r.label];
        let sheet = || {
            drawn.iter().any(|&d| {
                let i = intersection(d, r.rect);
                i > 0.8 * (area(d) + area(r.rect) - i)
            })
        };
        if r.score < label.threshold()
            || area(r.rect) <= 0.
            || (label == Picture && area(r.rect) > 0.9 * page.width * page.height && !sheet())
        {
            continue;
        }
        if label == Title {
            label = Section
        }
        groups[label.class()].push(Cluster {
            label,
            rect: r.rect,
            cells: vec![],
            score: r.score,
            children: vec![],
        });
    }
    let [mut regular, pictures, tables, containers] = groups;
    let mut orphans = vec![];
    for (i, cell) in page.cells.iter().enumerate() {
        if cell.text.trim().is_empty() {
            continue;
        }
        let mut max = 0.2;
        let mut best = None;
        for c in &mut regular {
            let overlap = coverage(cell.bbox, c.rect);
            if overlap > max {
                best = Some(c);
                max = overlap
            }
        }
        if let Some(c) = best {
            c.cells.push(i)
        } else {
            orphans.push(Cluster {
                label: Text,
                score: 1.,
                rect: cell.bbox,
                cells: vec![i],
                children: vec![],
            })
        }
    }
    regular.retain(|c| !c.cells.is_empty() || c.label == Formula);
    regular.extend(orphans);
    for _ in 0..3 {
        let n = regular.len();
        for c in &mut regular {
            if let Some(b) = c.cells.iter().map(|&i| page.cells[i].bbox).reduce(union) {
                c.rect = if matches!(c.label, Checked | Unchecked) {
                    union(b, c.rect)
                } else {
                    b
                };
            }
        }
        regular = merge(regular, 0);
        if regular.len() == n {
            break;
        }
    }
    let mut wrappers = merge(tables, 2);
    let indices = wrappers
        .iter()
        .filter(|c| c.label == Index)
        .cloned()
        .collect::<Vec<_>>();
    wrappers.retain(|c| c.label != Table || !indices.iter().any(|b| loses(c, b)));
    let mut pictures = merge(pictures, 1);
    pictures.retain(|c| !wrappers.iter().any(|b| loses(c, b)));
    wrappers.extend(pictures);
    let mut containers = merge(containers, 3);
    containers.retain(|c| !wrappers.iter().any(|b| loses(c, b)));
    for c in &mut wrappers {
        nest(
            c,
            regular
                .iter()
                .filter(|p| coverage(p.rect, c.rect) > 0.8)
                .cloned()
                .collect(),
        );
    }
    regular.retain(|p| !wrappers.iter().any(|c| coverage(p.rect, c.rect) > 0.8));
    regular.extend(wrappers);
    for child in &regular {
        if let Some(c) = containers
            .iter_mut()
            .filter(|c| coverage(child.rect, c.rect) > 0.8)
            .min_by(|a, b| {
                area(a.rect)
                    .total_cmp(&area(b.rect))
                    .then(b.score.total_cmp(&a.score))
            })
        {
            c.children.push(child.clone());
        }
    }
    for c in &mut containers {
        if let Some(b) = c.children.iter().map(|p| p.rect).reduce(union) {
            c.rect = b;
        }
        let children = std::mem::take(&mut c.children);
        nest(c, children);
    }
    regular.extend(containers);
    regular.sort_by_key(|c| c.cells.first().copied().unwrap_or(usize::MAX));
    regular
}
