//! Captions have a numbered prefix with punctuation. A cross-reference
//! at the start of a sentence has no terminating dot on its number.
use super::*;

pub(in crate::pdf) fn numbered(s: &str) -> bool {
    let mut words = s.split_whitespace();
    matches!(words.next(), Some("Figure" | "Fig." | "Table"))
        && words
            .next()
            .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()) && n.ends_with(['.', ':']))
}

/// Collect a printed caption before the illustration is removed from
/// geometric layout. Following runs may be superscripts or inline code.
pub(in crate::pdf) fn title(page: &Page, start: &Cell, picture_top: f32) -> (String, [f32; 4]) {
    let mut parts = vec![Part::from(start)];
    let mut rect = start.bbox;
    let mut line = start.bbox;
    let mut nlines = 1;
    let next = page
        .cells
        .iter()
        .skip_while(|c| !std::ptr::eq(*c, start))
        .skip(1);
    for c in next.take(64) {
        if c.text.trim().is_empty() {
            continue;
        }
        let [x, t, r, b] = c.bbox;
        let size = start.size;
        if ((t + b - line[1] - line[3]) / 2.).abs() < size * 0.55 && (x - line[2]).abs() < size {
            line = figures::union(line, c.bbox);
        } else if nlines < 6
            && t >= line[3]
            && t - line[3] < size * 0.9
            && (size - c.size).abs() < 0.25
            && (picture_top < start.bbox[1] || b <= picture_top)
            && ((x - start.bbox[0]).abs() < 2.
                || (x + r - start.bbox[0] - start.bbox[2]).abs() < 8.)
            && !numbered(&c.text)
        {
            line = c.bbox;
            nlines += 1;
        } else {
            break;
        }
        rect = figures::union(rect, c.bbox);
        parts.push(Part::from(c))
    }
    let mut title = String::new();
    for row in lines(parts) {
        join(&mut title, &flatten(&row).t)
    }
    (title, rect)
}

pub(super) fn note(t: &str) -> bool {
    t.strip_prefix('(')
        .and_then(|s| s.split_once(')'))
        .is_some_and(|(n, _)| n.parse::<u16>().is_ok())
}

// Producers put a note directly below a timing diagram, before its
// numbered title. It is adjacent to the caption but outside the axes.
pub(in crate::pdf) fn below_picture(page: &Page, cap: &Cell) -> Vec<(String, [f32; 4])> {
    let y = cap.bbox[1];
    let Some(start) = page
        .cells
        .iter()
        .filter(|p| {
            (p.text.trim().starts_with("NOTE:") || p.text.trim() == "A.")
                && p.bbox[1] > y - 5. * cap.size
                && p.bbox[3] < y
                && p.size < cap.size
                && p.bbox[0] < page.width * 0.35
        })
        .min_by(|a, b| a.bbox[1].total_cmp(&b.bbox[1]))
    else {
        return vec![];
    };
    let parts = page
        .cells
        .iter()
        .filter(|p| !p.text.trim().is_empty() && p.bbox[1] >= start.bbox[1] - 1. && p.bbox[3] < y)
        .map(Part::from)
        .collect();
    let mut notes = Vec::new();
    for row in lines(parts) {
        let text = flatten(&row);
        let prefix = text.t.split_whitespace().next().unwrap_or("");
        if !(matches!(prefix, "NOTE:" | "A." | "B." | "C." | "D.") || note(prefix))
            || (text.x - start.bbox[0]).abs() > cap.size * 3.
            || text.t.len() < 12
        {
            return vec![];
        }
        notes.push((text.t, [text.x, text.top, text.end, text.bottom]));
    }
    notes
}

// A note aligned with the last rule of a table is outside a plot
// immediately below it. Its marker and body can be separate PDF runs.
pub(in crate::pdf) fn table_note(c: &Canvas, p: &Cell) -> bool {
    note(&p.text)
        && c.rules.iter().any(|&[x, t, r, b]| {
            (t - b).abs() < 0.5
                && (x - p.bbox[0]).abs() < 1.
                && r - x > 30.
                && (0.0..14.).contains(&(p.bbox[1] - b))
        })
}

// Printed number + italic title above a graphic, common with document
// templates that give the number its own heading style.
pub(super) fn combine(page: &mut Page) {
    let mut i = 0;
    while i + 1 < page.blocks.len() {
        let (a, b) = (page.bounds[i], page.bounds[i + 1]);
        if let Block::Heading(_, title) = &page.blocks[i]
            && matches!(page.blocks[i + 1], Block::Table(_))
            && (a[0] + a[2] - b[0] - b[2]).abs() < 8.
            && (b[1] - a[3]).abs() < 6.
            && !title.starts_with(|c: char| c.is_ascii_digit())
        {
            page.blocks[i] = Block::Caption(title.clone());
        }
        if let Block::Text(t) | Block::List { text: t, .. } = &page.blocks[i + 1]
            && matches!(page.blocks[i], Block::Table(_) | Block::Footnote(_))
            && note(t)
            && (a[0] - b[0]).abs() < 4.
            && (a[3] - b[1]).abs() < 14.
        {
            page.blocks[i + 1] = Block::Footnote(t.clone());
        }
        if let Block::Footnote(body) = &page.blocks[i]
            && let Block::Text(t) = &page.blocks[i + 1]
            && (b[1] - a[1]).abs() < 1.
            && (-1.0..15.0).contains(&(b[0] - a[2]))
        {
            let mut s = body.clone();
            join(&mut s, t);
            page.blocks[i] = Block::Footnote(s);
            page.bounds[i] = figures::union(a, b);
            page.blocks.remove(i + 1);
            page.bounds.remove(i + 1);
            continue;
        }
        if let Block::Heading(_, t) | Block::Text(t) | Block::Caption(t) = &page.blocks[i]
            && numbered(t)
        {
            let mut caption = t.clone();
            if caption.split_whitespace().count() == 2
                && i + 2 < page.blocks.len()
                && let Block::Caption(title) | Block::Text(title) | Block::Heading(_, title) =
                    &page.blocks[i + 1]
                && !numbered(title)
                && matches!(
                    &page.blocks[i + 2],
                    Block::Picture(_) | Block::Table(_) | Block::MissingPicture
                )
            {
                let (a, b) = (page.bounds[i], page.bounds[i + 1]);
                if (a[0] - b[0]).abs() < 3. && (b[1] - a[3]).abs() < (a[3] - a[1]) * 1.5 {
                    join(&mut caption, title);
                    page.blocks.remove(i + 1);
                    page.bounds.remove(i + 1);
                    page.bounds[i] = figures::union(a, b);
                }
            }
            page.blocks[i] = Block::Caption(caption);
        }
        i += 1;
    }
}
