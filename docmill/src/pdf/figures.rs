//! Match numbered captions to painted frames or the band of graphics above them.
use super::*;
type Rect = [f32; 4];
pub(super) fn inside([l, t, r, b]: Rect, [x, y, u, v]: Rect) -> bool {
    (l..=r).contains(&((x + u) * 0.5)) && (t..=b).contains(&((y + v) * 0.5))
}
pub(super) fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}
fn caption(c: &Cell) -> bool {
    ["Figure ", "Fig. "].iter().any(|s| {
        c.text.trim().strip_prefix(s).is_some_and(|v| {
            v.starts_with(char::is_numeric)
                && v.split_whitespace()
                    .next()
                    .is_some_and(|n| n.ends_with('.') || n.ends_with(':'))
        })
    })
}
fn locate(c: &Canvas, cap: &Cell) -> Option<Rect> {
    let [x, y, u, v] = cap.bbox;
    // Separate neighbouring plots before computing vertical connectivity.
    let mid = c.page.width / 2.;
    let paired =
        c.page.cells.iter().any(|o| {
            caption(o) && (o.bbox[1] - y).abs() < 20. && (o.bbox[0] - x).abs() > mid * 0.55
        });
    if !paired {
        // A stroke around the illustration is often encoded as three sides plus closepath.
        for pair in c.rules.windows(2) {
            let [l, t, r, _] = pair[0];
            let [a, h, _, b] = pair[1];
            if (l - x).abs() < 3.
                && t > v
                && t < v + 60.
                && r - l > 55.
                && (a - r).abs() < 1.
                && (h - t).abs() < 1.
                && b - t > 16.
            {
                return Some([l, t, r, b]);
            }
        }
        for [l, t, r, b] in c
            .marks
            .iter()
            .copied()
            .chain(c.rules.windows(3).filter_map(|w| {
                let a = w[0];
                let b = w[1];
                let z = w[2];
                ((a[0] - z[0]).abs() < 1.
                    && (a[2] - z[2]).abs() < 1.
                    && (a[1] - b[3]).abs() < 1.
                    && (z[1] - b[1]).abs() < 1.
                    && (a[2] - b[0]).abs() < 1.)
                    .then(|| union(a, z))
            }))
        {
            if (l - x).abs() < 2. && t >= v && t - v < 32. && r - l > 55. && b - t > 45. {
                return Some([l, t, r, b]);
            }
        }
    }
    if cap.text.split_whitespace().count() == 2 {
        return c
            .pics
            .iter()
            .map(|p| p.0)
            .find(|p| p[1] > v && p[1] < v + 65. && p[2] - p[0] > 40.);
    }
    let (left, right) = if !paired {
        (0., c.page.width)
    } else if x + u < 2. * mid {
        (0., mid)
    } else {
        (mid, c.page.width)
    };
    let floor = c
        .page
        .cells
        .iter()
        .filter(|p| {
            p.bbox[3] < y - 5.
                && (caption(p) || p.size > cap.size + 2. || p.text.len() > 75)
                && p.bbox[2] > left
                && p.bbox[0] < right
        })
        .map(|p| p.bbox[3])
        .fold(0., f32::max);
    let mut marks: Vec<_> = c
        .marks
        .iter()
        .copied()
        .chain(c.pics.iter().map(|p| p.0))
        .filter(|r| {
            r[0] >= left - 1.
                && r[2] <= right + 1.
                && r[1] >= floor - 1.
                && r[3] <= y + 1.
                && r[2] - r[0] < c.page.width * 0.94
        })
        .collect();
    marks.sort_by(|a, b| b[3].total_cmp(&a[3]));
    let mut area = *marks.first()?;
    if y - area[3] > 65. {
        return None;
    }
    for r in marks {
        if area[1] - r[3] > 20. {
            break;
        }
        area = union(area, r);
    }
    if area[3] - area[1] < 20. || area[2] - area[0] < 35. || area[2] < x || area[0] > u {
        return None;
    }
    // A caption above a register diagram can immediately follow another
    // register table. Preserve the shaded grid when it has no plotted ink.
    if !paired
        && !c.diagonals.iter().any(|&p| inside(area, p))
        && !c.pics.iter().any(|p| inside(area, p.0))
        && c.marks
            .iter()
            .filter(|&&p| inside(area, p) && p[2] - p[0] > 10. && p[3] - p[1] > 4.)
            .count()
            >= 6
    {
        return None;
    }
    for p in &c.page.cells {
        let [l, t, r, b] = p.bbox;
        if l >= left
            && r <= right
            && t >= floor
            && b < y
            && t >= area[1] - 12.
            && p.size <= cap.size + 1.
            && r >= area[0] - 48.
            && l <= area[2] + 48.
        {
            area = union(area, p.bbox)
        }
    }
    Some(area)
}

fn touches(a: Rect, b: Rect, gap: f32) -> bool {
    a[0] <= b[2] + gap && b[0] <= a[2] + gap && a[1] <= b[3] + gap && b[1] <= a[3] + gap
}

// Seed with non-orthogonal strokes: ruling lines and shaded table cells alone
// must not trigger a figure. Bound the number of active components on CAD pages.
pub(super) fn uncaptioned(c: &Canvas) -> Vec<Rect> {
    let mut groups: Vec<(Rect, usize)> = vec![];
    for &b in &c.diagonals {
        if b[2] - b[0] < 0.6
            || b[3] - b[1] < 0.6
            || b[1] < c.page.height * 0.08
            || b[3] > c.page.height * 0.92
            || b[2] - b[0] > c.page.width * 0.8
            || c.regions.iter().any(|&r| inside(r, b))
        {
            continue;
        }
        let mut r = b;
        let mut count = 1;
        groups.retain(|&(a, n)| {
            if touches(r, a, 8.) {
                r = union(r, a);
                count += n;
                false
            } else {
                true
            }
        });
        groups.push((r, count));
        if groups.len() > 128 {
            return vec![];
        }
    }
    let mut out = vec![];
    for (mut r, n) in groups {
        if n < 8 || r[2] - r[0] < 65. || r[3] - r[1] < 40. {
            continue;
        }
        for _ in 0..2 {
            let seed = r;
            for &a in &c.marks {
                if touches(seed, a, 22.)
                    && a[2] - a[0] < c.page.width * 0.8
                    && a[3] - a[1] < c.page.height * 0.6
                {
                    r = union(r, a)
                }
            }
        }
        if c.regions
            .iter()
            .chain(out.iter())
            .any(|&a| touches(a, r, 1.))
            || c.page
                .cells
                .iter()
                .any(|p| inside(r, p.bbox) && (caption(p) || p.text.len() > 70))
        {
            continue;
        }
        let seed = r;
        for p in &c.page.cells {
            if p.text.len() < 32 && p.size <= 11. && touches(seed, p.bbox, 17.) {
                r = union(r, p.bbox)
            }
        }
        out.push(r);
    }
    out
}

pub(super) fn crop(img: &image::RgbImage, [x, y, u, v]: Rect) -> Option<image::DynamicImage> {
    let l = (2. * x - 3.) as u32;
    let t = (2. * y - 3.) as u32;
    let right = img.width().min((u * 2. + 3.) as u32);
    let bottom = img.height().min((v * 2. + 3.) as u32);
    (right > l && bottom > t).then(|| {
        image::imageops::crop_imm(img, l, t, right - l, bottom - t)
            .to_image()
            .into()
    })
}
pub(super) fn quote<'a>(cells: impl Iterator<Item = &'a Cell>) -> Option<Block> {
    let labels = cells
        .map(|p| words(&p.text))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    (!labels.is_empty()).then(|| {
        Block::Text(format!(
            "> [text in figure, from the PDF: {}]",
            escape(&labels.join(" · "))
        ))
    })
}
pub(super) fn extract(
    d: &mut Document,
    c: &mut Canvas,
    pdf: Option<&RenderPdf>,
) -> Vec<(f32, Block)> {
    let mut out = vec![];
    let mut image = None;
    let mut regions = vec![];
    for cap in c.page.cells.iter().filter(|p| caption(p)) {
        if let Some(r) = locate(c, cap) {
            regions.push((Some(cap), r));
            c.regions.push(r);
        }
    }
    // A multi-row panel occupying both columns is a single illustration.
    // Include its individual captions in the bitmap and searchable text.
    if regions.len() >= 3
        && regions
            .iter()
            .all(|(cap, r)| r[3] - r[1] > 55. && cap.is_some_and(|p| p.bbox[1] >= r[3]))
        && regions.iter().any(|(_, r)| r[2] <= c.page.width * 0.52)
        && regions.iter().any(|(_, r)| r[0] >= c.page.width * 0.48)
    {
        let panel = regions
            .iter()
            .map(|(cap, r)| union(*r, cap.unwrap().bbox))
            .reduce(union)
            .unwrap();
        if panel[3] - panel[1] > c.page.height * 0.42
            && !c
                .page
                .cells
                .iter()
                .any(|p| inside(panel, p.bbox) && p.text.len() > 90 && !caption(p))
        {
            regions = vec![(None, panel)];
            c.regions = vec![panel];
        }
    }
    regions.extend(uncaptioned(c).into_iter().map(|r| (None, r)));
    c.regions.clear();
    for (cap, r) in regions {
        if c.regions.iter().any(|a| inside(*a, r)) {
            continue;
        }
        let Some(pdf) = pdf else { break };
        let img = match image.get_or_insert_with(|| raster(pdf, c.page.number.unwrap(), 2.)) {
            Ok(p) => p,
            Err(e) => {
                d.warnings.push(e.to_string());
                break;
            }
        };
        let Some(crop) = crop(img, r) else { continue };
        let [x, y, _, _] = r;
        let mut order = y;
        if let Some(cap) = cap {
            if y < cap.bbox[1] {
                order = (cap.bbox[1] / 16.).round() * 16. + x / c.page.width;
            }
            let mut title = words(&cap.text);
            c.regions.push(cap.bbox);
            let mut end = cap.bbox[3];
            for p in &c.page.cells {
                let [a, h, b, k] = p.bbox;
                if h > end
                    && h - end < cap.size * 0.8
                    && (y < cap.bbox[1] || k <= y)
                    && (p.size - cap.size).abs() < 0.2
                    && ((a - cap.bbox[0]).abs() < 2.
                        || (a + b - cap.bbox[0] - cap.bbox[2]).abs() < 8.)
                    && !caption(p)
                    && !p.text.starts_with("Table ")
                {
                    title.push(' ');
                    title.push_str(&words(&p.text));
                    end = k;
                    c.regions.push(p.bbox);
                }
            }
            out.push((order, Block::Caption(escape(&title))));
        }
        out.push((order, d.image(Some(crop))));
        if let Some(b) = quote(c.page.cells.iter().filter(|p| inside(r, p.bbox))) {
            out.push((order, b))
        }
        c.regions.push(r);
        c.pics.retain(|(p, _)| !inside(r, *p));
    }
    c.rules
        .retain(|s| !c.regions.iter().any(|r| inside(*r, *s)));
    out
}
