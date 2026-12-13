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
    if cap.text.split_whitespace().count() == 2 {
        return c
            .pics
            .iter()
            .map(|p| p.0)
            .find(|p| p[1] > v && p[1] < v + 65. && p[2] - p[0] > 40.);
    }
    // Separate neighbouring plots before computing vertical connectivity.
    let mid = c.page.width / 2.;
    let paired =
        c.page.cells.iter().any(|o| {
            caption(o) && (o.bbox[1] - y).abs() < 20. && (o.bbox[0] - x).abs() > mid * 0.55
        });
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
pub(super) fn extract(
    d: &mut Document,
    c: &mut Canvas,
    pdf: Option<&RenderPdf>,
) -> Vec<(f32, Block)> {
    let mut out = vec![];
    let mut image = None;
    for cap in c.page.cells.iter().filter(|p| caption(p)) {
        let Some(r) = locate(c, cap) else { continue };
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
        let [x, y, u, v] = r;
        let order = if y < cap.bbox[1] {
            (cap.bbox[1] / 16.).round() * 16. + x / c.page.width
        } else {
            y
        };
        let l = (2. * x - 3.) as u32;
        let t = (2. * y - 3.) as u32;
        let right = img.width().min((u * 2. + 3.) as u32);
        let bottom = img.height().min((v * 2. + 3.) as u32);
        if right <= l || bottom <= t {
            continue;
        }
        let crop = image::imageops::crop_imm(img, l, t, right - l, bottom - t).to_image();
        let mut title = words(&cap.text);
        c.regions.push(cap.bbox);
        let mut end = cap.bbox[3];
        for p in &c.page.cells {
            let [a, h, b, k] = p.bbox;
            if h > end
                && h - end < cap.size * 0.8
                && (y < cap.bbox[1] || k <= y)
                && (p.size - cap.size).abs() < 0.2
                && ((a - cap.bbox[0]).abs() < 2. || (a + b - cap.bbox[0] - cap.bbox[2]).abs() < 8.)
                && !caption(p)
                && !p.text.starts_with("Table ")
            {
                title.push(' ');
                title.push_str(&words(&p.text));
                end = k;
                c.regions.push(p.bbox);
            }
        }
        let labels = c
            .page
            .cells
            .iter()
            .filter(|p| inside(r, p.bbox))
            .map(|p| words(&p.text))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        out.push((order, Block::Caption(escape(&title))));
        out.push((order, d.image(Some(crop.into()))));
        if !labels.is_empty() {
            out.push((
                order,
                Block::Text(format!(
                    "> [text in figure, from the PDF: {}]",
                    escape(&labels.join(" · "))
                )),
            ))
        }
        c.regions.push(r);
        c.pics.retain(|(p, _)| !inside(r, *p));
    }
    c.rules
        .retain(|s| !c.regions.iter().any(|r| inside(*r, *s)));
    out
}
