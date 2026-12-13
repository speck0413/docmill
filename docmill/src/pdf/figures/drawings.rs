//! Recover native drawings before interpreting individual ruling lines.
//! Only use boundaries supported by both ink and labels on this page.
use super::*;

fn illustrated(c: &Canvas, r: Rect, strokes: usize) -> bool {
    c.diagonals
        .iter()
        .filter(|&&p| inside(r, p))
        .take(strokes)
        .count()
        == strokes
        && c.page
            .cells
            .iter()
            .filter(|p| !p.text.trim().is_empty() && inside(r, p.bbox))
            .take(4)
            .count()
            == 4
        && !c
            .page
            .cells
            .iter()
            .any(|p| inside(r, p.bbox) && (p.text.len() > 70 || caption(p)))
}

fn ink(c: &Canvas, region: Rect) -> Option<Rect> {
    c.marks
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
        .filter(|&[l, t, r, b]| {
            l >= region[0] && t >= region[1] && r <= region[2] && b <= region[3]
        })
        .reduce(union)
}

type LabelNotes = Vec<(String, Rect)>;

/// Diagram ending in a note, with a printed caption below the note.
/// The larger white space can otherwise break the stroke component.
pub(in crate::pdf) fn noted(c: &Canvas, cap: &Cell) -> Option<(Rect, LabelNotes)> {
    let notes = layout::captions::below_picture(&c.page, cap);
    // Board layouts can end in a disconnected legend in larger
    // type than the caption. Include it up to the last body line.
    let legend = cap.text.trim_end().ends_with(" Layout");
    let bottom = if legend {
        cap.bbox[1]
    } else {
        notes.first()?.1[1]
    };
    let top = c
        .page
        .cells
        .iter()
        .filter(|p| {
            p.bbox[3] < bottom
                && (caption(p)
                    || p.size >= 0.88 * cap.size
                        && p.text.trim().len() >= if legend { 32 } else { 4 })
        })
        .map(|p| p.bbox[3])
        .fold(c.page.height * 0.083, f32::max);
    let area = ink(c, [0., top + 0.1, c.page.width, bottom - 0.1])?;
    (area[3] - area[1] > 45.
        && area[2] - area[0] > 75.
        && bottom - area[3] < cap.size * 3.
        && illustrated(c, area, 4))
    .then_some((area, notes))
}

pub(in crate::pdf) fn schematic(title: &str) -> bool {
    let end = title.split_whitespace().next_back().unwrap_or("");
    title.len() <= 60
        && matches!(
            end,
            "Diagram" | "Diagrams" | "Schematic" | "Schematics" | "Circuit"
        )
}

fn above(c: &Canvas, cap: &Cell) -> Option<Rect> {
    let w = c.page.width;
    let [x, y, u, _] = cap.bbox;
    let mid = (x + u) / 2.;
    let (l, r) = if mid < w * 0.39 {
        (0., w / 2.)
    } else if mid > w * 0.61 {
        (w / 2., w)
    } else {
        (0., w)
    };
    // Stop before normal-size body text and table footnotes. The remaining
    // graphic can have a mix of pin names, scripts and tiny signal arrows.
    let mut top = c
        .page
        .cells
        .iter()
        .filter(|p| {
            p.bbox[0] < r
                && p.bbox[2] > l
                && p.bbox[3] < y
                && (p.size >= cap.size * 0.79 || p.text.len() > 65)
        })
        .map(|p| p.bbox[3])
        .fold(y - c.page.height * 0.35, f32::max);
    let first = c
        .diagonals
        .iter()
        .filter(|p| p[0] >= l && p[2] <= r && p[1] >= top && p[3] <= y)
        .map(|p| p[1])
        .min_by(f32::total_cmp)?;
    // A table can end with a series of short horizontal segments, one
    // for each column. Avoid carrying its tiny last row into the drawing.
    let mut rails = c
        .rules
        .iter()
        .filter(|p| {
            p[0] >= l
                && p[2] <= r
                && p[1] > top
                && p[1] < first - cap.size
                && p[2] - p[0] > cap.size * 1.5
                && (p[1] - p[3]).abs() < 1.
        })
        .collect::<Vec<_>>();
    rails.sort_by(|a, b| a[1].total_cmp(&b[1]));
    for row in rails.chunk_by(|a, b| b[1] - a[1] < 0.5) {
        let mut segments = row.to_vec();
        segments.sort_by(|a, b| a[0].total_cmp(&b[0]));
        if segments
            .chunk_by(|a, b| b[0] - a[2] < 1.)
            .any(|s| s.len() >= 3 && s[s.len() - 1][2] - s[0][0] > w * 0.3)
        {
            top = row.last()?[1] + 1.;
        }
    }
    let area = ink(c, [l, top + 0.05, r, y - 0.05])?;
    (area[3] - area[1] > 30.
        && area[2] - area[0] > 55.
        && y - area[3] < cap.size * 3.
        && mid >= area[0]
        && mid <= area[2]
        && illustrated(c, area, 4))
    .then_some(area)
}

// Some engineering drawings have a rectangular outline but no caption.
// Interior dimension lines are short and don't partition the frame.
fn framed(c: &Canvas) -> impl Iterator<Item = Rect> + '_ {
    c.rules.windows(4).filter_map(|s| {
        let [x, y, u, _] = s[0];
        if u - x < c.page.width * 0.4 || (s[2][0] - x).abs() > 1. || (s[2][2] - u).abs() > 1. {
            return None;
        }
        let b = s[2][1];
        let side = |p: Rect, l: f32| {
            (p[0] - l).abs() < 1. && (p[1] - y).abs() < 1. && (p[3] - b).abs() < 1.
        };
        let rect = [x, y, u, b];
        (b - y > c.page.height * 0.25
            && b - y < c.page.height * 0.81
            && ((side(s[1], x) && side(s[3], u)) || (side(s[1], u) && side(s[3], x)))
            && !c.rules.iter().any(|p| {
                p[1] > y + 3. && p[1] < b - 3. && p[2] - p[0] > (u - x) * 0.75 && inside(rect, *p)
            })
            && illustrated(c, rect, 20))
        .then_some(rect)
    })
}

// A row of small bold panel titles followed by another such title is
// common on dimension sheets. Bound the panels at the next title or table.
fn panels(c: &Canvas) -> Vec<Rect> {
    let mut titles = c
        .page
        .cells
        .iter()
        .filter(|p| {
            p.size <= 10.
                && p.font.to_ascii_lowercase().contains("bold")
                && p.text.len() >= 8
                && p.text.contains(' ')
                && p.text.chars().any(char::is_uppercase)
                && !p.text.chars().any(char::is_lowercase)
        })
        .map(|p| p.bbox[1])
        .collect::<Vec<_>>();
    titles.sort_by(f32::total_cmp);
    titles.dedup_by(|a, b| (*a - *b).abs() < 1.);
    if !(2..=12).contains(&titles.len()) {
        return vec![];
    }
    let mut regions = vec![];
    for (i, &y) in titles.iter().enumerate() {
        let bottom = c
            .rules
            .iter()
            .filter(|p| p[2] - p[0] > c.page.width * 0.55 && p[1] > y)
            .map(|p| p[1])
            .fold(
                titles.get(i + 1).copied().unwrap_or(c.page.height * 0.92),
                f32::min,
            );
        if bottom - y < 50. || bottom - y > c.page.height * 0.35 {
            continue;
        }
        let band = [0., y - 1., c.page.width, bottom - 1.];
        if !illustrated(c, band, 15) {
            continue;
        }
        // Leave small-print notes and prose between a panel and its table.
        let end = c
            .page
            .cells
            .iter()
            .filter(|p| inside(band, p.bbox) && (p.size > 10. || p.text.starts_with('*')))
            .map(|p| p.bbox[1])
            .fold(bottom, f32::min);
        if let Some(rect) = ink(c, [0., y - 1., c.page.width, end - 1.])
            && rect[2] - rect[0] > c.page.width * 0.3
            && illustrated(c, rect, 15)
        {
            regions.push(rect)
        }
    }
    if regions.len() >= 2 { regions } else { vec![] }
}

pub(in crate::pdf) fn find(c: &Canvas) -> Vec<(Option<usize>, Rect)> {
    if c.diagonals.len() < 4 {
        return Vec::new();
    }
    let mut regions = vec![];
    for (i, cap) in c
        .page
        .cells
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            schematic(&p.text) && !caption(p) && p.font.to_ascii_lowercase().contains("bold")
        })
        .take(16)
    {
        if let Some(rect) = above(c, cap) {
            regions.push((Some(i), rect))
        }
    }
    for r in framed(c).take(8).chain(panels(c)) {
        if !regions.iter().any(|(_, p)| inside(*p, r) || inside(r, *p)) {
            regions.push((None, r));
        }
    }
    regions
}
