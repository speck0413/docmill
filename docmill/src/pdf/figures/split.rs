//! Cut one picture that holds several captioned drawings.
use super::*;

/// One image can hold two drawings, each with its numbered caption set
/// as text under its half, or under each of its rows. Cut the image
/// between them, along blank pixel columns where there are any, and
/// give each caption its part. Returns the caption, the part and the
/// image it was cut from.
pub(super) fn shared(c: &Canvas, d: &mut Document, crops: &mut Crops) -> Vec<(usize, Rect, Rect)> {
    let mut out = vec![];
    for &(image, _) in &c.pics {
        // Resampling can shade the outermost pixels of an image.
        let r = [
            image[0] + 1.5,
            image[1] + 1.5,
            image[2] - 1.5,
            image[3] - 1.5,
        ];
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        if w < 100. || h < 60. {
            continue;
        }
        let mut caps = c
            .page
            .cells
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                let mid = (p.bbox[0] + p.bbox[2]) * 0.5;
                caption(p)
                    && mid > r[0]
                    && mid < r[2]
                    && p.bbox[1] >= r[1] + h * 0.2
                    && p.bbox[1] <= r[3] + 24.
                    && p.bbox[2] - p.bbox[0] < w * 0.75
            })
            .map(|(k, p)| (k, p.bbox))
            .collect::<Vec<_>>();
        if caps.len() < 2 {
            continue;
        }
        caps.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
        let mut rows: Vec<Vec<(usize, Rect)>> = vec![];
        for cap in caps {
            match rows.last_mut() {
                Some(row) if (cap.1[1] - row[0].1[1]).abs() < 20. => row.push(cap),
                _ => rows.push(vec![cap]),
            }
        }
        let mut top = r[1];
        let mut parts = vec![];
        for row in &mut rows {
            row.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
            if row.windows(2).any(|p| p[1].1[0] < p[0].1[2]) {
                parts.clear();
                break;
            }
            let bottom = row.iter().map(|p| p.1[1]).fold(r[3], f32::min);
            let band = [r[0], top, r[2], bottom];
            let blank = crops.blank(d, band, true).unwrap_or_default();
            let mut left = r[0];
            for (k, &(i, cap)) in row.iter().enumerate() {
                let right = match row.get(k + 1) {
                    None => r[2],
                    Some(next) => {
                        // The blank column nearest the middle between the
                        // two captions.
                        let (a, b) = ((cap[0] + cap[2]) * 0.5, (next.1[0] + next.1[2]) * 0.5);
                        let mid = (a + b) * 0.5;
                        (0..blank.len())
                            .filter(|&x| blank[x])
                            .map(|x| r[0] + x as f32 + 0.5)
                            .filter(|&x| x > a && x < b)
                            .min_by(|x, y| (x - mid).abs().total_cmp(&(y - mid).abs()))
                            .unwrap_or(mid)
                    }
                };
                parts.push((i, [left, top, right, bottom]));
                left = right;
            }
            top = row.iter().map(|p| p.1[3]).fold(top, f32::max).min(r[3]);
        }
        if parts.is_empty() {
            continue;
        }
        for (i, part) in parts {
            if let Some(part) = trim(d, crops, part)
                && part[2] - part[0] >= 20.
                && part[3] - part[1] >= 20.
            {
                out.push((i, part, image));
            }
        }
    }
    out
}

/// Shrink a part of the page to its inked pixels.
fn trim(d: &mut Document, crops: &mut Crops, r: Rect) -> Option<Rect> {
    let cols = crops.blank(d, r, true)?;
    let rows = crops.blank(d, r, false)?;
    let first = |v: &[bool]| v.iter().position(|&b| !b);
    let last = |v: &[bool]| v.iter().rposition(|&b| !b);
    Some([
        r[0] + first(&cols)? as f32,
        r[1] + first(&rows)? as f32,
        r[0] + last(&cols)? as f32 + 1.,
        r[1] + last(&rows)? as f32 + 1.,
    ])
}

/// A label and a figure number, whatever follows: "Figure 5", "FIG.5",
/// "图5". Only trusted where it sits right under a drawing.
fn figure_label(text: &str) -> bool {
    let text = text.trim();
    let rest = if text
        .get(..6)
        .is_some_and(|h| h.eq_ignore_ascii_case("figure"))
    {
        &text[6..]
    } else if text.get(..3).is_some_and(|h| h.eq_ignore_ascii_case("fig")) {
        let v = &text[3..];
        v.strip_prefix('.').unwrap_or(v)
    } else if let Some(v) = text.strip_prefix('图') {
        v
    } else {
        return false;
    };
    rest.trim_start().starts_with(|c: char| c.is_ascii_digit())
}

/// Parts of a region that hold several drawings, each over its own
/// figure label: under it, or set between two stacked drawings. Each part
/// is bounded by the blank gutter between neighbours and shrunk to its ink.
pub(super) fn by_captions(c: &Canvas, r: Rect) -> Vec<(usize, Rect)> {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let mut labels = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            let mid = (p.bbox[0] + p.bbox[2]) * 0.5;
            figure_label(&p.text)
                && mid > r[0]
                && mid < r[2]
                && p.bbox[1] >= r[1] + h * 0.15
                && p.bbox[1] <= r[3] + 30.
                && p.bbox[2] - p.bbox[0] < w * 0.75
        })
        .map(|(k, p)| (k, p.bbox))
        .collect::<Vec<_>>();
    if labels.len() < 2 {
        return vec![];
    }
    labels.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
    let mut rows: Vec<Vec<(usize, Rect)>> = vec![];
    for label in labels {
        match rows.last_mut() {
            Some(row) if (label.1[1] - row[0].1[1]).abs() < 20. => row.push(label),
            _ => rows.push(vec![label]),
        }
    }
    let items = c
        .marks
        .iter()
        .copied()
        .chain(c.pics.iter().map(|p| p.0))
        .chain(
            c.page
                .cells
                .iter()
                .filter(|p| !p.text.trim().is_empty() && !figure_label(&p.text))
                .map(|p| p.bbox),
        )
        .filter(|&p| inside(r, p) && p[2] - p[0] < w * 0.9)
        .collect::<Vec<_>>();
    let mut out = vec![];
    let mut top = r[1];
    for row in &mut rows {
        row.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        let bottom = row.iter().map(|p| p.1[1]).fold(r[3], f32::min);
        let mut band = items
            .iter()
            .copied()
            .filter(|p| p[1] >= top - 1. && p[3] <= bottom + 1.)
            .collect::<Vec<_>>();
        band.sort_by(|a, b| a[0].total_cmp(&b[0]));
        // Blank gutters across the whole band, from left to right.
        let mut gaps = vec![];
        let mut reach = f32::MIN;
        for p in &band {
            if reach > f32::MIN && p[0] > reach {
                gaps.push((reach, p[0]));
            }
            reach = reach.max(p[2]);
        }
        let mut cuts = vec![r[0]];
        for pair in row.windows(2) {
            let (a, b) = (
                (pair[0].1[0] + pair[0].1[2]) * 0.5,
                (pair[1].1[0] + pair[1].1[2]) * 0.5,
            );
            let Some(&(x, u)) = gaps
                .iter()
                .filter(|g| g.0 > a && g.1 < b)
                .max_by(|p, q| (p.1 - p.0).total_cmp(&(q.1 - q.0)))
            else {
                return vec![];
            };
            cuts.push((x + u) * 0.5);
        }
        cuts.push(r[2]);
        for (k, &(i, _)) in row.iter().enumerate() {
            let part = band
                .iter()
                .copied()
                .filter(|p| p[0] >= cuts[k] && p[2] <= cuts[k + 1])
                .reduce(union);
            let Some(part) = part else {
                return vec![];
            };
            if part[2] - part[0] < 30. || part[3] - part[1] < 20. {
                return vec![];
            }
            out.push((i, part));
        }
        top = row.iter().map(|p| p.1[3]).fold(top, f32::max);
    }
    out
}
