//! Geometry shared by both layout engines. Resolve stacked expressions
//! before finding lines, so their small glyphs cannot start a false row.
use super::{Cell, figures::union};
use unicode_normalization::char::decompose_compatible;

pub(super) fn symbols(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut power = false;
    for c in t.chars() {
        if let Some(d) = "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().position(|v| v == c) {
            if !power && out.ends_with(|c: char| c.is_ascii_digit()) {
                out.push('^');
                power = true;
            }
            if power || out.ends_with('I') && d == 2 {
                out.push((b'0' + d as u8) as char);
                continue;
            }
        }
        power = false;
        if ('\u{1d400}'..='\u{1d7ff}').contains(&c) {
            decompose_compatible(c, |c| out.push(c));
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn fractions(cells: &mut [Cell], rules: &[[f32; 4]]) {
    // Look for a short fraction bar precisely spanning the wider
    // operand. Never infer division merely from two vertically stacked
    // values (a very common layout for dimensional tolerances).
    for i in 0..cells.len() {
        let (above, below) = cells.split_at_mut(i + 1);
        let a = &mut above[i];
        if a.text.trim().is_empty() || a.text.len() > 96 {
            continue;
        }
        let size = a.size;
        let [l, t, r, ..] = a.bbox;
        for b in below.iter_mut().take(8) {
            let [x, y, u, ..] = b.bbox;
            if !(0.82 * size..1.45 * size).contains(&(y - t))
                || (size - b.size).abs() > size * 0.08
                || (l + r - x - u).abs() > size * 0.32
                || b.text.trim().is_empty()
                || b.text.len() > 96
            {
                continue;
            }
            let left = l.min(x);
            let right = r.max(u);
            let bar = rules.iter().any(|&[x1, y1, x2, y2]| {
                (y2 - y1).abs() < 0.5
                    && (x1 - left).abs() < 0.45
                    && (x2 - right).abs() < 0.45
                    && y1 > t + 0.72 * size
                    && y1 < y + 0.16 * size
            });
            if bar {
                a.bbox = union(a.bbox, b.bbox);
                a.text = format!("{}/{}", a.text.trim(), b.text.trim());
                b.text.clear();
                break;
            }
        }
    }
}
