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
