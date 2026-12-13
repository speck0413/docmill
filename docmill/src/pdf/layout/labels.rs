//! A label is a spatial unit. Keep separate copies at different locations
//! (in particular a bus full of zeroes), and join only adjacent glyphs.
use super::*;

type Rect = [f32; 4];

fn horizontally_joined(row: Vec<Part>) -> Vec<Part> {
    let mut result: Vec<Part> = Vec::new();
    for p in row {
        if let Some(a) = result.last_mut() {
            let gap = (p.x - a.end) / a.size;
            let legend = gap < 2.
                && a.t.trim().len() <= 5
                && p.t.len() > 24
                && p.t.split_whitespace().count() >= 4;
            let phrase = gap < 0.42
                && (p.t.len() > 2 || a.t.len() > 2)
                && (a.t.chars().any(char::is_lowercase)
                    || p.t.chars().any(char::is_lowercase)
                    || a.bold && p.bold);
            if gap >= -0.35 && (gap < 0.14 || a.script(&p) || legend || phrase) {
                a.add(&p);
                continue;
            }
        }
        result.push(p);
    }
    result
}

fn continuation(a: &Part, b: &Part) -> bool {
    let dy = (b.top - a.bottom) / a.size;
    if !(-0.2..0.55).contains(&dy) || (a.size - b.size).abs() > a.size * 0.12 {
        return false;
    }
    let centered = (a.x + a.end - b.x - b.end).abs() < a.size * 0.78;
    let aligned = (a.x - b.x).abs() < a.size * 0.32;
    if a.t.ends_with('_') && (aligned || (a.end - b.end).abs() < a.size * 0.3) {
        return true;
    }
    // Wrap annotations within their own column, but never join a stack of
    // numeric limits, independent tick labels, pins or bit names.
    (centered || aligned)
        && (a.t.chars().any(char::is_lowercase) || b.t.chars().any(char::is_lowercase))
        && !b.t.starts_with(|c: char| c.is_ascii_digit())
        && (a.t.len() > 1 && b.t.len() > 1)
        && !(a.t.contains('=') && b.t.contains('='))
        && !(a.t.len() > 25
            && a.t.split_whitespace().next().is_some_and(|s| s.len() <= 3)
            && b.t.len() > 25
            && b.t.split_whitespace().next().is_some_and(|s| s.len() <= 3))
}

pub(crate) fn figure_labels(page: &Page, rect: Rect) -> Vec<Vec<(String, Rect)>> {
    let furniture = page
        .blocks
        .iter()
        .zip(&page.bounds)
        .filter_map(|(b, &r)| matches!(b, Block::Furniture(..) | Block::Caption(_)).then_some(r))
        .collect::<Vec<_>>();
    let parts = page
        .cells
        .iter()
        .filter(|c| {
            !c.text.trim().is_empty()
                && figures::inside(rect, c.bbox)
                && !furniture.iter().any(|&b| figures::inside(b, c.bbox))
        })
        .map(Part::from)
        .collect();
    let mut rows: Vec<Vec<Part>> = Vec::new();
    for row in lines(parts) {
        let mut current = Vec::new();
        for mut p in horizontally_joined(row) {
            p.t = sanitize(&p.t);
            if p.t.is_empty() {
                continue;
            }
            if let Some(prev) = rows
                .iter_mut()
                .rev()
                .take(5)
                .flatten()
                .find(|a| continuation(a, &p))
            {
                if prev.t.ends_with('_') {
                    prev.t.push_str(&p.t)
                } else {
                    join(&mut prev.t, &p.t)
                }
                prev.x = prev.x.min(p.x);
                prev.end = prev.end.max(p.end);
                prev.bottom = p.bottom;
            } else {
                current.push(p);
            }
        }
        if !current.is_empty() {
            rows.push(current)
        }
    }
    rows.into_iter()
        .map(|row| {
            row.into_iter()
                .map(|p| (p.t, [p.x, p.top, p.end, p.bottom]))
                .collect()
        })
        .collect()
}
