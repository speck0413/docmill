//! Find a group of connected components in a horizontal band. Separate
//! routing and device outlines from table rails, annotations and shading.
use super::*;

/// A package has many small pads touching the same two or four edges.
fn pads(c: &Canvas, band: Rect) -> bool {
    let [l, t, r, b] = band;
    let mut counts = [0; 4];
    for &[x, y, u, v] in &c.marks {
        if !(1.5..=22.).contains(&(u - x))
            || !(1.5..=22.).contains(&(v - y))
            || !inside(band, [x, y, u, v])
        {
            continue;
        }
        for (i, gap) in [x - l, y - t, r - u, b - v].into_iter().enumerate() {
            if gap.abs() < 1. {
                counts[i] += 1
            }
        }
    }
    (counts[0] >= 3 && counts[2] >= 3) || (counts[1] >= 3 && counts[3] >= 3)
}

/// Identify junctions between a wire and a box. In an ordinary ruled
/// grid the across-lines run nearly the whole way between side rails.
fn network(c: &Canvas, rect: Rect) -> bool {
    let [l, _, r, _] = rect;
    let mut full = 0;
    let mut short = 0;
    let mut sides = 0;
    for &[x, t, u, b] in &c.rules {
        if !inside(rect, [x, t, u, b]) {
            continue;
        }
        if b - t < 1. && u - x > (r - l) * 0.72 {
            full += 1
        }
        if b - t < 1. && u - x > 5. && u - x < (r - l) * 0.45 {
            short += 1
        }
        if u - x < 1. && b - t >= 12. {
            sides += 1
        }
    }
    full < 3 && short >= 8 && sides >= 6
}

fn evidence(c: &Canvas, band: Band) -> bool {
    let rect = band.rect;
    let [l, t, r, b] = rect;
    if band.paths < 6 || r - l < 55. || b - t < 27. {
        return false;
    }
    let symbols = c
        .diagonals
        .iter()
        .filter(|&&p| inside(rect, p) && p[2] - p[0] > 1. && p[3] - p[1] > 1.)
        .take(4)
        .count();
    if symbols < 2 && !pads(c, rect) && !(band.paths >= 32 && network(c, rect)) {
        return false;
    }
    let mut labels = 0;
    let mut long = 0;
    let mut mono = 0;
    for cell in c
        .page
        .cells
        .iter()
        .filter(|p| !p.text.trim().is_empty() && inside(rect, p.bbox))
    {
        if caption(cell) || cell.text.chars().count() > 50 {
            return false;
        }
        labels += 1;
        long += usize::from(cell.text.chars().count() > 27);
        mono += usize::from(cell.font.to_ascii_lowercase().contains("mono"));
    }
    long < 3 && mono < 3 && (labels >= 2 || symbols >= 2)
}

/// Extend to the native labels. Leave headings, footnotes and numbered
/// captions available to page flow. Rotated signal names may be several
/// ems away from a lead. A unit may be just beyond the last tick mark.
fn labels(c: &Canvas, b: Rect, standalone: bool) -> Rect {
    let [l, t, r, v] = b;
    let mut rect = b;
    let prose = prose(&c.page);
    for (k, cell) in c.page.cells.iter().enumerate() {
        let [x, y, u, z] = cell.bbox;
        let vertical = upright_label(cell);
        if prose[k] && !inside(b, cell.bbox)
            || y < c.page.height * 0.075
            || y > c.page.height * 0.94
            || cell.text.trim().is_empty()
            || caption(cell)
            || cell.text.chars().count() > 35
            || cell.size > 13.
            || cell.size > 10.
                && cell.font.to_ascii_lowercase().contains("bold")
                && !inside(b, cell.bbox)
        {
            continue;
        }
        let reach = if standalone { 48. } else { cell.size.min(10.) };
        let dx = (x - r).max(l - u);
        let dy = (y - v).max(t - z);
        if (dx <= cell.size * 5. && dy <= reach
            || vertical && dy <= cell.size * 5. && dx < 0.
            || dy < 0. && dx < 90. && cell.size <= 10.)
            && (!standalone || !cell.text.starts_with("Figure "))
        {
            rect = union(rect, cell.bbox)
        }
    }
    // A stacked title over a pin map, one short line after another.
    for _ in 0..3 {
        let before = rect;
        for (k, cell) in c.page.cells.iter().enumerate() {
            let [x, y, u, z] = cell.bbox;
            if !prose[k]
                && !cell.text.trim().is_empty()
                && !caption(cell)
                && cell.text.chars().count() <= 35
                && cell.size <= 10.
                && x < rect[2]
                && u > rect[0]
                && (y - rect[3]).max(rect[1] - z) > 0.
                && (y - rect[3]).max(rect[1] - z) <= cell.size.min(10.)
            {
                rect = union(rect, cell.bbox)
            }
        }
        if rect == before {
            break;
        }
    }
    rect
}

// A dimension line may be separated from the associated waveform
// by a clear gap. Require shared x positions between the extension
// strokes and waveform transitions before joining the two bands.
fn annotated(c: &Canvas, marks: Vec<Rect>) -> Vec<Band> {
    let mut out = Vec::<Band>::new();
    for band in bands(marks, 7.) {
        if let Some(prev) = out.last_mut()
            && band.rect[1] - prev.rect[3] < 22.
            && band.paths >= 5
            && prev.paths >= 5
            && band.rect[2] - band.rect[0] > 90.
            && (band.rect[2] - prev.rect[2]).abs() < 3.
            && (band.rect[0] - prev.rect[0]).abs() < 30.
        {
            let vertical = |r: Rect| {
                c.rules
                    .iter()
                    .filter(move |p| p[2] - p[0] < 0.8 && p[3] - p[1] > 8. && inside(r, **p))
                    .map(|p| p[0])
                    .take(96)
                    .collect::<Vec<_>>()
            };
            let mut top = vertical(prev.rect);
            top.sort_by(f32::total_cmp);
            top.dedup_by(|a, b| (*a - *b).abs() < 1.);
            let below = vertical(band.rect);
            if top
                .iter()
                .filter(|x| below.iter().any(|u| (*u - **x).abs() < 1.))
                .count()
                >= 3
            {
                prev.rect = union(prev.rect, band.rect);
                prev.paths += band.paths;
                continue;
            }
        }
        out.push(band);
    }
    out
}

/// Cells that rule out a band as part of a drawing: running text,
/// captions and long notes.
fn layout_words(c: &Canvas) -> Vec<Rect> {
    let prose = prose(&c.page);
    c.page
        .cells
        .iter()
        .enumerate()
        .filter(|&(k, p)| prose[k] || caption(p) || p.text.chars().count() > 50)
        .map(|(_, p)| p.bbox)
        .collect()
}

/// Stacked rows of a timing diagram are drawn with square edges only and
/// separated by blank bands. Take in the aligned rows next to a drawing.
fn extend(all: &[Band], proven: &[bool], i: usize, words: &[Rect]) -> Rect {
    let mut rect = all[i].rect;
    let joins = |rect: Rect, b: &Band| {
        let [l, t, r, v] = b.rect;
        let overlap = r.min(rect[2]) - l.max(rect[0]);
        b.paths >= 3
            && (t - rect[3]).max(rect[1] - v) < 26.
            && overlap > 0.6 * (r - l).min(rect[2] - rect[0])
            && r - l < 1.3 * (rect[2] - rect[0])
            && !words.iter().any(|&w| inside(b.rect, w))
    };
    for b in all[i + 1..].iter().zip(&proven[i + 1..]) {
        if *b.1 || !joins(rect, b.0) {
            break;
        }
        rect = union(rect, b.0.rect);
    }
    for b in all[..i].iter().zip(&proven[..i]).rev() {
        if *b.1 || !joins(rect, b.0) {
            break;
        }
        rect = union(rect, b.0.rect);
    }
    rect
}

pub(super) fn find(c: &Canvas) -> Option<Regions> {
    let (w, h) = (c.page.width, c.page.height);
    if c.marks.len() < 6 || c.page.cells.len() > 5000 || c.marks.len() > 65000 {
        return None;
    }
    let caps = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, p)| caption(p))
        .take(2)
        .collect::<Vec<_>>();
    let mut prose = false;
    let lines = running(&c.page);
    for (k, p) in c.page.cells.iter().enumerate() {
        if p.bbox[1] < h * 0.08 || p.bbox[1] > h * 0.92 || caption(p) {
            continue;
        }
        if lines[k] || p.text.chars().count() > 28 || p.bbox[2] - p.bbox[0] > 160. || p.size >= 13.
        {
            prose = true;
            break;
        }
    }
    if caps.len() > 1 || caps.len() == 1 && (prose || register(&c.page, caps[0].1)) {
        return None;
    }
    let marks = c
        .marks
        .iter()
        .copied()
        .filter(|&[l, t, r, b]| {
            t > h * 0.085
                && b < h * 0.93
                && (r - l >= 2. || b - t >= 2.)
                && r - l < w * 0.87
                && b - t < h * 0.75
        })
        .collect();
    let mut regions = Vec::<Rect>::new();
    let all = annotated(c, marks);
    let proven = all.iter().map(|&b| evidence(c, b)).collect::<Vec<_>>();
    let words = layout_words(c);
    for i in 0..all.len() {
        if !proven[i] {
            continue;
        }
        let r = extend(&all, &proven, i, &words);
        if let Some(last) = regions.last_mut()
            && !prose
            && (last[0] - r[0]).abs() < 3.
            && (last[2] - r[2]).abs() < 3.
            && (last[3] - last[1] - (r[3] - r[1])).abs() < 3.
            && r[1] - last[3] < (r[3] - r[1]) * 1.6
            && !c
                .page
                .cells
                .iter()
                .any(|p| p.bbox[1] > last[3] && p.bbox[3] < r[1] && !p.text.trim().is_empty())
        {
            *last = union(*last, r);
        } else {
            regions.push(r);
        }
    }
    // Explicit panel titles or a dimension plate already give a
    // stronger boundary. Shaded cells, diagonal annotation marks and
    // dotted separators can also pass the ink test on ordinary grids.
    if regions.is_empty() || regions.len() > 10 || !drawings::find(c).is_empty() {
        return None;
    }
    let tables = layout::native_tables(c);
    regions.retain(|&r| {
        !tables.iter().any(|(_, block, grid)| {
            matches!(block, Block::Table(_)) && (inside(*grid, r) || inside(r, *grid))
        })
    });
    if regions.is_empty() || regions.len() > 1 && !caps.is_empty() {
        return None;
    }
    let standalone = !prose && regions.len() == 1;
    let mut result = Vec::new();
    for region in regions {
        let rect = labels(c, region, standalone);
        let cap = caps.first().map(|p| p.0);
        if let Some(i) = cap {
            let r = c.page.cells[i].bbox;
            if (r[1] - rect[3]).max(rect[1] - r[3]) > 95. {
                return None;
            }
        }
        let parts = columns(c, rect);
        if parts.len() > 1 {
            let owner = cap.and_then(|i| {
                let [x, _, u, _] = c.page.cells[i].bbox;
                parts
                    .iter()
                    .position(|p| (p[0]..=p[2]).contains(&((x + u) * 0.5)))
            });
            for (k, p) in parts.into_iter().enumerate() {
                result.push((cap.filter(|_| owner.is_none_or(|o| o == k)), p));
            }
        } else {
            result.push((cap, rect))
        }
    }
    Some(result)
}
