//! Infer direction from a pair of converging strokes, independently of
//! the order in which the path or the text was painted.
use super::*;
use ink::Segment;
type Point = [f32; 2];

#[derive(Clone, Copy, Debug)]
struct Head {
    tip: Point,
    axis: usize,
    direction: f32,
    size: f32,
}

fn heads(strokes: &[Segment]) -> Vec<Head> {
    // Open chevrons and closed, filled triangles share the same tip.
    // Match two similarly sized wings on opposite sides of the shaft.
    let mut wings = vec![];
    for s in strokes {
        let dx = (s.from[0] - s.to[0]).abs();
        let dy = (s.from[1] - s.to[1]).abs();
        if (1.6..=18.).contains(&dx.max(dy)) && (0.18..0.95).contains(&(dx.min(dy) / dx.max(dy))) {
            wings.push((s.from, s.to));
            wings.push((s.to, s.from));
        }
    }
    wings.sort_unstable_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.0[1].total_cmp(&b.0[1])));
    let mut out = Vec::<Head>::new();
    for (i, &(a, b)) in wings.iter().enumerate() {
        let k = usize::from((a[1] - b[1]).abs() > (a[0] - b[0]).abs());
        let j = 1 - k;
        for &(c, d) in wings[i + 1..].iter().take(24) {
            if c[0] - a[0] > 0.45 {
                break;
            }
            if (c[1] - a[1]).abs() > 0.45
                || (d[k] - b[k]).abs() > 0.65
                || (b[j] - a[j]) * (d[j] - a[j]) >= 0.
                || (b[j] + d[j] - a[j] * 2.).abs() > 0.65
            {
                continue;
            }
            if !out.iter().rev().take(4).any(|p| {
                p.axis == k
                    && p.direction == (a[k] - b[k]).signum()
                    && (p.tip[k] - a[k]).abs() < 0.5
                    && (p.tip[j] - a[j]).abs() < 0.5
            }) {
                out.push(Head {
                    tip: a,
                    axis: k,
                    direction: (a[k] - b[k]).signum(),
                    size: (a[k] - b[k]).abs(),
                });
            }
            break;
        }
    }
    out
}

fn center(p: &Part) -> Point {
    [(p.x + p.end) * 0.5, p.y]
}

fn shaft(strokes: &[Segment], h: Head) -> Option<f32> {
    let k = h.axis;
    let j = 1 - k;
    strokes
        .iter()
        .filter_map(|s| {
            if (s.from[j] - h.tip[j]).abs() > 0.85 || (s.to[j] - h.tip[j]).abs() > 0.85 {
                return None;
            }
            let a = (h.tip[k] - s.from[k]) * h.direction;
            let b = (h.tip[k] - s.to[k]) * h.direction;
            let start = a.min(b);
            (start >= -1. && start <= h.size + 1.5 && (a - b).abs() >= 3.).then_some(a.max(b))
        })
        .max_by(f32::total_cmp)
}

pub(super) fn connect(
    rows: &[Vec<Part>],
    rect: Rect,
    rules: &[Rect],
    strokes: &[Segment],
) -> Vec<Association> {
    let parts = rows.iter().flatten().collect::<Vec<_>>();
    if parts.is_empty() || parts.len() > 512 {
        return vec![];
    }
    let edges = strokes
        .iter()
        .copied()
        .filter(|s| {
            let [x, y] = s.from;
            let [u, v] = s.to;
            figures::inside(rect, [x, y, u, v])
        })
        .take(24_000)
        .collect::<Vec<_>>();
    let mut out = vec![];
    let arrows = heads(&edges);
    if arrows.len() <= 192 {
        intervals::find(&parts, &edges, &arrows, &mut out);
        blocks::find(&parts, rect, rules, &edges, &arrows, &mut out);
    }
    out
}

mod blocks;
mod intervals;
