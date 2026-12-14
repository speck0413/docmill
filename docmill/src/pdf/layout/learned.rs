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
        join(&mut s, &p.t);
    }
    s
}
// Standalone addenda can start with a large title above a publication
// date, beside a logo. Keep that group ahead of the body columns.
fn page_title(clusters: &mut Vec<Cluster>, page: &Page, base: f32) -> Option<Cluster> {
    let i = clusters.iter().position(|c| {
        matches!(c.label, Header | Section | Title)
            && c.rect[3] < page.height * 0.065
            && c.cells.iter().any(|&i| {
                let p = Part::from(&page.cells[i]);
                p.bold
                    && p.size > base * 1.2
                    && p.t.trim().contains(' ')
                    && p.t.contains(char::is_uppercase)
                    && !p.t.contains(char::is_lowercase)
            })
    })?;
    let mut title = clusters.remove(i);
    title.label = Section;
    for c in clusters
        .iter_mut()
        .filter(|c| c.label == Header && c.rect[1] > title.rect[3])
    {
        let t = text(page, c);
        if t.len() <= 16
            && t.chars().filter(char::is_ascii_digit).count() >= 6
            && t.matches(['-', '/']).count() == 2
        {
            c.label = Text;
        }
    }
    Some(title)
}

fn arrange(clusters: &mut Vec<Cluster>, page: &Page, rules: &[Rect]) {
    clusters.retain(|c| !matches!(c.label, Header | Footer | Form | KeyValue));
    // A centred title, note or figure can form a separate root in the
    // overlap graph. On a single-column page with successive numbered
    // headings, follow the printed order across such interruptions.
    let headings = clusters
        .iter()
        .filter(|c| {
            c.label == Section
                && c.rect[0] < page.width * 0.2
                && c.cells.first().is_some_and(|&i| {
                    page.cells[i]
                        .text
                        .trim_start()
                        .starts_with(|c: char| c.is_ascii_digit())
                })
        })
        .count();
    if headings >= 2
        && clusters
            .iter()
            .any(|c| c.rect[2] - c.rect[0] > page.width * 0.62)
        && !clusters
            .iter()
            .any(|c| c.rect[0] > page.width * 0.49 && c.rect[2] - c.rect[0] > page.width * 0.24)
    {
        clusters.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
        return;
    }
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

// A detector's loose crop can drop the first rail, include the previous
// heading or break a table in half. Resolve physically connected grids
// on the page before assigning text to the remaining regions.
fn physical_tables(c: &mut Canvas, listings: &[Rect]) {
    for (_, block, rect) in native_tables(c) {
        let Block::Table(grid) = block else { continue };
        // A frame around a program listing is not a table.
        if listings
            .iter()
            .any(|&l| post::coverage(rect, l) > 0.5 || post::coverage(l, rect) > 0.8)
        {
            continue;
        }
        // A ruled frame around numbered figures is page layout.
        if c.page
            .cells
            .iter()
            .any(|p| figures::caption(p) && figures::inside(rect, p.bbox))
            && (c.pics.iter().any(|(p, _)| figures::inside(rect, *p))
                || c.diagonals
                    .iter()
                    .filter(|&&d| figures::inside(rect, d))
                    .take(3)
                    .count()
                    == 3)
        {
            continue;
        }
        // A small grid inside a drawing may be a legend or a title
        // block. Keep the image intact in the absence of table evidence.
        if c.detected.iter().any(|r| {
            post::LABELS[r.label] == Picture
                && r.score > Picture.threshold()
                && post::coverage(rect, r.rect) > 0.9
                && post::coverage(r.rect, rect) < 0.55
        }) && !c.detected.iter().any(|r| {
            post::LABELS[r.label] == Table
                && r.score > Table.threshold()
                && post::coverage(r.rect, rect) > 0.8
        }) {
            continue;
        }
        // A confident picture with drawn evidence (curves, slanted strokes,
        // an embedded bitmap, or dense linework with little text such as
        // histogram bars) is a drawing even where ruled frames surround
        // it: plots in a layout grid, a drawing beside a table, a reflow
        // chart in a test-method cell. A table's rules frame its text.
        let graphic = |r: &heron::Region| {
            let within = |set: &[[f32; 4]]| {
                set.iter()
                    .filter(|&&d| figures::inside(r.rect, d))
                    .take(400)
                    .count()
            };
            let words = c
                .page
                .cells
                .iter()
                .filter(|p| !p.text.trim().is_empty() && figures::inside(r.rect, p.bbox))
                .count();
            let marks = within(&c.marks);
            post::LABELS[r.label] == Picture
                && r.score > Picture.threshold()
                && (c.pics.iter().any(|(p, _)| figures::inside(r.rect, *p))
                    || within(&c.diagonals) >= 3
                    || marks >= 40 && marks >= 4 * words)
        };
        let pictured = c
            .detected
            .iter()
            .filter(|r| graphic(r) && post::coverage(r.rect, rect) > 0.5)
            .map(|r| post::coverage(rect, r.rect))
            .sum::<f32>();
        // Where drawings fill the frame and the model sees no table over
        // the whole of it, the frame is page layout, not a table.
        if pictured > 0.3
            && !c.detected.iter().any(|r| {
                matches!(post::LABELS[r.label], Table | Index)
                    && r.score > Table.threshold()
                    && post::coverage(rect, r.rect) > 0.8
            })
        {
            continue;
        }
        let keep = c
            .detected
            .iter()
            .map(|r| graphic(r) && post::coverage(rect, r.rect) < 0.6)
            .collect::<Vec<_>>();
        let mut keep = keep.into_iter();
        c.detected.retain(|r| {
            keep.next().unwrap()
                || !matches!(post::LABELS[r.label], Picture | Table | Index)
                || post::coverage(r.rect, rect) < 0.65 && post::coverage(rect, r.rect) < 0.8
        });
        c.detected.push(heron::Region {
            rect,
            label: post::LABELS.iter().position(|l| *l == Table).unwrap(),
            score: 1.,
        });
        c.tables.push((rect, grid));
    }
}

// Shading around a program listing can resemble a table or image. A
// left-aligned stack of monospaced lines without a column divider is
// stronger evidence than the tint. Leave physically solved tables alone.
fn listing(c: &Canvas, rect: Rect) -> Option<Rect> {
    let [l, t, r, b] = rect;
    if r - l < 100.
        || b - t < 24.
        || c.tables.iter().any(|(a, _)| post::coverage(rect, *a) > 0.7)
        || c.pics.iter().any(|(p, _)| figures::inside(rect, *p))
        || c.rules.iter().any(|&[x, y, u, v]| {
            u - x < 1. && x > l + 12. && x < r - 12. && v.min(b) - y.max(t) > 0.45 * (b - t)
        })
    {
        return None;
    }
    let parts = c
        .page
        .cells
        .iter()
        .filter(|p| figures::inside(rect, p.bbox) && !p.text.trim().is_empty())
        .map(Part::from)
        .filter(|p| p.mono)
        .collect::<Vec<_>>();
    if parts.len() < 3 {
        return None;
    }
    let rows = lines(parts);
    if rows.len() < 3
        || rows
            .iter()
            .filter(|row| row[0].x < l + (r - l) * 0.25 && compact(row).len() == 1)
            .count()
            * 4
            < rows.len() * 3
    {
        return None;
    }
    Some(extent(&rows))
}
fn exclude_listings(c: &mut Canvas) {
    let mut regions = vec![];
    for r in &c.detected {
        let label = post::LABELS[r.label];
        if matches!(label, Table | Picture)
            && r.score >= label.threshold()
            && let Some(rect) = listing(c, r.rect)
        {
            regions.push((r.rect, rect));
        }
    }
    for (old, rect) in regions {
        c.detected
            .retain(|r| r.rect != old || !matches!(post::LABELS[r.label], Table | Picture));
        c.detected.push(heron::Region {
            rect,
            label: post::LABELS.iter().position(|l| *l == Code).unwrap(),
            score: 1.,
        });
    }
}

pub(crate) fn prepare(c: &mut Canvas, pdf: &RenderPdf) {
    let listings = listing::find(
        &c.page.cells.iter().collect::<Vec<_>>(),
        &c.rules,
        c.page.width,
    )
    .into_iter()
    .map(|l| l.rect)
    .collect::<Vec<_>>();
    physical_tables(c, &listings);
    exclude_listings(c);
    // Font and line evidence for a listing outranks the detector, which
    // can see a framed listing with line numbers as a table.
    for &l in &listings {
        c.detected.retain(|r| {
            matches!(post::LABELS[r.label], Header | Footer)
                || post::coverage(r.rect, l) < 0.5
                    && !(matches!(post::LABELS[r.label], Table | Index | Code)
                        && post::coverage(l, r.rect) > 0.5)
        });
        c.detected.push(heron::Region {
            rect: l,
            label: post::LABELS.iter().position(|l| *l == Code).unwrap(),
            score: 1.,
        });
    }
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
    if let Some((_, g)) = c.tables.iter().find(|(rect, _)| *rect == r.rect) {
        return vec![Block::Table(g.clone())];
    }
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
    for (y, b, _) in placed {
        let mut band = vec![];
        while let Some(row) = rows.next_if(|r| r[0].y < y) {
            band.push(row)
        }
        flow(band, base, &mut groups, &mut vec![]);
        groups.push(b);
    }
    flow(rows.collect(), base, &mut groups, &mut vec![]);
    groups
}

#[test]
fn separate_numbered_heading() {
    assert!(!numbered_caption("Table 5."));
    assert!(numbered_caption("Figure 1. Results"));
    assert!(!numbered_caption("Table 5 shows all configurations."));
}

fn numbered_caption(title: &str) -> bool {
    let title = title.trim();
    ["Figure ", "Fig. ", "Table "].iter().any(|prefix| {
        title
            .strip_prefix(prefix)
            .and_then(|s| s.split_once(char::is_whitespace))
            .is_some_and(|(number, body)| {
                number.starts_with(char::is_numeric) && number.ends_with('.') && !body.is_empty()
            })
    })
}

// The tallest horizontal band of `rect` that no table enters, when it is
// at least half of the outline's height.
fn clear_band(rect: Rect, tables: impl Iterator<Item = Rect>) -> Option<Rect> {
    let mut cuts = tables
        .map(|t| (t[1].max(rect[1]), t[3].min(rect[3])))
        .collect::<Vec<_>>();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut top, mut best) = (rect[1], None::<(f32, f32)>);
    for (a, b) in cuts.into_iter().chain([(rect[3], rect[3])]) {
        if best.is_none_or(|(s, e)| a - top > e - s) {
            best = Some((top, a));
        }
        top = top.max(b);
    }
    let (s, e) = best?;
    (e - s >= 0.5 * (rect[3] - rect[1])).then_some([rect[0], s, rect[2], e])
}

pub(super) fn assemble(
    d: &mut Document,
    c: &mut Canvas,
    crops: &mut figures::Crops,
    base: f32,
    running: impl Fn(&Cell, f32) -> bool,
    extra: Option<&[(Option<usize>, Rect)]>,
) -> bool {
    if c.detected.is_empty() || contents::detected(&c.page) {
        return false;
    }
    let page = &c.page;
    // Aligned section starts and a genuine gutter are stronger evidence
    // than a region treating side-by-side bullet lists as one table.
    if page.cells.len() >= 16 {
        let titles = page
            .cells
            .iter()
            .filter(|p| p.size > base * 1.05)
            .map(Part::from)
            .collect::<Vec<_>>();
        if let Some(y) = paired_headings(page, &titles, base) {
            let mid = page.width * 0.5;
            let band = page
                .cells
                .iter()
                .filter(|p| p.bbox[1] >= y && p.bbox[1] < y + page.height * 0.2);
            if band.clone().filter(|p| p.bbox[2] < mid).take(5).count() == 5
                && band.clone().filter(|p| p.bbox[0] > mid).take(5).count() == 5
                && !band.clone().any(|p| p.bbox[0] < mid && p.bbox[2] > mid)
            {
                return false;
            }
        }
    }
    // Native caption boundaries are more specific than a detector
    // region enclosing two figures or swallowing an intervening note.
    let caps = page
        .cells
        .iter()
        .filter(|p| figures::caption(p))
        .collect::<Vec<_>>();
    if caps
        .iter()
        .any(|p| figures::register(page, p) || figures::drawings::noted(c, p).is_some())
        || caps.len() >= 2
            && c.detected.iter().any(|r| {
                post::LABELS[r.label] == Picture
                    && caps.iter().any(|p| figures::inside(r.rect, p.bbox))
                    && caps
                        .iter()
                        .filter(|p| p.bbox[3] > r.rect[1] && p.bbox[1] < r.rect[3] + 30.)
                        .count()
                        >= 2
            })
    {
        return false;
    }
    let mut visible = c.detected.clone();
    visible.retain(|r| {
        post::LABELS[r.label] != Picture
            || !figures::images::ornament(c, r.rect)
                && (r.rect[3] - r.rect[1] >= 15.
                    || c.pics.iter().any(|(p, _)| figures::inside(r.rect, *p))
                    || c.marks
                        .iter()
                        .filter(|&&p| figures::inside(r.rect, p))
                        .take(8)
                        .count()
                        >= 8)
    });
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
    // Printed outlines and panel titles give more precise edges than a
    // raster prediction, particularly next to footnotes and ruled grids.
    for (cap, rect) in figures::drawings::find(c) {
        visible.retain(|r| {
            !matches!(post::LABELS[r.label], Picture | Table)
                || post::coverage(r.rect, rect) < 0.7 && post::coverage(rect, r.rect) < 0.7
        });
        let region = |label, rect| heron::Region {
            label: post::LABELS.iter().position(|&l| l == label).unwrap(),
            score: 1.,
            rect,
        };
        visible.push(region(Picture, rect));
        if let Some(i) = cap {
            let b = page.cells[i].bbox;
            visible.retain(|r| post::coverage(r.rect, b) < 0.7);
            visible.push(region(Caption, b));
        }
    }
    // Linework heuristics may find a drawing the model missed. Add it
    // only where no detected picture or table already claims the area.
    // One exception: a model picture enclosing two or more separately
    // drawn regions (figures side by side, a drawing above its dimension
    // table) is less specific than those regions. Native tables among
    // them stay tables.
    let extra = extra.unwrap_or_default();
    let mut split = vec![];
    visible.retain(|r| {
        if post::LABELS[r.label] != Picture {
            return true;
        }
        let inner = extra
            .iter()
            .map(|e| e.1)
            .filter(|&e| post::coverage(e, r.rect) > 0.9)
            .collect::<Vec<_>>();
        if inner.len() >= 2 {
            split.extend(inner);
            return false;
        }
        true
    });
    split.retain(|&e| !c.tables.iter().any(|(t, _)| post::coverage(e, *t) > 0.5));
    for rect in split {
        visible.push(heron::Region {
            label: post::LABELS.iter().position(|&l| l == Picture).unwrap(),
            score: 1.,
            rect,
        });
    }
    for &(_, rect) in extra {
        let claims = visible
            .iter()
            .filter(|r| {
                matches!(post::LABELS[r.label], Picture | Table | Index)
                    && (post::coverage(rect, r.rect) > 0.2 || post::coverage(r.rect, rect) > 0.2)
            })
            .collect::<Vec<_>>();
        // A drawing sheet can hold its dimension tables inside the frame.
        // Tables there do not claim the drawing: keep the tallest band of
        // the outline clear of them.
        let rect = if claims.is_empty() {
            Some(rect)
        } else if claims
            .iter()
            .all(|r| post::LABELS[r.label] != Picture && post::coverage(r.rect, rect) > 0.9)
        {
            clear_band(rect, claims.iter().map(|r| r.rect))
        } else {
            None
        };
        if let Some(rect) = rect {
            visible.push(heron::Region {
                label: post::LABELS.iter().position(|&l| l == Picture).unwrap(),
                score: 1.,
                rect,
            });
        }
    }
    // A numbered caption is strong evidence of a drawing next to it.
    // Where neither the model nor the linework placed one there, recover
    // the drawing from the ink up to the running text above, and let it
    // take precedence over the regions the model read inside it.
    for cap in caps.iter().filter(|p| !figures::register(page, p)) {
        let [x, y, u, v] = cap.bbox;
        let attached = visible.iter().any(|r| {
            let [l, t, w, b] = r.rect;
            post::LABELS[r.label] == Picture
                && l < u
                && x < w
                && (figures::inside(r.rect, cap.bbox)
                    || (-cap.size..cap.size * 4.).contains(&(y - b))
                    || (-cap.size..cap.size * 4.).contains(&(t - v)))
        });
        if attached {
            continue;
        }
        let drawn = extra
            .iter()
            .find(|e| e.0.is_some_and(|i| std::ptr::eq(&page.cells[i], *cap)))
            .map(|e| e.1);
        let Some(rect) = drawn.or_else(|| figures::locate(c, cap)) else {
            continue;
        };
        visible.retain(|r| {
            matches!(post::LABELS[r.label], Caption | Header | Footer)
                || post::coverage(r.rect, rect) < 0.5
        });
        visible.push(heron::Region {
            label: post::LABELS.iter().position(|&l| l == Picture).unwrap(),
            score: 1.,
            rect,
        });
    }
    // A detector can include the preceding table's note in a plot.
    // Split at its baseline, retaining the whole printed note.
    let mut notes = Vec::new();
    for r in visible
        .iter_mut()
        .filter(|r| post::LABELS[r.label] == Picture)
    {
        let [l, t, u, ..] = r.rect;
        if let Some(p) = page.cells.iter().find(|p| {
            (p.bbox[0] - l).abs() < 5.
                && (p.bbox[1] - t).abs() < 4.
                && super::captions::table_note(c, p)
        }) {
            let note = page
                .cells
                .iter()
                .filter(|v| {
                    (v.bbox[1] - p.bbox[1]).abs() < 1. && v.bbox[0] >= l - 5. && v.bbox[2] <= u + 5.
                })
                .fold(p.bbox, |a, v| figures::union(a, v.bbox));
            if note[3] + 1. < r.rect[3] {
                r.rect[1] = note[3] + 1.;
                notes.push(heron::Region {
                    label: post::LABELS.iter().position(|&l| l == Footnote).unwrap(),
                    score: 1.,
                    rect: note,
                })
            }
        }
    }
    visible.extend(notes);
    let drawn = extra.iter().map(|e| e.1).collect::<Vec<_>>();
    let mut clusters = post::process(page, &visible, &drawn);
    // Recover edge labels whose centres lie inside a detected picture
    // but whose estimated em boxes extend just beyond the crop.
    let mut absorbed = vec![false; clusters.len()];
    for i in 0..clusters.len() {
        let r = &clusters[i];
        if r.label != Text || r.cells.is_empty() || r.cells.len() > 3 {
            continue;
        }
        if let Some(j) = clusters.iter().position(|p| {
            if p.label != Picture {
                return false;
            }
            if post::coverage(r.rect, p.rect) > 0.4
                && r.cells
                    .iter()
                    .all(|&k| figures::inside(p.rect, page.cells[k].bbox))
            {
                return true;
            }
            // A cropped row of pin numbers or a credit can interrupt
            // adjacency to the caption. Only accept a narrow fringe
            // touching the image between the plot and its actual title.
            let [l, _, u, b] = p.rect;
            let [x, t, end, bot] = r.rect;
            x >= l - 6.
                && end <= u + 6.
                && bot > b
                && t <= b + 1.
                && bot - b < 9.
                && r.cells.iter().all(|&k| {
                    let s = page.cells[k].text.trim();
                    s.starts_with("Copyright ©")
                        || s.len() <= 4 && s.chars().all(char::is_alphanumeric)
                })
                && caps.iter().any(|q| {
                    let a = q.bbox;
                    (l..=u).contains(&((a[0] + a[2]) * 0.5))
                        && (0.0..q.size * 1.4).contains(&(a[1] - bot))
                })
        }) {
            clusters[j].rect = figures::union(clusters[j].rect, clusters[i].rect);
            absorbed[i] = true;
        }
    }
    let mut remove = absorbed.into_iter();
    clusters.retain(|_| !remove.next().unwrap());

    // The reduced detector sometimes classifies a short numbered
    // caption as ordinary prose, especially on sparse vector pages.
    for item in &mut clusters {
        if item.label == Caption
            && item.cells.first().is_some_and(|&i| {
                let t = &page.cells[i].text;
                t.split_whitespace()
                    .next()
                    .is_some_and(|s| matches!(s, "Figure" | "Table" | "Fig."))
                    && !super::captions::numbered(t)
            })
        {
            item.label = Text;
        }
        if matches!(item.label, Text | Section)
            && item
                .cells
                .first()
                .is_some_and(|&i| numbered_caption(&page.cells[i].text))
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
    let title = page_title(&mut clusters, page, base);
    // Remove running cells even when the model attaches a link to a
    // different text region. Furniture retains its original page box
    // and also excludes overlaid running text from diagram labels.
    let mut margins = Vec::new();
    for (i, cell) in page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, v)| running(v, page.height) && !v.text.trim().is_empty())
    {
        if !clusters
            .iter()
            .any(|r| matches!(r.label, Header | Footer) && r.cells.contains(&i))
        {
            margins.push((
                Block::Furniture(cell.bbox[1] < page.height / 2., cell.text.clone()),
                cell.bbox,
            ));
        }
    }
    clusters.retain_mut(|r| {
        if matches!(r.label, Header | Footer | Picture | Table | Index) || r.cells.is_empty() {
            return true;
        }
        r.cells.retain(|&i| !running(&page.cells[i], page.height));
        !r.cells.is_empty()
    });
    let furniture = clusters
        .iter()
        .filter(|r| matches!(r.label, Header | Footer))
        .map(|r| (Block::Furniture(r.label == Header, text(page, r)), r.rect))
        .chain(margins)
        .collect::<Vec<_>>();
    arrange(&mut clusters, page, &c.rules);
    if let Some(title) = title {
        clusters.insert(0, title);
    }
    let matched = captions(&clusters);
    let mut skip = vec![false; clusters.len()];
    for &i in matched.iter().flatten() {
        skip[i] = true
    }
    let (mut items, mut bounds): (Vec<_>, Vec<_>) = furniture.into_iter().unzip();
    for (i, r) in clusters.iter().enumerate() {
        if skip[i] {
            continue;
        }
        let mut viewport = r.rect;
        let mut blocks = vec![];
        if let Some(j) = matched[i] {
            blocks.push(Block::Caption(text(page, &clusters[j])))
        }
        match r.label {
            Picture => {
                let Some((crop, rect)) = crops.paint(d, r.rect) else {
                    continue;
                };
                viewport = rect;
                blocks.push(crop);
            }
            Table | Index => blocks.extend(table(c, r, base)),
            Code => {
                let cells = r.cells.iter().map(|&j| &page.cells[j]).collect::<Vec<_>>();
                blocks.push(Block::Code(
                    String::new(),
                    listing::text(&cells, page.width),
                ));
            }
            _ => {
                let t = text(page, r);
                if t.is_empty() {
                    continue;
                }
                blocks.push(match r.label {
                    Section if t.starts_with('*') && t.len() > 1 && !t.ends_with('*') => {
                        Block::Footnote(t)
                    }
                    Section
                        if t.eq_ignore_ascii_case("where")
                            && matches!(items.last(), Some(Block::Text(eq)) if eq.contains('=')) =>
                    {
                        Block::Text(t)
                    }
                    Section => Block::Heading(2, t),
                    Caption => Block::Caption(t),
                    Footnote => Block::Footnote(t),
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
                    blocks.push(Block::Footnote(body));
                }
                skip[i + 1 + offset] = true;
            }
        }
        let mut next_note = i + 1;
        for b in &blocks {
            bounds.push(if matches!(b, Block::Caption(_)) {
                matched[i].map_or(r.rect, |j| clusters[j].rect)
            } else if matches!(b, Block::Footnote(_))
                && matches!(r.label, Picture | Table)
                && next_note < clusters.len()
            {
                next_note += 1;
                clusters[next_note - 1].rect
            } else {
                viewport
            });
        }
        items.extend(blocks);
    }
    c.pics.retain(|(rect, _)| {
        !clusters
            .iter()
            .any(|p| p.label == Picture && figures::inside(p.rect, *rect))
    });
    crops.remaining(d, c);
    for (rect, b) in c.pics.drain(..) {
        bounds.push(rect);
        items.push(b);
    }
    c.page.bounds = bounds;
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

#[test]
fn compare_crops() -> anyhow::Result<()> {
    let Some(root) = std::env::var_os("DOCMILL_CORPUS") else {
        return Ok(());
    };
    let path = std::path::PathBuf::from(&root).join("docs/ti/tmp102/vA/tmp102.pdf");
    if !path.exists() {
        return Ok(());
    }
    let reference = std::path::Path::new(&root).join("../docling-raw/ti/tmp102/vA/tmp102.json");
    if !reference.is_file() {
        return Ok(());
    }
    let reference = crate::DoclingDocument(serde_json::from_slice(&std::fs::read(reference)?)?)
        .anchored(crate::ImageMode::Placeholder);
    let pdf = std::fs::read(path)?;
    let doc = crate::parse("pdf", &pdf)?;
    let (mut accepted, mut exact, mut total) = (0, 0, 0);
    let mut ordinals = HashMap::new();
    let mut elapsed = std::time::Duration::ZERO;

    let scale = 1024. / 792.;
    let mut matched = 0;
    for (page, rect, shape) in [
        (1, [315., 517., 555., 545.], (2, 3)),
        (3, [57., 200., 555., 311.], (7, 4)),
        (4, [57., 118., 555., 225.], (7, 3)),
        (4, [57., 322., 555., 374.], (3, 5)),
        (4, [57., 461., 555., 503.], (3, 6)),
        (4, [57., 535., 555., 647.], (6, 4)),
        (5, [57., 100., 555., 646.], (35, 8)),
        (6, [57., 100., 555., 329.], (15, 8)),
        (9, [57., 84., 555., 266.], (13, 3)),
        (17, [57., 84., 555., 125.], (3, 8)),
    ] {
        let img = crate::render_page(&pdf, page, scale)?;
        let t = std::time::Instant::now();
        let result = tableformer::recognize(&img, scale, rect);
        elapsed += t.elapsed();
        let pred = result.as_ref().map(|c| (c.ids.len(), c.ids[0].len()));
        eprintln!("{page} {shape:?} {pred:?} {:?}", t.elapsed());
        matched += usize::from(pred == Some(shape));
        let grid = result.and_then(|cells| match_cells(&doc.pages[page - 1], rect, cells));
        accepted += usize::from(grid.is_some());
        // Simple unescaped tables in this small local sample. Count rejected
        // predictions as missing, without giving the model geometric fallback.
        let index = ordinals.entry(page).or_insert(0usize);
        let page_text = reference
            .split(&format!("<!-- page: {page} -->"))
            .nth(1)
            .unwrap()
            .split("<!-- page:")
            .next()
            .unwrap();
        let table = page_text
            .split(
                "

",
            )
            .filter(|t| t.trim().starts_with('|'))
            .nth(*index)
            .unwrap();
        *index += 1;
        let rows = table.trim().lines().enumerate().filter(|(i, _)| *i != 1);
        for (i, (_, row)) in rows.enumerate() {
            for (j, value) in row.trim().trim_matches('|').split('|').enumerate() {
                if value.trim().is_empty() {
                    continue;
                }
                total += 1;
                if let Some(actual) = grid.as_ref().and_then(|g| g.get(i)).and_then(|r| r.get(j))
                    && words(actual) == words(value)
                {
                    exact += 1
                }
            }
        }
    }
    eprintln!(
        "exact grid dimensions {matched}/10, accepted {accepted}/10, value and position recall {exact}/{total}, model time {elapsed:?}"
    );
    Ok(())
}
