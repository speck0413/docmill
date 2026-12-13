//! Match numbered captions to painted frames or the band of graphics above them.
mod codes;
pub(super) mod drawings;
pub(super) mod images;
pub(super) mod panels;
mod plots;
mod split;
pub(super) mod vectors;
use super::*;
pub(super) use images::Crops;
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
pub(super) fn caption(c: &Cell) -> bool {
    numbered_figure(&c.text)
}

/// "Figure 3." and "Fig. 3:" introduce a caption. Many datasheets drop
/// the stop or the space or set the label in capitals ("FIGURE 2-1:",
/// "Fig.3 Pulse Waveform", "Figure 4 - Enable", "图1 典型应用"); then the
/// title must start like one, so a sentence such as "Figure 3 shows"
/// stays running text.
fn numbered_figure(text: &str) -> bool {
    let text = text.trim();
    let head = text.get(..6).unwrap_or(text);
    let v = if head.eq_ignore_ascii_case("figure") {
        &text[6..]
    } else if let Some(v) = text.strip_prefix('图') {
        v
    } else if text.get(..3).is_some_and(|h| h.eq_ignore_ascii_case("fig")) {
        let v = &text[3..];
        v.strip_prefix('.').unwrap_or(v)
    } else {
        return false;
    };
    let spaced = v.starts_with(' ');
    let v = v.trim_start();
    if !v.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let mut words = v.split_whitespace();
    let Some(n) = words.next() else {
        return false;
    };
    if !n.chars().all(|c| c.is_alphanumeric() || ".:-".contains(c)) {
        return false;
    }
    if spaced && (n.ends_with('.') || n.ends_with(':')) {
        return true;
    }
    n.trim_end_matches(['.', ':'])
        .split(['-', '.'])
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && text.chars().count() <= 100
        && words.next().is_some_and(|w| {
            matches!(w, "-" | "–" | "—" | "|")
                || w.starts_with(|c: char| c.is_uppercase() || c > '\u{2e80}')
                    && !w.ends_with([',', ';'])
        })
}

#[test]
fn figure_numbers_with_or_without_a_stop() {
    for t in [
        "Figure 3. Enable Timing",
        "Fig. 2: Output",
        "Figure 7-1. Power-Up",
        "FIGURE 2-1: Switching Time",
        "Fig.1 Typical Output Characteristics",
        "Fig 4. Typical Application",
        "Figure 5 Typical Application Circuit",
        "Figure 6 - Disable Timing",
        "图1 典型应用电路",
        "Fig. 4 Pulse Waveform",
    ] {
        assert!(numbered_figure(t), "{t}");
    }
    for t in [
        "Figure 3 shows the timing.",
        "Figure 1",
        "Figures 3 and 4 show",
        "Fig.1a",
        "Fight 3 Rounds",
        "Figure 2, Figure 3 and Figure 4 show",
    ] {
        assert!(!numbered_figure(t), "{t}");
    }
}

// A figure number can introduce a register grid below the title. Its
// consecutive bit positions are much stronger evidence than marks above.
pub(super) fn register(page: &Page, cap: &Cell) -> bool {
    let mut bits = page
        .cells
        .iter()
        .filter_map(|p| {
            if !(0.0..cap.size * 1.5).contains(&(p.bbox[1] - cap.bbox[3])) {
                return None;
            }
            Some((p.bbox, p.text.trim().parse::<u16>().ok()?))
        })
        .take(65)
        .collect::<Vec<_>>();
    bits.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    (4..=64).contains(&bits.len())
        && bits
            .windows(2)
            .all(|w| (w[0].0[1] - w[1].0[1]).abs() < 1. && w[1].1.checked_add(1) == Some(w[0].1))
}

/// "Figure", "FIG." or "图" set without its number.
fn label_word(s: &str) -> bool {
    ["figure", "fig.", "fig"]
        .iter()
        .any(|w| s.eq_ignore_ascii_case(w))
        || s == "图"
}

/// A figure label can be set as its own run, apart from its number.
/// Join the two so that the caption is recognised as one. A reference
/// inside a sentence has words before it on the same line.
pub(super) fn join_labels(cells: &mut Vec<Cell>) {
    let mut i = 0;
    while i + 1 < cells.len() {
        let (a, b) = (&cells[i], &cells[i + 1]);
        if label_word(a.text.trim())
            && b.text.starts_with(|c: char| c.is_ascii_digit())
            && (a.size - b.size).abs() < a.size * 0.1
            && (a.bbox[1] - b.bbox[1]).abs() < a.size * 0.3
            && (a.bbox[3] - a.bbox[1]) < a.size * 1.5
            && (0.0..a.size * 1.5).contains(&(b.bbox[0] - a.bbox[2]))
            && !cells.iter().any(|p| {
                (p.bbox[1] - a.bbox[1]).abs() < a.size * 0.3
                    && (-a.size * 0.1..a.size * 2.).contains(&(a.bbox[0] - p.bbox[2]))
                    && !p.text.trim().is_empty()
            })
        {
            let b = cells.remove(i + 1);
            let a = &mut cells[i];
            a.text = format!("{} {}", a.text.trim_end(), b.text);
            a.bbox = union(a.bbox, b.bbox);
        }
        i += 1;
    }
    // Kerned captions can break anywhere, even inside the label
    // ("Fig" ".8 Safe O" "perating"). Join the runs that follow on the
    // line until the label reads as a caption.
    let mut i = 0;
    while i < cells.len() {
        let a = &cells[i];
        let t = a.text.trim_start();
        if caption(a)
            || !(t.get(..3).is_some_and(|h| h.eq_ignore_ascii_case("fig")) || t.starts_with('图'))
            || cells.iter().any(|p| {
                (p.bbox[1] - a.bbox[1]).abs() < a.size * 0.3
                    && (-a.size * 0.1..a.size * 2.).contains(&(a.bbox[0] - p.bbox[2]))
                    && !p.text.trim().is_empty()
            })
        {
            i += 1;
            continue;
        }
        let mut text = a.text.clone();
        let mut bbox = a.bbox;
        let mut end = None;
        for (k, b) in cells.iter().enumerate().skip(i + 1).take(6) {
            let gap = b.bbox[0] - bbox[2];
            let next = b.text.trim_start();
            if (a.size - b.size).abs() >= a.size * 0.1
                || (a.bbox[1] - b.bbox[1]).abs() >= a.size * 0.3
                || !(-a.size * 0.1..a.size * 1.5).contains(&gap)
                || next.get(..3).is_some_and(|h| h.eq_ignore_ascii_case("fig"))
                || next.starts_with('图')
            {
                break;
            }
            if gap > a.size * 0.25
                && !text.ends_with(char::is_whitespace)
                && !b.text.starts_with(char::is_whitespace)
                && !next.starts_with(['.', ':'])
            {
                text.push(' ');
            }
            text.push_str(&b.text);
            bbox = union(bbox, b.bbox);
            if numbered_figure(&text) {
                end = Some(k);
                break;
            }
        }
        if let Some(k) = end {
            cells.drain(i + 1..=k);
            cells[i].text = text;
            cells[i].bbox = bbox;
        }
        i += 1;
    }
}

/// A caption that is only "Figure N." on its line, its title set apart.
pub(super) fn bare(page: &Page, cap: &Cell) -> bool {
    cap.text.split_whitespace().count() == 2
        && !page.cells.iter().any(|p| {
            (p.bbox[1] - cap.bbox[1]).abs() < cap.size * 0.4
                && (0.0..cap.size * 3.).contains(&(p.bbox[0] - cap.bbox[2]))
                && !p.text.trim().is_empty()
        })
}

/// Mark the cells that belong to a line of running text, a caption or a
/// numbered heading. Justified prose can arrive one word per cell; a label
/// next to a drawing cannot be told from such a word without its line.
pub(super) fn prose(page: &Page) -> Vec<bool> {
    kinds(page).into_iter().map(|k| k != Line::Label).collect()
}

/// Mark the cells in long lines of running text only.
pub(super) fn running(page: &Page) -> Vec<bool> {
    kinds(page)
        .into_iter()
        .map(|k| k == Line::Running)
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Line {
    Label,
    Title,
    Running,
}

fn kinds(page: &Page) -> Vec<Line> {
    let mut order = (0..page.cells.len())
        .filter(|&i| !upright_label(&page.cells[i]) && !page.cells[i].text.trim().is_empty())
        .collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        let (p, q) = (&page.cells[a].bbox, &page.cells[b].bbox);
        p[1].total_cmp(&q[1]).then(p[0].total_cmp(&q[0]))
    });
    let mut out = vec![Line::Label; page.cells.len()];
    let mut used = vec![false; order.len()];
    for k in 0..order.len() {
        if used[k] {
            continue;
        }
        used[k] = true;
        let first = &page.cells[order[k]];
        let mut line = vec![order[k]];
        let mut right = first.bbox[2];
        let mut chars = first.text.trim().chars().count();
        loop {
            // The nearest unused cell to the right on the same baseline.
            let next = (k + 1..order.len())
                .take_while(|&j| page.cells[order[j]].bbox[1] - first.bbox[1] < first.size * 0.4)
                .filter(|&j| {
                    let p = &page.cells[order[j]];
                    !used[j]
                        && (p.bbox[1] - first.bbox[1]).abs() < first.size * 0.4
                        && (p.size - first.size).abs() < first.size * 0.25
                        && p.bbox[0] > right - first.size * 0.5
                })
                .min_by(|&a, &b| {
                    page.cells[order[a]].bbox[0].total_cmp(&page.cells[order[b]].bbox[0])
                });
            let Some(j) = next else { break };
            let p = &page.cells[order[j]];
            if p.bbox[0] - right > first.size * 1.6 {
                break;
            }
            used[j] = true;
            line.push(order[j]);
            right = p.bbox[2];
            chars += 1 + p.text.trim().chars().count();
        }
        // A caption set word by word, or a numbered section heading such
        // as "8.2.2 Detailed Design", is not a label either.
        let text = line
            .iter()
            .map(|&i| page.cells[i].text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        let mut words = text.split_whitespace();
        let (n, word) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let titled = label_word(n) && word.starts_with(char::is_numeric);
        let heading = chars >= 12
            && n.contains('.')
            && n.starts_with(|c: char| c.is_ascii_digit())
            && n.split('.').all(|d| d.chars().all(|c| c.is_ascii_digit()))
            && word.starts_with(char::is_uppercase)
            && word.chars().filter(|c| c.is_lowercase()).count() >= 3;
        let kind = if titled || heading {
            Line::Title
        } else if chars > 45 {
            Line::Running
        } else {
            Line::Label
        };
        for i in line {
            out[i] = kind;
        }
    }
    out
}

/// A thin rule just under a line of text decorates it, as under a link.
pub(super) fn underline(c: &Canvas, [l, t, r, b]: Rect) -> bool {
    b - t < 1.5
        && c.page.cells.iter().any(|p| {
            let [x, _, u, v] = p.bbox;
            (-1.0..p.size * 0.35).contains(&(t - v))
                && l >= x - 1.
                && r <= u + 1.
                && !p.text.trim().is_empty()
        })
}

// Vertical package markings can have a larger em than the caption.
fn upright_label(c: &Cell) -> bool {
    let [l, t, r, b] = c.bbox;
    (r - l - c.size).abs() < 0.1 && b - t > c.size * 1.1
}

/// Drawings side by side, such as two package pin maps, stand apart by
/// a blank gutter through their full height. Keep each its own picture.
pub(super) fn columns(c: &Canvas, rect: Rect) -> Vec<Rect> {
    let [l, t, r, b] = rect;
    let mut items = c
        .marks
        .iter()
        .copied()
        .chain(c.pics.iter().map(|p| p.0))
        .chain(
            c.page
                .cells
                .iter()
                .filter(|p| !p.text.trim().is_empty())
                .map(|p| p.bbox),
        )
        .filter(|&p| inside(rect, p) && p[2] - p[0] < (r - l) * 0.6)
        .collect::<Vec<_>>();
    items.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut parts = Vec::<Rect>::new();
    for p in items {
        match parts.last_mut() {
            Some(last) if p[0] <= last[2] + 36. => *last = union(*last, p),
            _ => parts.push(p),
        }
    }
    let tall = |p: &Rect| p[2] - p[0] >= 80. && p[3] - p[1] >= (b - t) * 0.6;
    if parts.len() >= 2 && parts.len() <= 4 && parts.iter().all(tall) {
        parts
    } else {
        vec![rect]
    }
}

/// A larger label inside a drawing, such as a part name in its outline,
/// has linework beside it on both sides. A heading has none.
fn amid(c: &Canvas, p: &Cell, left: f32, right: f32) -> bool {
    let [x, t, u, b] = p.bbox;
    let beside = |m: &&Rect| {
        m[1] < b && m[3] > t && m[2] - m[0] < (right - left) * 0.8 && m[0] >= left && m[2] <= right
    };
    c.marks.iter().filter(beside).any(|m| m[2] <= x + 1.)
        && c.marks.iter().filter(beside).any(|m| m[0] >= u - 1.)
}

/// Largest blank band between two parts of one drawing above its caption.
const GAP: f32 = 48.;
pub(super) fn locate(c: &Canvas, cap: &Cell) -> Option<Rect> {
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
    if bare(&c.page, cap) {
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
    let prose = prose(&c.page);
    let floor = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|&(k, p)| {
            p.bbox[3] < y - 5.
                && !p.text.trim().is_empty()
                && (prose[k] && p.size >= cap.size * 0.85
                    || layout::captions::numbered(&p.text)
                    || layout::captions::table_note(c, p)
                    || p.size > cap.size + 2. && !upright_label(p) && !amid(c, p, left, right)
                    || p.text.len() > 75)
                && p.bbox[2] > left
                && p.bbox[0] < right
        })
        .map(|(_, p)| p.bbox[3])
        .fold(0., f32::max);
    let mut marks: Vec<_> = c
        .marks
        .iter()
        .copied()
        .chain(c.pics.iter().map(|p| p.0))
        .filter(|&r| {
            r[0] >= left - 1.
                && r[2] <= right + 1.
                && r[1] >= floor - 1.
                && r[3] <= y + 1.
                && r[2] - r[0] < c.page.width * 0.94
                && !underline(c, r)
        })
        .collect();
    marks.sort_by(|a, b| b[3].total_cmp(&a[3]));
    let mut area = *marks.first()?;
    if y - area[3] > 65. {
        return None;
    }
    for r in marks {
        // Separate parts of one drawing can be further apart than its
        // lines are from a page divider. Running text already set the
        // floor; a lone rule beyond a wide gap still ends the drawing.
        let gap = area[1] - r[3];
        if gap > GAP || gap > 20. && r[3] - r[1] < 1.5 {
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
            && (p.size <= cap.size + 1. || upright_label(p))
            && r >= area[0] - 48.
            && l <= area[2] + 48.
        {
            area = union(area, p.bbox)
        }
    }
    Some(area)
}

/// The drawing under a caption set as its title: the mirror of
/// [`locate`], bounded by the next caption, heading or running text.
fn under(c: &Canvas, cap: &Cell) -> Option<Rect> {
    let [x, y, u, v] = cap.bbox;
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
    let prose = prose(&c.page);
    let ceiling = c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|&(k, p)| {
            p.bbox[1] > v + 5.
                && !p.text.trim().is_empty()
                && (prose[k] && p.size >= cap.size * 0.85
                    || caption(p)
                    || layout::captions::numbered(&p.text)
                    || p.size > cap.size + 2. && !upright_label(p) && !amid(c, p, left, right)
                    || p.text.len() > 75)
                && p.bbox[2] > left
                && p.bbox[0] < right
        })
        .map(|(_, p)| p.bbox[1])
        .fold(c.page.height, f32::min);
    let mut marks: Vec<_> = c
        .marks
        .iter()
        .copied()
        .chain(c.pics.iter().map(|p| p.0))
        .filter(|&r| {
            r[0] >= left - 1.
                && r[2] <= right + 1.
                && r[1] >= v - 1.
                && r[3] <= ceiling + 1.
                && r[1] < c.page.height * 0.92
                && r[2] - r[0] < c.page.width * 0.94
                && !underline(c, r)
        })
        .collect();
    marks.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let mut area = *marks.first()?;
    if area[1] - v > 65. {
        return None;
    }
    for r in marks {
        let gap = r[1] - area[3];
        if gap > GAP || gap > 20. && r[3] - r[1] < 1.5 {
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
            && t > v
            && b <= ceiling
            && b <= area[3] + 12.
            && (p.size <= cap.size + 1. || upright_label(p))
            && r >= area[0] - 48.
            && l <= area[2] + 48.
        {
            area = union(area, p.bbox)
        }
    }
    Some(area)
}

pub(super) fn touches(a: Rect, b: Rect, gap: f32) -> bool {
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

pub(super) fn extract(
    d: &mut Document,
    c: &mut Canvas,
    crops: &mut Crops,
    panels: Option<vectors::Regions>,
) -> Vec<(f32, Block, Rect)> {
    let mut out = vec![];
    let mut regions = vec![];
    let mut notes = vec![];
    let framed = panels.is_some();
    let mut montage = None;
    if let Some(plots) = panels {
        for (i, r) in plots {
            regions.push((i.map(|i| &c.page.cells[i]), r));
            c.regions.push(r);
        }
    } else {
        let pieces = split::shared(c, d, crops);
        c.pics
            .retain(|(p, _)| !pieces.iter().any(|(_, _, q)| q == p));
        for &(i, r, _) in &pieces {
            regions.push((Some(&c.page.cells[i]), r));
            c.regions.push(r);
        }
        let caps = c
            .page
            .cells
            .iter()
            .enumerate()
            .filter(|&(k, p)| {
                caption(p) && !register(&c.page, p) && !pieces.iter().any(|q| q.0 == k)
            })
            .map(|(_, p)| p)
            .collect::<Vec<_>>();
        // Captions on one page sit on the same side of their drawings.
        // Read them as titles above the drawing only when the drawing
        // below is the nearer one for most of them.
        let found = caps
            .iter()
            .map(|cap| (locate(c, cap), under(c, cap)))
            .collect::<Vec<_>>();
        let above = !found.is_empty()
            && found.iter().zip(&caps).all(|((up, down), p)| {
                down.is_some_and(|d| {
                    up.is_none_or(|a| p.bbox[1] - a[3] > (d[1] - p.bbox[3]).max(0.) + 6.)
                })
            });
        for (cap, (up, down)) in caps.into_iter().zip(found) {
            let rect = if let Some((r, annotation)) = drawings::noted(c, cap) {
                notes.push((r, annotation));
                Some(r)
            } else if above {
                down
            } else {
                up
            };
            if let Some(r) = rect {
                let parts = columns(c, r);
                let mid = (cap.bbox[0] + cap.bbox[2]) * 0.5;
                let owner = parts.iter().position(|p| (p[0]..=p[2]).contains(&mid));
                for (k, p) in parts.into_iter().enumerate() {
                    regions.push((owner.is_none_or(|o| o == k).then_some(cap), p));
                    c.regions.push(p);
                }
            }
        }
    }
    // Keep a montage without individual frames as a single illustration.
    // Include its individual captions in the bitmap and searchable text.
    if !framed
        && regions.len() >= 3
        && regions.iter().all(|(cap, r)| {
            r[3] - r[1] > 55.
                && r[2] - r[0] < c.page.width * 0.6
                && cap.is_some_and(|p| p.bbox[1] >= r[3])
        })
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
            montage = Some(panel);
        }
    }
    if !framed {
        regions.extend(
            drawings::find(c)
                .into_iter()
                .filter(|(_, r)| !c.regions.iter().any(|&p| inside(p, *r) || inside(*r, p)))
                .map(|(i, r)| (i.map(|i| &c.page.cells[i]), r)),
        );
        c.regions = regions.iter().map(|(_, r)| *r).collect();
        regions.extend(uncaptioned(c).into_iter().map(|r| (None, r)));
    }
    let codes = codes::codes(c)
        .into_iter()
        .filter(|&r| {
            !regions.iter().any(|(_, p)| inside(*p, r))
                && !c.pics.iter().any(|(p, _)| inside(*p, r))
        })
        .collect::<Vec<_>>();
    regions.extend(codes.into_iter().map(|r| (None, r)));
    // Plot axes are the strongest evidence of where a chart ends: one
    // region can hold a whole grid of plots, spill into its neighbours or
    // miss an uncaptioned plot.
    // Two drawings side by side or stacked, each over its own numbered
    // caption, can still have been read as one: cut it between them.
    let mut split = vec![];
    for (cap, r) in regions {
        let parts = if montage == Some(r) {
            vec![]
        } else {
            split::by_captions(c, r)
        };
        if parts.is_empty() {
            split.push((cap, r));
        } else {
            for (i, p) in parts {
                c.regions.push(p);
                split.push((Some(&c.page.cells[i]), p));
            }
        }
    }
    regions = split;
    let axes = plots::panels(c);
    if !axes.is_empty() {
        let mut split: Vec<(Option<&Cell>, Rect)> = vec![];
        for (cap, r) in regions {
            let held = axes
                .iter()
                .copied()
                .filter(|&p| plots::share(p, r) > 0.5)
                .collect::<Vec<_>>();
            let spills = axes
                .iter()
                .any(|&p| (0.05..=0.5).contains(&plots::share(p, r)));
            if held.is_empty() || held.len() == 1 && !spills {
                split.push((cap, r));
                continue;
            }
            // The title stays with the plot right above it, if any.
            let owner = cap.and_then(|q| {
                held.iter()
                    .copied()
                    .filter(|p| p[3] <= q.bbox[1] + 4. && p[0] < q.bbox[2] && q.bbox[0] < p[2])
                    .max_by(|a, b| a[3].total_cmp(&b[3]))
            });
            for p in held {
                if !split.iter().any(|(_, s)| *s == p) {
                    split.push((cap.filter(|_| owner == Some(p)), p));
                }
            }
        }
        for p in axes {
            if !split.iter().any(|(_, s)| plots::share(p, *s) > 0.2) {
                split.push((None, p));
            }
        }
        regions = split;
    }
    c.regions.clear();
    for (cap, r) in regions {
        if c.regions.iter().any(|a| inside(*a, r)) {
            continue;
        }
        let Some((crop, viewport)) = crops.paint(d, r) else {
            continue;
        };
        let [x, y, _, _] = r;
        let mut order = y;
        if let Some(cap) = cap {
            if framed {
                order = y.round() + x / c.page.width;
            } else if y < cap.bbox[1] {
                order = (cap.bbox[1] / 16.).round() * 16. + x / c.page.width;
            }
            let (title, rect) = layout::captions::title(&c.page, cap, y);
            c.regions.push(rect);
            out.push((order, Block::Caption(title), rect));
        }
        for cell in &c.page.cells {
            if caption(cell) && inside(r, cell.bbox) && cap.is_none_or(|c| c.bbox != cell.bbox) {
                out.push((order, Block::Caption(words(&cell.text)), cell.bbox))
            }
        }
        out.push((order, crop, viewport));
        if let Some(i) = notes.iter().position(|(b, _)| *b == r) {
            for (note, rect) in notes.swap_remove(i).1 {
                c.regions.push(rect);
                out.push((order, Block::Footnote(note), rect));
            }
        }
        c.regions.push(r);
        c.pics.retain(|(p, _)| !inside(r, *p));
    }
    out
}
