//! Assemble semantic regions while retaining the native ruled-table parser.
use super::*;
use post::{Cluster, Label::*};
type Rect = [f32; 4];
fn text(page: &Page, reg: &Cluster) -> String {
    let mut s = String::new();
    for row in lines(
        reg.cells
            .iter()
            .map(|&i| Part::from(&page.cells[i]))
            .collect(),
    ) {
        let p = flatten(&row);
        let mut t = escape(&p.t);
        if let Some(url) = p.link {
            t = format!(
                "[{t}]({})",
                url.replace(' ', "%20")
                    .replace(')', "%29")
                    .replace('(', "%28")
            )
        }
        join(&mut s, &t);
    }
    s
}
fn arrange(clusters: &mut Vec<Cluster>, page: &Page, rules: &[Rect]) {
    clusters.retain(|c| !matches!(c.label, Header | Footer | Form | KeyValue));
    let rects = clusters.iter().map(|r| r.rect).collect::<Vec<_>>();
    let ids = reading::order(&rects, page.width, page.height, rules);
    let mut old = clusters.drain(..).map(Some).collect::<Vec<_>>();
    clusters.extend(ids.into_iter().map(|i| old[i].take().unwrap()));
}

// Match adjacent runs in reading order. The stable distance sort gives
// the preceding graphic priority on ties. Consecutive footnotes stay
// immediately after their graphic, even when a caption moves above it.
fn captions(clusters: &[Cluster]) -> Vec<Option<usize>> {
    let mut prefs = vec![vec![]; clusters.len()];
    let mut matched = vec![None; clusters.len()];
    for (i, c) in clusters.iter().enumerate() {
        if c.label != Caption {
            continue;
        }
        let graphic = |j: &usize| matches!(clusters[*j].label, Picture | Table | Index);
        prefs[i].extend(
            (0..i)
                .rev()
                .take_while(graphic)
                .chain((i + 1..clusters.len()).take_while(graphic)),
        );
        let a = c.rect;
        let gap = |j: usize| {
            let b = clusters[j].rect;
            (a[0] - b[2])
                .max(b[0] - a[2])
                .max(0.)
                .hypot((a[1] - b[3]).max(b[1] - a[3]).max(0.))
        };
        prefs[i].sort_by(|&x, &y| gap(x).total_cmp(&gap(y)));
        reading::assign(i, &prefs, &mut matched);
    }
    matched
}

fn geometric(c: &Canvas, rect: Rect) -> (Vec<Part>, Vec<Placed>) {
    let mut parts: Vec<_> = c
        .page
        .cells
        .iter()
        .filter(|p| !p.text.trim().is_empty() && figures::inside(rect, p.bbox))
        .map(Part::from)
        .collect();
    let mut placed = vec![];
    let [x, y, u, v] = rect;
    let rules = c
        .rules
        .iter()
        .copied()
        .filter(|&b| figures::inside([x - 5., y - 5., u + 5., v + 5.], b))
        .collect::<Vec<_>>();
    grids(&mut parts, &rules, &mut placed);
    (parts, placed)
}

fn match_cells(page: &Page, rect: Rect, pred: tableformer::Cells) -> Option<Vec<Vec<String>>> {
    let mut cells = vec![vec![]; pred.boxes.len()];
    let mut count = 0;
    let mut weak = 0;
    for token in page
        .cells
        .iter()
        .filter(|c| !c.text.trim().is_empty() && figures::inside(rect, c.bbox))
    {
        let [x, y, u, v] = token.bbox;
        let mut best = None;
        for (i, &b) in pred.boxes.iter().enumerate() {
            let coverage = post::coverage(token.bbox, b);
            let dx = (b[0] - u).max(x - b[2]).max(0.);
            let dy = (b[1] - v).max(y - b[3]).max(0.);
            let gap = dx.hypot(dy);
            let score = coverage - gap;
            if best.is_none_or(|(_, s, _)| score > s) {
                best = Some((i, score, coverage))
            }
        }
        let (i, score, coverage) = best?;
        if score < -token.size.max(3.) {
            return None;
        }
        if coverage < 0.05 {
            weak += 1
        }
        cells[i].push(Part::from(token));
        count += 1;
    }
    if count == 0
        || weak * 5 > count
        || cells.iter().filter(|c| !c.is_empty()).count() * 4 < cells.len()
    {
        return None;
    }
    // Reassemble split runs once, before expanding the OTSL span IDs.
    let labels = cells
        .into_iter()
        .map(|parts| {
            let mut s = String::new();
            for row in lines(parts) {
                join(&mut s, &flatten(&row).t)
            }
            s
        })
        .collect::<Vec<_>>();
    let mut grid = vec![];
    for row in pred.ids {
        let r = row
            .into_iter()
            .map(|i| labels[i].clone())
            .collect::<Vec<_>>();
        if r.iter().any(|s| !s.is_empty()) {
            grid.push(r)
        }
    }
    (grid.len() >= 2).then_some(grid)
}

pub(crate) fn prepare(c: &mut Canvas, pdf: &RenderPdf) {
    let scale = 1024. / c.page.height;
    let mut image = None;
    for r in c.detected.iter().filter(|r| post::LABELS[r.label] == Table) {
        let rect = r.rect;
        if c.tables.iter().any(|(b, _)| post::coverage(rect, *b) > 0.9) {
            continue;
        }
        let (parts, placed) = geometric(c, rect);
        // A complete ruled grid is both cheaper and more reliable than
        // decoding a second grid. Reserve ML for unresolved table regions.
        if !placed.is_empty() || parts.len() < 4 {
            continue;
        }
        let Ok(img) = image.get_or_insert_with(|| raster(pdf, c.page.number.unwrap(), scale))
        else {
            break;
        };
        if let Some(pred) = tableformer::recognize(img, scale, rect)
            && let Some(grid) = match_cells(&c.page, rect, pred)
        {
            c.tables.push((rect, grid))
        }
    }
}
fn table(c: &Canvas, r: &Cluster, base: f32) -> Vec<Block> {
    let (parts, mut placed) = geometric(c, r.rect);
    if placed.is_empty()
        && let Some((_, g)) = c
            .tables
            .iter()
            .find(|(b, _)| post::coverage(r.rect, *b) > 0.95 && post::coverage(*b, r.rect) > 0.95)
    {
        return vec![Block::Table(g.clone())];
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut groups = vec![];
    let rows = lines(parts)
        .into_iter()
        .map(|v| compact(&v))
        .collect::<Vec<_>>();
    if placed.is_empty()
        && rows.len() > 1
        && rows.iter().filter(|row| row.len() > 1).count() * 2 >= rows.len()
    {
        let grid = rows
            .into_iter()
            .map(|row| row.into_iter().map(|p| sanitize(&p.t)).collect())
            .collect();
        return vec![Block::Table(grid)];
    }
    let mut rows = rows.into_iter().peekable();
    for (y, b) in placed {
        let mut band = vec![];
        while let Some(row) = rows.next_if(|r| r[0].y < y) {
            band.push(row)
        }
        flow(band, base, &mut groups);
        groups.push(b);
    }
    flow(rows.collect(), base, &mut groups);
    groups
}

pub(super) fn assemble(d: &mut Document, c: &mut Canvas, pdf: &RenderPdf, base: f32) -> bool {
    if c.detected.is_empty() {
        return false;
    }
    let page = &c.page;
    // Very small pictures often cover text or running logos. Keep the
    // native cells in the text pass when a picture is too small to export.
    let mut visible = c
        .detected
        .iter()
        .filter(|r| {
            post::LABELS[r.label] != Picture
                || (r.rect[3] - r.rect[1] >= 49.5 && r.rect[2] - r.rect[0] >= 49.5)
        })
        .cloned()
        .collect::<Vec<_>>();
    // On sparse charts, expand to the native stroke and axis-label bounds.
    // Do this before assignment to avoid emitting the axis title as a heading.
    if page.cells.len() < 10 && !visible.iter().any(|r| post::LABELS[r.label] == Caption) {
        for plot in figures::uncaptioned(c) {
            if let Some(picture) = visible.iter_mut().find(|r| {
                post::LABELS[r.label] == Picture
                    && post::coverage(r.rect, plot) > 0.8
                    && post::coverage(plot, r.rect) > 0.7
            }) {
                picture.rect = figures::union(picture.rect, plot);
            }
        }
    }
    let mut clusters = post::process(page, &visible);
    // The reduced detector sometimes classifies a short numbered
    // caption as ordinary prose, especially on sparse vector pages.
    for item in &mut clusters {
        if matches!(item.label, Text | Section)
            && item.cells.first().is_some_and(|&i| {
                let title = page.cells[i].text.trim_start();
                ["Figure ", "Fig. ", "Table "].iter().any(|prefix| {
                    title
                        .strip_prefix(prefix)
                        .is_some_and(|s| s.starts_with(char::is_numeric))
                })
            })
            && item.cells.len() <= 3
        {
            item.label = Caption;
        }
    }
    // Sparse text alone is weak evidence for semantic grouping. Keep the
    // original running-margin, aligned-column and code heuristics there.
    if page.cells.len() < 10
        && !clusters
            .iter()
            .any(|r| matches!(r.label, Picture | Table | Index))
    {
        return false;
    }
    arrange(&mut clusters, page, &c.rules);
    let matched = captions(&clusters);
    let mut skip = vec![false; clusters.len()];
    for &i in matched.iter().flatten() {
        skip[i] = true
    }
    let mut image = None;
    let mut items = vec![];
    for (i, r) in clusters.iter().enumerate() {
        if skip[i] {
            continue;
        }
        let mut blocks = vec![];
        if let Some(j) = matched[i] {
            blocks.push(Block::Caption(text(page, &clusters[j])))
        }
        match r.label {
            Picture => {
                let img = match image.get_or_insert_with(|| raster(pdf, page.number.unwrap(), 2.)) {
                    Ok(img) => img,
                    Err(e) => {
                        d.warnings.push(e.to_string());
                        return false;
                    }
                };
                let Some(crop) = figures::crop(img, r.rect) else {
                    continue;
                };
                blocks.push(d.image(Some(crop)));
                if let Some(b) = figures::quote(r.cells.iter().map(|&j| &page.cells[j])) {
                    blocks.push(b)
                }
            }
            Table | Index => blocks.extend(table(c, r, base)),
            Code => {
                let rows = lines(
                    r.cells
                        .iter()
                        .map(|&j| Part::from(&page.cells[j]))
                        .collect(),
                );
                blocks.push(Block::Code(
                    String::new(),
                    rows.iter()
                        .map(|row| flatten(row).t)
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
            }
            _ => {
                let t = text(page, r);
                if t.is_empty() {
                    continue;
                }
                blocks.push(match r.label {
                    Section => Block::Heading(2, t),
                    Caption => Block::Caption(t),
                    List => {
                        let (m, v) = marker(&t).unwrap_or(("-", &t));
                        Block::List {
                            depth: 0,
                            marker: m.into(),
                            text: v.into(),
                        }
                    }
                    _ => Block::Text(t),
                })
            }
        }
        if matches!(r.label, Picture | Table) {
            for (offset, note) in clusters[i + 1..]
                .iter()
                .take_while(|n| n.label == Footnote)
                .enumerate()
            {
                let body = text(page, note);
                if !body.is_empty() {
                    blocks.push(Block::Text(body));
                }
                skip[i + 1 + offset] = true;
            }
        }
        items.extend(blocks);
    }
    for (rect, b) in c.pics.drain(..) {
        if !clusters
            .iter()
            .any(|p| p.label == Picture && figures::inside(p.rect, rect))
        {
            items.push(b);
        }
    }
    c.page.blocks = items;
    true
}

#[test]
fn tokens_belong_to_one_span_before_expansion() {
    let cell = |x: f32, y: f32, s: &str| Cell {
        text: s.to_owned(),
        bbox: [x, y, x + 8., y + 8.],
        font: String::new(),
        size: 8.,
        hyperlink: None,
    };
    let mut page = Page {
        cells: vec![
            cell(2., 1., "Signal"),
            cell(2., 15., "-"),
            cell(10., 15., "3"),
            cell(23., 15., "V"),
        ],
        ..Page::default()
    };
    let prediction = || tableformer::Cells {
        ids: vec![vec![0, 0], vec![1, 2]],
        boxes: vec![
            [0., 0., 40., 10.],
            [0., 13., 20., 25.],
            [20., 13., 40., 25.],
        ],
    };
    let rect = [0., 0., 40., 100.];
    let grid = match_cells(&page, rect, prediction()).unwrap();
    assert_eq!(grid[0], ["Signal", "Signal"]);
    assert_eq!(grid[1], ["-3", "V"]);
    page.cells.push(cell(20., 80., "orphan"));
    assert!(match_cells(&page, rect, prediction()).is_none());
}
