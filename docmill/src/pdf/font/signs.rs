//! Last resort for small, unencoded mathematical subsets. Match only simple
//! vector contours, in em units, independently of the font and glyph IDs.
//! A failed match leaves an explicit gap in the text and a page warning.
use super::*;
use skrifa::outline::{DrawSettings, pen::PathElement::*};

type Point = (f32, f32);

fn bounds(pts: &[Point]) -> [f32; 4] {
    pts.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |[l, b, r, t], &(x, y)| [l.min(x), b.min(y), r.max(x), t.max(y)],
    )
}

fn bar(pts: &[Point]) -> bool {
    if pts.len() != 4 {
        return false;
    }
    let [l, b, r, t] = bounds(pts);
    (0.38..1.06).contains(&(r - l))
        && (0.02..0.13).contains(&(t - b))
        && r - l > 4. * (t - b)
        && pts
            .iter()
            .all(|&(x, y)| (x == l || x == r) && (y == b || y == t))
}

fn cross(pts: &[Point]) -> bool {
    if !matches!(pts.len(), 8 | 12) {
        return false;
    }
    let [l, b, r, t] = bounds(pts);
    let (w, h) = (r - l, t - b);
    if !(0.38..1.1).contains(&w) || !(0.65..1.5).contains(&(w / h)) {
        return false;
    }
    let mut counts = [0; 5];
    for &(x, y) in pts {
        let (u, v) = ((x - l) / w - 0.5, (y - b) / h - 0.5);
        let inner = |x: f32| x.abs() < 0.17 && x.abs() > 0.008;
        counts[match (inner(u), inner(v)) {
            (true, true) => 4,
            (true, false) if v.abs() > 0.43 => usize::from(v > 0.),
            (false, true) if u.abs() > 0.43 => 2 + usize::from(u > 0.),
            _ => return false,
        }] += 1;
    }
    counts[..4] == [2; 4] && (pts.len() == 8 || counts[4] == 4)
}

fn wedge(pts: &[Point], contours: &[Vec<Point>]) -> Option<bool> {
    let [l, b, r, t] = bounds(pts);
    let (w, h) = (r - l, t - b);
    if !(6..=14).contains(&pts.len()) || !(0.4..1.).contains(&w) || !(0.8..1.45).contains(&(w / h))
    {
        return None;
    }
    for left in [true, false] {
        let mut corners = [0; 3];
        let mut slopes = [0; 2];
        let mut ok = true;
        for (&(x, y), &(x2, y2)) in contours
            .iter()
            .flat_map(|c| c.iter().zip(c.iter().cycle().skip(1)))
        {
            let (u, v) = (
                if left { (x - l) / w } else { (r - x) / w },
                (y - b) / h - 0.5,
            );
            if u < 0.2 && v.abs() < 0.16 {
                corners[2] += 1
            } else if u > 0.86 && v.abs() > 0.36 {
                corners[usize::from(v > 0.)] += 1
            } else {
                ok = false;
                break;
            }
            if (x2 - x).abs() > 0.6 * w && (y2 - y).abs() > 0.28 * h {
                slopes[usize::from(y + y2 > b + t)] += 1
            }
        }
        if ok && corners[..2] == [2, 2] && slopes == [2, 2] {
            return Some(left);
        }
    }
    None
}

fn identify(mut contours: Vec<Vec<Point>>, curves: usize) -> Option<char> {
    let low = contours
        .iter()
        .position(|p| bar(p) && bounds(p)[3] < 0.16)
        .map(|i| bounds(&contours.remove(i)));
    let pts = contours.concat();
    let [l, b, r, t] = bounds(&pts);
    if !(0.16..0.52).contains(&((b + t) / 2.)) || b < -0.16 || t > 0.88 {
        return None;
    }
    if let Some([a, _, d, y]) = low
        && (b < y || (a - l).abs() > 0.15 || (r - d).abs() > 0.15)
    {
        return None;
    }
    if curves == 0 {
        if low.is_none() && bar(&pts) {
            return Some('−');
        }
        if cross(&pts) {
            return Some(if low.is_some() { '±' } else { '+' });
        }
        if low.is_none() && ((r - l) - (t - b)).abs() < 0.09 {
            let diag = pts
                .iter()
                .map(|&(x, y)| {
                    (
                        (x + y) * std::f32::consts::FRAC_1_SQRT_2,
                        (y - x) * std::f32::consts::FRAC_1_SQRT_2,
                    )
                })
                .collect::<Vec<_>>();
            if cross(&diag) {
                return Some('×');
            }
        }
    }
    if curves <= 4
        && let Some(left) = wedge(&pts, &contours)
    {
        return Some(match (left, low.is_some()) {
            (true, false) => '<',
            (false, false) => '>',
            (true, true) => '≤',
            (false, true) => '≥',
        });
    }
    if low.is_none()
        && contours.len() == 1
        && (4..=12).contains(&curves)
        && (0.15..0.56).contains(&(r - l))
        && ((t - b) - (r - l)).abs() < 0.025
        && pts
            .iter()
            .all(|&(x, y)| ((2. * x - l - r).hypot(2. * y - b - t) - (r - l)).abs() < 0.025)
    {
        return Some('•');
    }
    None
}

fn sign(face: &FontRef<'_>, id: u32, scale: f32) -> Option<char> {
    let glyph = face.outline_glyphs().get(GlyphId::new(id))?;
    let mut path = Vec::new();
    glyph
        .draw(
            DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
            &mut path,
        )
        .ok()?;
    if path.len() > 26 {
        return None;
    }
    let mut curves = 0;
    let mut contours = Vec::new();
    for element in path {
        let (x, y) = match element {
            MoveTo { x, y } => {
                contours.push(Vec::new());
                (x, y)
            }
            LineTo { x, y } => (x, y),
            QuadTo { x, y, .. } | CurveTo { x, y, .. } => {
                curves += 1;
                (x, y)
            }
            Close => continue,
        };
        let c = contours.last_mut()?;
        let p = (x * scale, y * scale);
        if Some(&p) != c.first() {
            c.push(p)
        }
    }
    identify(contours, curves)
}

pub(super) fn supplement(face: &FontRef<'_>, inverse: &mut HashMap<u32, char>) {
    let metrics = face.metrics(Size::unscaled(), LocationRef::default());
    if !inverse.is_empty() || metrics.glyph_count > 1024 {
        return;
    }
    let scale = 1. / f32::from(metrics.units_per_em);
    for id in 1..metrics.glyph_count {
        if let Some(c) = sign(face, id, scale) {
            inverse.insert(id, c);
        }
    }
}
