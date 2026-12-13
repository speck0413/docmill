//! Small multiples in engineering reports. A shared grid is stronger
//! evidence than a single detector box enclosing several numbered plots.
use super::*;

fn frame(c: &Canvas, cap: &Cell) -> Option<Rect> {
    let [x, y, u, v] = cap.bbox;
    let mid = (x + u) / 2.;
    let w = c.page.width;
    // A short bottom-to-title gap allows for multiline captions and for
    // row mates whose captions have different numbers of lines.
    for &[l, b, r, z] in &c.rules {
        if z - b > 0.5
            || b < v - 1.
            || b - v > cap.size * 4.
            || r - l < w * 0.25
            || x < l - 1.
            || u > r + 1.
            || (mid - (l + r) / 2.).abs() > cap.size * 2.
        {
            continue;
        }
        let side = |a: f32| {
            c.rules.iter().find(|&&[x, t, u, z]| {
                (x - a).abs() < 1. && u - x < 0.5 && (z - b).abs() < 1. && y - t > 50.
            })
        };
        let (Some(left), Some(right)) = (side(l), side(r)) else {
            continue;
        };
        if (left[1] - right[1]).abs() < 1. {
            return Some([l, left[1], r, y - 1.]);
        }
    }
    None
}

pub(in crate::pdf) fn find(c: &Canvas) -> Option<Vec<(usize, Rect)>> {
    let caps: Vec<_> = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, p)| caption(p))
        .take(33)
        .collect();
    if !(2..=32).contains(&caps.len()) {
        return None;
    }
    let plots = caps
        .into_iter()
        .map(|(i, cap)| Some((i, frame(c, cap)?)))
        .collect::<Option<Vec<_>>>()?;
    // Require a physical divider between at least two neighbours. A
    // framed table followed by another figure cannot satisfy this.
    plots
        .iter()
        .any(|(_, a)| {
            plots
                .iter()
                .any(|(_, b)| (a[1] - b[1]).abs() < 1. && (a[2] - b[0]).abs() < 1.)
        })
        .then_some(plots)
}
