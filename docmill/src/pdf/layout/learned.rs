//! Assemble semantic regions while retaining the native ruled-table parser.
use super::*;
use post::{Cluster, Label::*};
type Rect = [f32; 4];
struct Item {
    rect: Rect,
    blocks: Vec<Block>,
}
fn distance(a: Rect, b: Rect) -> f32 {
    if a[2] < b[0] || b[2] < a[0] {
        return f32::INFINITY;
    }
    let gap = (a[1] - b[3]).max(b[1] - a[3]).max(0.);
    gap + 0.02 * (a[0] + a[2] - b[0] - b[2]).abs()
}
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
// Detect column bands between full-width items, then read each column down.
fn ordered(mut items: Vec<Item>, w: f32) -> Vec<Block> {
    items.sort_by(|a, b| {
        a.rect[1]
            .total_cmp(&b.rect[1])
            .then(a.rect[0].total_cmp(&b.rect[0]))
    });
    let mut out = vec![];
    let mut columns = [vec![], vec![]];
    for item in items {
        if item.rect[2] <= w * 0.505 {
            columns[0].push(item)
        } else if item.rect[0] >= w * 0.495 {
            columns[1].push(item)
        } else {
            flush(&mut columns, &mut out);
            out.extend(item.blocks);
        }
    }
    flush(&mut columns, &mut out);
    out
}
fn flush(cols: &mut [Vec<Item>; 2], out: &mut Vec<Block>) {
    let mut items = std::mem::take(&mut cols[0]);
    let n = items.len();
    items.append(&mut cols[1]);
    if n < 2 || items.len() - n < 2 {
        items.sort_by_key(|i| ((i.rect[1] / 6.).round() as i32, i.rect[0] as i32));
    }
    out.extend(items.into_iter().flat_map(|i| i.blocks));
}
fn table(c: &Canvas, r: &Cluster, base: f32) -> Vec<Block> {
    let mut parts: Vec<_> = c
        .page
        .cells
        .iter()
        .filter(|p| !p.text.trim().is_empty() && figures::inside(r.rect, p.bbox))
        .map(Part::from)
        .collect();
    let mut placed = vec![];
    let [x, y, u, v] = r.rect;
    let rules = c
        .rules
        .iter()
        .copied()
        .filter(|&b| figures::inside([x - 5., y - 5., u + 5., v + 5.], b))
        .collect::<Vec<_>>();
    grids(&mut parts, &rules, &mut placed);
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
    flow(rows, base, &mut groups);
    groups.extend(placed.into_iter().map(|p| p.1));
    groups
}

pub(super) fn assemble(d: &mut Document, c: &mut Canvas, pdf: &RenderPdf, base: f32) -> bool {
    if c.detected.is_empty() {
        return false;
    }
    let page = &c.page;
    // Very small pictures often cover text or running logos. Keep the
    // native cells in the text pass when a picture is too small to export.
    let visible = c
        .detected
        .iter()
        .filter(|r| {
            post::LABELS[r.label] != Picture
                || (r.rect[3] - r.rect[1] >= 49.5 && r.rect[2] - r.rect[0] >= 49.5)
        })
        .cloned()
        .collect::<Vec<_>>();
    let mut clusters = post::process(page, &visible);
    clusters.retain(|p| !matches!(p.label, Form | KeyValue));
    // Sparse text alone is weak evidence for semantic grouping. Keep the
    // original running-margin, aligned-column and code heuristics there.
    if page.cells.len() < 10
        && !clusters
            .iter()
            .any(|r| matches!(r.label, Picture | Table | Index))
    {
        return false;
    }
    let mut assigned = (0..clusters.len()).map(|_| Vec::new()).collect::<Vec<_>>();
    let mut skip = vec![false; clusters.len()];
    for (i, r) in clusters.iter().enumerate() {
        if r.label != Caption {
            continue;
        }
        let t = text(page, r);
        let table = t.starts_with("Table ");
        let fig = t.starts_with("Figure ") || t.starts_with("Fig. ");
        if let Some((j, _)) = clusters
            .iter()
            .enumerate()
            .filter(|(_, p)| match p.label {
                Picture => !table,
                Table | Index => !fig,
                _ => false,
            })
            .map(|(j, p)| (j, distance(r.rect, p.rect)))
            .filter(|a| a.1 < 55.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            assigned[j].push(Block::Caption(t));
            skip[i] = true;
        }
    }
    let mut image = None;
    let mut items = vec![];
    for (i, r) in clusters.iter().enumerate() {
        if skip[i] || matches!(r.label, Header | Footer) {
            continue;
        }
        let mut blocks = std::mem::take(&mut assigned[i]);
        let [x, y, u, v] = r.rect;
        match r.label {
            Picture => {
                let img = match image.get_or_insert_with(|| raster(pdf, page.number.unwrap(), 2.)) {
                    Ok(img) => img,
                    Err(e) => {
                        d.warnings.push(e.to_string());
                        return false;
                    }
                };
                let l = (x * 2. - 3.) as u32;
                let t = (y * 2. - 3.) as u32;
                let right = img.width().min((u * 2. + 3.) as u32);
                let bottom = img.height().min((v * 2. + 3.) as u32);
                if right <= l || bottom <= t {
                    continue;
                }
                let crop = image::imageops::crop_imm(img, l, t, right - l, bottom - t).to_image();
                blocks.push(d.image(Some(crop.into())));
                let labels = r
                    .cells
                    .iter()
                    .map(|&j| words(&page.cells[j].text))
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>();
                if !labels.is_empty() {
                    blocks.push(Block::Text(format!(
                        "> [text in figure, from the PDF: {}]",
                        escape(&labels.join(" · "))
                    )))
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
        items.push(Item {
            rect: r.rect,
            blocks,
        });
    }
    for (rect, b) in c.pics.drain(..) {
        if !clusters
            .iter()
            .any(|p| p.label == Picture && figures::inside(p.rect, rect))
        {
            items.push(Item {
                rect,
                blocks: vec![b],
            });
        }
    }
    c.page.blocks = ordered(items, page.width);
    true
}
