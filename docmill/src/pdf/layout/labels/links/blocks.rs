//! Box terminals and the text at the other end of each wire.
use super::*;

struct Body {
    rect: Rect,
    label: usize,
}

// Trace two vertical sides to their ends. Allow sloping connectors
// between them, e.g. the input side of a multiplexer is often longer.
fn boxes(parts: &[&Part], rect: Rect, rules: &[Rect], edges: &[Segment]) -> Vec<Body> {
    let mut rails = vec![];
    let mut bars = vec![];
    for &[x, y, u, v] in rules.iter().filter(|&&r| figures::inside(rect, r)) {
        if u - x < 0.6 && v - y > 9. {
            rails.push([x, y, v])
        }
        if v - y < 0.6 && u - x > 8. {
            bars.push([x, y, u, y])
        }
    }
    if rails.len() > 256 || bars.len() > 512 {
        return vec![];
    }
    for s in edges {
        let ([x, y], [u, v]) = if s.from[0] < s.to[0] {
            (s.from, s.to)
        } else {
            (s.to, s.from)
        };
        if u - x > 9. && (y - v).abs() > 1. && bars.len() < 768 {
            bars.push([x, y, u, v])
        }
    }
    let mut out = vec![];
    let near = |a: f32, b: f32| (a - b).abs() < 1.;
    for &[l, t, b] in &rails {
        for &[r, a, z] in &rails {
            if r - l < 9.
                || (t + b - a - z).abs() > 2.
                || (z - a) < (b - t) * 0.4
                || (z - a) > (b - t) * 2.5
            {
                continue;
            }
            let joins = |y: f32, v: f32| {
                bars.iter()
                    .any(|&[x, dy, u, dv]| near(l, x) && near(r, u) && near(y, dy) && near(v, dv))
            };
            if !joins(t, a) || !joins(b, z) {
                continue;
            }
            let bb = [l, t.min(a), r, b.max(z)];
            let mut names = parts.iter().enumerate().filter(|(_, p)| {
                let [x, y] = center(p);
                x > l
                    && x < r
                    && y > t.max(a)
                    && y < b.min(z)
                    && p.t.contains(char::is_alphabetic)
                    && !p.t.starts_with(char::is_numeric)
            });
            if let Some((i, _)) = names.next()
                && names.next().is_none()
            {
                out.push(Body { rect: bb, label: i });
                if out.len() > 96 {
                    return vec![];
                }
            }
        }
    }
    out
}

fn terminal(parts: &[&Part], block: &Body, head: Head, len: f32) -> Option<usize> {
    let k = head.axis;
    let j = 1 - k;
    let end = head.tip[k] - head.direction * len;
    let mut best = None;
    for (i, p) in parts.iter().enumerate() {
        if i == block.label || !p.t.contains(char::is_alphabetic) || p.t.len() > 32 {
            continue;
        }
        let mid = center(p);
        let d = (head.tip[k] - mid[k]) * head.direction;
        let offset = (head.tip[j] - mid[j]).abs();
        let gap = if head.direction > 0. {
            end - [p.end, p.bottom][k]
        } else {
            [p.x, p.top][k] - end
        };
        let gap_to_wire = ([p.x, p.top][j] - head.tip[j])
            .max(head.tip[j] - [p.end, p.bottom][j])
            .max(0.);
        let score = if d > 0. && d < len && gap_to_wire < 2.25 * p.size {
            (d - len * 0.5).abs() * 0.15 + gap_to_wire
        } else if gap >= -p.size * 0.3
            && gap < p.size * 2.6
            && offset < p.size * 0.8
            && pairs::signal(&p.t)
        {
            gap.max(0.) + offset * 3.
        } else {
            continue;
        };
        if best.is_none_or(|(_, v)| score < v) {
            best = Some((i, score))
        }
    }
    best.map(|(i, _)| i)
}

fn touches(block: &Body, h: Head) -> bool {
    let k = h.axis;
    let j = 1 - k;
    let side = block.rect[if h.direction > 0. { k } else { k + 2 }];
    (h.tip[k] - side).abs() < 1.4
        && h.tip[j] > block.rect[j] + 1.
        && h.tip[j] < block.rect[j + 2] - 1.
}

pub(super) fn find(
    parts: &[&Part],
    rect: Rect,
    rules: &[Rect],
    edges: &[Segment],
    heads: &[Head],
    out: &mut Vec<Association>,
) {
    if edges.len() > 5000 {
        return;
    }
    let bodies = boxes(parts, rect, rules, edges);
    let mut used = vec![false; parts.len()];
    for block in &bodies {
        used[block.label] = true
    }
    for block in &bodies {
        let mut accept = |h: Head, len: f32| {
            if let Some(i) = terminal(parts, block, h, len)
                && !used[i]
            {
                used[i] = true;
                out.push(Association::new("signal", [i, block.label]));
            }
        };
        for &h in heads.iter().filter(|&&h| touches(block, h)) {
            if let Some(len) = shaft(edges, h) {
                accept(h, len)
            }
        }
        // Bidirectional and analogue ports may be drawn without
        // arrowheads. Restrict to a bank of parallel external wires.
        for d in [-1., 1.] {
            let wires = edges
                .iter()
                .filter_map(|s| {
                    let from = s.from;
                    let to = s.to;
                    if (from[1] - to[1]).abs() > 0.45 || (from[0] - to[0]).abs() < 9. {
                        return None;
                    }
                    let tip = if (to[0] - from[0]) * d > 0. { to } else { from };
                    let h = Head {
                        tip,
                        direction: d,
                        axis: 0,
                        size: 0.,
                    };
                    touches(block, h).then_some((h, (from[0] - to[0]).abs()))
                })
                .collect::<Vec<_>>();
            if wires.len() >= 2 {
                for (h, len) in wires {
                    accept(h, len)
                }
            }
        }
    }
}
