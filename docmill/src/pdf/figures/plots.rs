//! Repeated axes can define a small-multiple grid even when the plots
//! have no numbered title or are painted in an arbitrary order.
use super::*;

fn axis_boxes(c: &Canvas) -> Vec<Rect> {
    let w = c.page.width;
    let h = c.page.height;
    let mut hs = c
        .rules
        .iter()
        .copied()
        .filter(|[l, t, r, b]| b - t < 0.8 && r - l > 0.16 * w && r - l < 0.49 * w)
        .take(769)
        .collect::<Vec<_>>();
    if hs.len() < 8 || hs.len() > 768 {
        return vec![];
    }
    hs.sort_by(|a, b| a[1].total_cmp(&b[1]));
    hs.dedup_by(|a, b| (a[1] - b[1]).abs() < 0.5 && (a[0] - b[0]).abs() < 0.5);
    let vs = c
        .rules
        .iter()
        .copied()
        .filter(|[l, t, r, b]| r - l < 0.8 && b - t > h * 0.075 && b - t < h * 0.44)
        .take(769)
        .collect::<Vec<_>>();
    if vs.len() < 8 || vs.len() > 768 {
        return vec![];
    }
    let mut boxes = Vec::new();
    for (i, &[l, t, r, _]) in hs.iter().enumerate() {
        for &[x, top, _, b] in &vs {
            if (x - l).abs() > 1.5 || (t - top).abs() > 1.5 {
                continue;
            }
            let rect = [l, t, r, b];
            if boxes.iter().any(|&p| inside(p, rect) || inside(rect, p)) {
                continue;
            }
            if !vs
                .iter()
                .any(|v| (v[0] - r).abs() < 1.5 && (v[1] - t).abs() < 1.5 && (v[3] - b).abs() < 1.5)
                || !hs[i + 1..].iter().any(|a| {
                    (a[0] - l).abs() < 1.5 && (a[2] - r).abs() < 1.5 && (a[1] - b).abs() < 1.5
                })
                || !c
                    .diagonals
                    .iter()
                    .any(|&m| inside(rect, m) && m[2] - m[0] > 1. && m[3] - m[1] > 1.)
            {
                continue;
            }
            boxes.push(rect);
            break;
        }
    }
    boxes
}

pub(super) fn find(c: &Canvas) -> Option<vectors::Regions> {
    if c.diagonals.len() < 4 || c.page.cells.iter().any(caption) {
        return None;
    }
    let boxes = axis_boxes(c);
    if !(4..=32).contains(&boxes.len()) {
        return None;
    }
    let mut out = Vec::new();
    for &[l, t, r, b] in &boxes {
        let paired = boxes.iter().any(|&[x, y, u, v]| {
            (t - y).abs() < 3. && (b - v).abs() < 3. && (l - u).max(x - r) > 1.
        });
        let aligned = boxes.iter().any(|&[x, y, u, v]| {
            (l - x).abs() < 3. && (r - u).abs() < 3. && (t - v).max(y - b) > 1.
        });
        if !paired || !aligned {
            return None;
        }
        let margin = ((r - l) * 0.16).clamp(18., 37.);
        let clip = [
            l - margin,
            t - margin * 0.68,
            r + margin * 0.56,
            b + margin * 0.86,
        ];
        let mut rect = [l, t, r, b];
        for cell in c
            .page
            .cells
            .iter()
            .filter(|q| inside(clip, q.bbox) && !q.text.trim().is_empty())
        {
            if cell.text.chars().count() > 56 {
                return None;
            }
            rect = union(rect, cell.bbox);
        }
        out.push((None, rect));
    }
    out.sort_by_key(|(_, r)| ((r[1] / 28.).round() as i32, r[0] as i32));
    Some(out)
}

fn tick(s: &str) -> bool {
    let s = s.trim();
    s.chars().count() <= 8
        && s.chars().any(|c| c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_digit() || ".,+-−–% kMGmµunp".contains(c))
}

/// Text that opens with a word and a figure number, in any language.
fn numbered(s: &str) -> bool {
    let mut words = s.split_whitespace();
    let (Some(a), Some(b)) = (words.next(), words.next()) else {
        return false;
    };
    a.chars().count() <= 8
        && !a.starts_with(|c: char| c.is_ascii_digit())
        && b.starts_with(|c: char| c.is_ascii_digit())
        && (b.ends_with('.') || b.ends_with(':'))
}

/// Plot axes: a box whose top and bottom rules share both ends, closed by
/// a rail on one side, with a row of evenly spaced tick values under it and
/// either a column of them beside it or several grid lines inside. Also
/// returns every such ruled box, since a chart can sit inside one.
fn axes(c: &Canvas) -> (Vec<Rect>, Vec<Rect>) {
    let hs = c
        .rules
        .iter()
        .filter(|[l, t, r, b]| b - t < 1.5 && r - l >= 40.)
        .collect::<Vec<_>>();
    let vs = c
        .rules
        .iter()
        .filter(|[l, t, r, b]| r - l < 1.5 && b - t >= 20.)
        .collect::<Vec<_>>();
    let mut groups: Vec<(f32, f32, Vec<f32>)> = Vec::new();
    for &&[l, t, r, b] in &hs {
        let y = (t + b) * 0.5;
        match groups
            .iter_mut()
            .find(|g| (g.0 - l).abs() < 2. && (g.1 - r).abs() < 2.)
        {
            Some(g) => g.2.push(y),
            None => groups.push((l, r, vec![y])),
        }
    }
    let ticks = c
        .page
        .cells
        .iter()
        .filter(|p| tick(&p.text))
        .map(|p| p.bbox)
        .collect::<Vec<_>>();
    // Rules sharing both ends can belong to plots stacked in a column:
    // only a side rail joins two of them into one box.
    let rail = |x: f32, top: f32, bottom: f32| {
        vs.iter()
            .any(|v| (v[0] - x).abs() < 2. && v[1] <= top + 2. && v[3] >= bottom - 2.)
    };
    let mut boxes = Vec::new();
    for (l, r, mut ys) in groups {
        ys.sort_by(f32::total_cmp);
        let mut run = vec![ys[0]];
        for &y in &ys[1..] {
            let last = run[run.len() - 1];
            if !rail(l, last, y) && !rail(r, last, y) {
                boxes.push((l, r, std::mem::take(&mut run)));
            }
            run.push(y);
        }
        boxes.push((l, r, run));
    }
    let mut out: Vec<Rect> = Vec::new();
    let mut closed = Vec::new();
    for (l, r, ys) in boxes {
        let (top, bottom) = (ys[0], ys[ys.len() - 1]);
        if ys.len() < 2 || bottom - top < 40. || r - l < 60. || r - l > c.page.width * 0.9 {
            continue;
        }
        closed.push([l, top, r, bottom]);
        let count = |f: &dyn Fn(&Rect) -> bool| ticks.iter().filter(|b| f(b)).count();
        // Tick labels under the axis share one row and spread across it.
        let below = ticks
            .iter()
            .filter(|b| {
                (l - 10.0..=r + 10.).contains(&((b[0] + b[2]) * 0.5))
                    && (bottom - 3.0..=bottom + 25.).contains(&b[1])
            })
            .collect::<Vec<_>>();
        let row = below
            .iter()
            .map(|a| {
                let mut xs = below
                    .iter()
                    .filter(|b| (b[1] - a[1]).abs() < 3.)
                    .map(|b| (b[0] + b[2]) * 0.5)
                    .collect::<Vec<_>>();
                xs.sort_by(f32::total_cmp);
                xs.dedup_by(|a, b| (*a - *b).abs() < 1.);
                if xs.len() < 3 || xs[xs.len() - 1] - xs[0] < 0.5 * (r - l) {
                    return vec![];
                }
                // Ticks are evenly spaced, though a label can be left out.
                let mut steps = xs.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
                steps.sort_by(f32::total_cmp);
                let unit = steps[0];
                let even = steps.iter().all(|d| {
                    let k = (d / unit).round();
                    (d / unit - k).abs() < 0.2 * k
                });
                if even { xs } else { vec![] }
            })
            .max_by_key(Vec::len)
            .unwrap_or_default();
        let under = row.len();
        let side = |x: f32, left: bool| {
            count(&|b| {
                let edge = if left { b[2] - x } else { x - b[0] };
                (-35.0..=3.).contains(&edge)
                    && (top - 5.0..=bottom + 5.).contains(&((b[1] + b[3]) * 0.5))
            })
        };
        // A table fills its rules with text; a plot keeps most of its box
        // for traces and labels only a few points.
        let frame = [l, top, r, bottom];
        let (within, inked) = c
            .page
            .cells
            .iter()
            .filter(|p| !p.text.trim().is_empty() && inside(frame, p.bbox))
            .fold((0, 0.), |(n, a), p| {
                let [x, y, u, v] = p.bbox;
                (n + 1, a + (u - x) * (v - y))
            });
        // Values of a table also stand in columns above the last row.
        let columns = row
            .iter()
            .filter(|&&x| {
                c.page.cells.iter().any(|p| {
                    !p.text.trim().is_empty()
                        && inside(frame, p.bbox)
                        && ((p.bbox[0] + p.bbox[2]) * 0.5 - x).abs() < 2.
                })
            })
            .count();
        let sparse = inked < 0.1 * (r - l) * (bottom - top) && columns * 2 <= under;
        // Without tick values, as on an oscilloscope capture, the axis
        // titles still name both axes: one centred under the box and one
        // set sideways beside it, around traces rather than text.
        let mid = (l + r) * 0.5;
        let titled = c.page.cells.iter().any(|p| {
            let b = p.bbox;
            !tick(&p.text)
                && (bottom..=bottom + 25.).contains(&b[1])
                && ((b[0] + b[2]) * 0.5 - mid).abs() < 0.15 * (r - l)
        }) && c.page.cells.iter().any(|p| {
            let b = p.bbox;
            b[3] - b[1] > 2. * (b[2] - b[0])
                && (l - 35.0..=l).contains(&b[2])
                && ((b[1] + b[3]) * 0.5 - (top + bottom) * 0.5).abs() < 0.25 * (bottom - top)
        });
        let traces = c.marks.iter().filter(|m| inside(frame, **m)).count();
        if sparse
            && (under >= 3 && (side(l, true) >= 3 || side(r, false) >= 3 || ys.len() >= 4)
                || titled && traces >= 20 && within <= 8)
        {
            out.push([l, top, r, bottom]);
        }
    }
    // A page layout grid can pass as well when it frames the plots; keep
    // the innermost axes.
    let all = out.clone();
    let mut kept = Vec::new();
    for (i, &o) in all.iter().enumerate() {
        let outer = all.iter().enumerate().any(|(k, &p)| {
            k != i && inside(o, p) && (size(p) < size(o) || size(p) == size(o) && k < i)
        });
        if !outer {
            kept.push(o);
        }
    }
    (kept, closed)
}

/// Each plot with its tick labels, axis titles and conditions: short text
/// next to the axes, up to the figure title or the neighbouring plot.
pub(in crate::pdf) fn panels(c: &Canvas) -> Vec<Rect> {
    let (frames, closed) = axes(c);
    let mut out = Vec::new();
    for (i, &frame) in frames.iter().enumerate() {
        let mut rect = frame;
        loop {
            let clip = [
                frame[0] - 48.,
                frame[1] - 16.,
                frame[2] + 40.,
                frame[3] + 44.,
            ];
            let mut grown = rect;
            for p in &c.page.cells {
                let b = p.bbox;
                let text = p.text.trim();
                if text.is_empty()
                    || inside(grown, b)
                    || !inside(clip, b)
                    || !overlaps(
                        [
                            grown[0] - 12.,
                            grown[1] - 12.,
                            grown[2] + 12.,
                            grown[3] + 12.,
                        ],
                        b,
                    )
                    || text.chars().count() > 40
                    || numbered(text)
                    || caption(p)
                    || !spans(clip, line(c, b))
                    || frames.iter().any(|&f| gap(f, b) < gap(frame, b))
                {
                    continue;
                }
                let next = union(grown, b);
                if frames
                    .iter()
                    .enumerate()
                    .any(|(k, &f)| k != i && overlaps(next, f))
                {
                    continue;
                }
                grown = next;
            }
            if grown == rect {
                break;
            }
            rect = grown;
        }
        // A chart can sit in its own box, with its title inside.
        if let Some(e) = closed
            .iter()
            .copied()
            .filter(|&e| {
                holds(e, frame)
                    && share(rect, e) > 0.9
                    && size(e) < 2. * size(rect)
                    && frames.iter().all(|&f| f == frame || !overlaps(e, f))
            })
            .min_by(|a, b| size(*a).total_cmp(&size(*b)))
        {
            rect = union(rect, e);
        }
        out.push(rect);
    }
    out
}
/// The run of text on the same baseline that a cell belongs to.
fn line(c: &Canvas, mut span: Rect) -> Rect {
    let [_, top, _, bottom] = span;
    let height = bottom - top;
    loop {
        let next = c
            .page
            .cells
            .iter()
            .map(|q| q.bbox)
            .filter(|q| {
                // Sub- and superscripts overlap most of the shorter run.
                q[3].min(bottom) - q[1].max(top) > 0.5 * height.min(q[3] - q[1])
                    && q[0] < span[2] + 0.8 * height
                    && span[0] - 0.8 * height < q[2]
            })
            .fold(span, union);
        if next == span {
            return span;
        }
        span = next;
    }
}
/// Whether the run of text `b` stays within the columns of `a`.
fn spans(a: Rect, b: Rect) -> bool {
    a[0] <= b[0] && b[2] <= a[2]
}
fn holds(a: Rect, b: Rect) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && b[2] <= a[2] && b[3] <= a[3]
}
fn size(a: Rect) -> f32 {
    (a[2] - a[0]) * (a[3] - a[1])
}
fn gap(a: Rect, b: Rect) -> f32 {
    let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.);
    let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.);
    dx.hypot(dy)
}
fn overlaps(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}
/// The fraction of `a` that lies inside `b`.
pub(super) fn share(a: Rect, b: Rect) -> f32 {
    let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.);
    let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.);
    w * h / ((a[2] - a[0]) * (a[3] - a[1])).max(1e-3)
}
