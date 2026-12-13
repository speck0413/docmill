//! Orthogonal drawings, plotted traces and outlined lettering need not
//! contain a bitmap, a diagonal segment or even a searchable caption.
use super::*;

pub(in crate::pdf) type Regions = Vec<(Option<usize>, Rect)>;

#[derive(Clone, Copy, Debug)]
struct Band {
    rect: Rect,
    paths: usize,
}

fn bands(mut marks: Vec<Rect>, gap: f32) -> Vec<Band> {
    marks.sort_unstable_by(|a, b| a[1].total_cmp(&b[1]));
    let mut out = Vec::<Band>::new();
    for m in marks {
        if let Some(group) = out.last_mut()
            && m[1] <= group.rect[3] + gap
        {
            group.rect = union(group.rect, m);
            group.paths += 1;
        } else {
            out.push(Band { rect: m, paths: 1 })
        }
    }
    out
}

fn sheet(c: &Canvas) -> Option<Rect> {
    let (w, h) = (c.page.width, c.page.height);
    if w < h || c.diagonals.len() < 4 || c.marks.len() < 24 {
        return None;
    }
    let mut frame = None;
    let mut horizontal = false;
    let mut vertical = false;
    for &r in &c.rules {
        let [l, t, u, b] = r;
        // An outer drawing border usually has a second inset rule or a
        // title block. Ignore page-sized clipping and background fills.
        if l > 1. && u < w - 1. && t > 1. && b < h - 1. && (u - l > w * 0.82 || b - t > h * 0.82) {
            horizontal |= u - l > w * 0.82;
            vertical |= b - t > h * 0.82;
            frame = Some(frame.map_or(r, |p| union(p, r)));
        }
    }
    // A pair of running horizontal dividers around a landscape
    // parts list also spans the page, but has no side rail.
    if !horizontal || !vertical {
        return None;
    }
    let [l, t, r, b] = frame?;
    let prose = c
        .page
        .cells
        .iter()
        .filter(|p| p.text.chars().count() > 60)
        .take(4)
        .count();
    (r - l > w * 0.82 && b - t > h * 0.82 && prose < 4).then_some([l, t, r, b])
}

// On native drawings with outlined type, the page number can be the
// only decoded cell. Keep each substantial view, including any nested
// raster. Do not turn an unrelated logo into the only illustration.
fn outlined(c: &Canvas) -> Regions {
    let (w, h) = (c.page.width, c.page.height);
    let area = c
        .page
        .cells
        .iter()
        .filter(|p| !p.text.trim().is_empty())
        .take(6)
        .count();
    if area > 5
        || c.marks.len() < 250
        || c.pics
            .iter()
            .any(|(r, _)| r[2] - r[0] > w * 0.8 && r[3] - r[1] > h * 0.7)
    {
        return vec![];
    }
    let marks = c
        .marks
        .iter()
        .copied()
        .filter(|&[l, t, r, b]| r - l < w * 0.88 && b - t < h * 0.88 && t > 0. && b < h)
        .collect::<Vec<_>>();
    // Adjacent plates occasionally touch a large table. A continuous
    // frame with its own bottom is a stronger cut than a whitespace gap.
    let mut cuts = marks
        .iter()
        .filter_map(|&[l, t, r, b]| (r - l > w * 0.55 && b - t > h * 0.12).then_some(t))
        .collect::<Vec<_>>();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 4.);
    let mut out = Vec::new();
    for Band { rect, paths } in bands(marks, 5.) {
        let [l, t, r, b] = rect;
        if paths < 48 || b - t < 35. || r - l < 65. {
            continue;
        }
        let end = cuts.iter().copied().find(|&y| y > t + 55. && b - y > 65.);
        if let Some(y) = end {
            views(c, [l, t, r, y - 0.5], &mut out);
            views(c, [l, y, r, b], &mut out)
        } else {
            views(c, rect, &mut out)
        }
    }
    out
}

pub(in crate::pdf) fn find(c: &Canvas) -> Option<Regions> {
    if let Some(r) = sheet(c) {
        return Some(vec![(None, r)]);
    }
    let views = outlined(c);
    if !views.is_empty() {
        return Some(views);
    }
    plots::find(c)
        .or_else(|| titled(c))
        .or_else(|| inset_plates(c))
        .or_else(|| clusters::find(c))
}

fn swap([l, t, r, b]: Rect) -> Rect {
    [t, l, b, r]
}
fn views(c: &Canvas, rect: Rect, out: &mut Regions) {
    let [_, t, _, b] = rect;
    let marks = c
        .marks
        .iter()
        .copied()
        .chain(c.pics.iter().map(|p| p.0))
        .filter(|p| p[1] >= t - 0.6 && p[3] <= b + 0.6 && p[2] - p[0] < c.page.width * 0.88)
        .map(swap)
        .collect();
    let mut components = Vec::new();
    for band in bands(marks, 10.) {
        let [x, y, u, v] = swap(band.rect);
        if u - x >= 48. && v - y >= 32. {
            components.push((None, [x, y, u, v]));
        }
    }
    if components.len() > 1 {
        out.extend(components)
    } else {
        out.push((None, rect))
    }
}

// Split-caption illustrations often start after several wrapped lines
// of explanation. Measure ink below the final line, not the distance
// from the first word of the caption.
fn below(c: &Canvas, cap: &Cell) -> Option<Rect> {
    let [x, _, _, v] = cap.bbox;
    let marks = c
        .marks
        .iter()
        .copied()
        .filter(|[l, t, r, b]| {
            *t >= v
                && (r - l >= 2. || b - t >= 2.)
                && *t - v < 0.65 * c.page.height
                && r - l < c.page.width * 0.92
                && b - t < c.page.height * 0.65
        })
        .collect();
    for Band { rect, paths } in bands(marks, 5.) {
        let [l, t, r, b] = rect;
        if t - v > cap.size * 13. || t - v > 0.18 * c.page.height {
            break;
        }
        if paths < 8 || r - l < 46. || b - t < 16. || (l - x).abs() > cap.size * 2. {
            continue;
        }
        let (_, title) = layout::captions::title(&c.page, cap, t);
        if t - title[3] > cap.size * 3.5
            || c.page.cells.iter().any(|q| {
                inside(rect, q.bbox)
                    && (q.text.chars().count() > 70 || layout::captions::numbered(&q.text))
            })
        {
            continue;
        }
        let body = c
            .page
            .cells
            .iter()
            .filter(|q| inside(rect, q.bbox) && !q.text.trim().is_empty())
            .count();
        if body < 3 || paths > body * 20 {
            return Some(rect);
        }
    }
    None
}

fn titled(c: &Canvas) -> Option<Regions> {
    let caps = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, p)| caption(p))
        .take(17)
        .collect::<Vec<_>>();
    if caps.is_empty() || caps.len() > 16 {
        return None;
    }
    caps.into_iter()
        .map(|(i, cap)| {
            if !bare(&c.page, cap) || register(&c.page, cap) {
                return None;
            }
            Some((Some(i), below(c, cap)?))
        })
        .collect()
}

// A type of plate places a small left-aligned caption and a reference
// line just *inside* an outer frame. Use its sides to find the correct
// object, then crop to interior ink to leave the reference in the body.
fn inset(c: &Canvas, p: &Cell) -> Option<Rect> {
    let [x, y, u, v] = p.bbox;
    let mut frame = None;
    for &[l, t, r, b] in &c.rules {
        if b - t > 0.75
            || !(0.0..p.size * 1.1).contains(&(b - v))
            || !(0.0..p.size * 1.5).contains(&(x - l))
            || u > r
            || r - l < c.page.width * 0.18
        {
            continue;
        }
        let side = |a: f32| {
            c.rules
                .iter()
                .filter(|&&[i, top, j, z]| {
                    j - i < 1. && (a - i).abs() < 1. && (b - z).abs() < 1. && y - top > 45.
                })
                .map(|p| p[1])
                .max_by(f32::total_cmp)
        };
        if let (Some(a), Some(b)) = (side(l), side(r)) {
            let top = a.max(b);
            if c.rules.iter().any(|&[i, t, j, z]| {
                (i - l).abs() < 1. && (t - top).abs() < 1. && (j - r).abs() < 1. && z - t < 1.
            }) {
                frame = Some([l, top, r, y]);
                break;
            }
        }
    }
    let [l, t, r, _] = frame?;
    let mut items = c.marks.iter().copied().filter(|&[a, z, b, q]| {
        a > l + 1.
            && b < r - 1.
            && z > t + 1.
            && q < y
            && (b - a > 1. || q - z > 1.)
            && !underline(c, [a, z, b, q])
    });
    let start = items.next()?;
    let mut count = 1;
    let mut rect = items.fold(start, |a, b| {
        count += 1;
        union(a, b)
    });
    if count < 6 || rect[2] - rect[0] < 45. || rect[3] - rect[1] < 28. {
        return None;
    }
    let prose = prose(&c.page);
    for (k, cell) in c.page.cells.iter().enumerate() {
        let [a, z, b, q] = cell.bbox;
        if !prose[k]
            && a > l + 1.
            && b < r - 1.
            && z > t
            && q < y
            && cell.text.chars().count() <= 24
            && !cell.text.trim().is_empty()
        {
            rect = union(rect, cell.bbox)
        }
    }
    Some(rect)
}
fn inset_plates(c: &Canvas) -> Option<Regions> {
    let caps = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, p)| caption(p))
        .take(17)
        .collect::<Vec<_>>();
    if caps.is_empty() || caps.len() > 16 {
        return None;
    }
    caps.into_iter()
        .map(|(i, cap)| Some((Some(i), inset(c, cap)?)))
        .collect()
}

mod clusters;
