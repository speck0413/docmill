use super::*;

// The drawn tip can stop short of the actual edge. Require a witness
// line crossing the shaft, then take its x coordinate as the endpoint.
fn witness(edges: &[Segment], tip: Head) -> Option<&Segment> {
    let [x, y] = tip.tip;
    edges
        .iter()
        .filter(|e| {
            let dx = (e.from[0] - x) * tip.direction;
            (e.from[0] - e.to[0]).abs() < 0.6
                && (-0.7..=tip.size * 0.9).contains(&dx)
                && e.from[1].min(e.to[1]) < y - 2.
                && e.from[1].max(e.to[1]) > y + 2.
        })
        .min_by(|a, b| (a.from[0] - x).abs().total_cmp(&(b.from[0] - x).abs()))
}

// Follow a dashed extension to a vertical transition. Find the label
// in the signal lane at the left of the trace, separately for each end.
fn lane(parts: &[&Part], edges: &[Segment], witness: &Segment, y: f32) -> Option<usize> {
    if witness.style.pattern == 0 {
        return None;
    }
    let [x, a] = witness.from;
    let b = witness.to[1];
    let far = if (a - y).abs() > (b - y).abs() { a } else { b };
    let edge = edges
        .iter()
        .filter(|e| {
            e.style.pattern == 0
                && (e.from[0] - x).abs() < 1.
                && (e.to[0] - x).abs() < 1.
                && (e.from[1] - e.to[1]).abs() > 5.
                && (e.from[1] - far).abs().min((e.to[1] - far).abs()) < 5.
        })
        .min_by(|a, b| {
            let gap = |s: &Segment| (s.from[1] - far).abs().min((s.to[1] - far).abs());
            gap(a).total_cmp(&gap(b))
        })?;
    let (top, bottom) = (edge.from[1].min(edge.to[1]), edge.from[1].max(edge.to[1]));
    let left = edges
        .iter()
        .filter(|e| {
            (e.from[1] - e.to[1]).abs() < 0.6
                && (e.from[1] - top).abs().min((e.from[1] - bottom).abs()) < 1.
                && (e.from[0] - e.to[0]).abs() > 6.
        })
        .map(|s| s.from[0].min(s.to[0]))
        .min_by(f32::total_cmp)?;
    parts
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.end < left + 1.
                && left - p.end < p.size * 12.
                && p.y >= top - p.size * 0.5
                && p.y <= bottom + p.size * 0.5
                && p.t.contains(char::is_alphabetic)
        })
        .max_by(|(_, a), (_, b)| a.end.total_cmp(&b.end))
        .map(|(i, _)| i)
}

pub(super) fn find(parts: &[&Part], edges: &[Segment], heads: &[Head], out: &mut Vec<Association>) {
    let mut used = vec![false; parts.len()];
    for &left in heads.iter().filter(|h| h.axis == 0 && h.direction < 0.) {
        let [x, y] = left.tip;
        let Some(right) = heads.iter().find(|h| {
            h.axis == 0 && h.direction > 0. && h.tip[0] - x > 13. && (h.tip[1] - y).abs() < 0.9
        }) else {
            continue;
        };
        let (Some(a), Some(b)) = (witness(edges, left), witness(edges, *right)) else {
            continue;
        };
        let (Some(lshaft), Some(rshaft)) = (shaft(edges, left), shaft(edges, *right)) else {
            continue;
        };
        let (x1, x2) = (a.from[0], b.from[0]);
        let mid = (x1 + x2) * 0.5;
        let dist = |p: &Part| {
            let dx = (center(p)[0] - mid).abs();
            dx.hypot((p.y - y) * 1.5)
        };
        let Some((i, _)) = parts
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                !used[*i]
                    && p.x >= x1 - 1.
                    && p.end <= x2 + 1.
                    && (center(p)[0] - mid).abs() < p.size.max((x2 - x1) * 0.21)
                    && (p.y - y).abs() < p.size * 1.9
                    // Split shafts leave a gap for the label. For a
                    // continuous rule expect a dimension with units,
                    // a printed tolerance or explicit timing extensions.
                    && (a.style.pattern!=0 && b.style.pattern!=0
                        || (p.y-y).abs()<p.size*0.65 && p.x>=x+lshaft-p.size*0.35 && p.end<=right.tip[0]-rshaft+p.size*0.35
                        || p.t.starts_with(char::is_numeric) && (p.t.contains('±') || p.t.ends_with(char::is_lowercase)))
            })
            .min_by(|(_, p), (_, q)| dist(p).total_cmp(&dist(q)))
        else {
            continue;
        };
        let mut link =
            if let (Some(l), Some(r)) = (lane(parts, edges, a, y), lane(parts, edges, b, y)) {
                Association::new("timing", [i, l, r])
            } else {
                Association::new("interval", [i])
            };
        used[i] = true;
        link.span = Some([x1.round() as i32, x2.round() as i32]);
        out.push(link)
    }
}
