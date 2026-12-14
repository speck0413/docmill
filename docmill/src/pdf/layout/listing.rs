//! Program listings. A stack of monospaced lines is source code, shell
//! input or a command log, never a table, even where a frame and a column
//! of line numbers make it look like a two-column grid. Keep the line
//! breaks and the leading indentation.
use super::*;
use std::collections::HashSet;

pub(crate) struct Listing {
    pub rect: [f32; 4],
    pub text: String,
}

/// A monospaced face by its name.
pub(crate) fn named(font: &str) -> bool {
    let f = font.to_ascii_lowercase();
    !f.contains("barcode")
        && ["mono", "courier", "consol", "code"]
            .iter()
            .any(|k| f.contains(k))
}

fn heavy(font: &str) -> bool {
    let f = font.to_ascii_lowercase();
    ["bold", "semibold", "black", "heavy"]
        .iter()
        .any(|k| f.contains(k))
}

fn width(c: &Cell) -> f32 {
    c.bbox[2] - c.bbox[0]
}

/// Faces whose glyph advances are all equal on this page, whatever
/// their names: every sampled run has the same width per character.
fn fixed(cells: &[&Cell]) -> HashSet<String> {
    let mut samples: HashMap<&str, Vec<f32>> = HashMap::new();
    for c in cells {
        let n = c.text.chars().count();
        let letters = c.text.chars().filter(char::is_ascii_alphabetic).count();
        if n >= 4
            && letters >= 3
            && c.text.is_ascii()
            && c.size > 0.
            && c.bbox[3] - c.bbox[1] < c.size * 1.6
        {
            samples
                .entry(&c.font)
                .or_default()
                .push(width(c) / n as f32 / c.size);
        }
    }
    samples
        .into_iter()
        .filter(|(_, v)| {
            let lo = v.iter().copied().fold(f32::MAX, f32::min);
            let hi = v.iter().copied().fold(f32::MIN, f32::max);
            v.len() >= 6 && lo > 0.3 && hi - lo < lo * 0.04
        })
        .map(|(k, _)| k.to_owned())
        .collect()
}

struct Row<'a> {
    cells: Vec<&'a Cell>,
    y: f32,
    size: f32,
    left: f32,
    right: f32,
    code: bool,
}

fn rows<'a>(cells: &[&'a Cell], mono: impl Fn(&Cell) -> bool, width: f32) -> Vec<Row<'a>> {
    let mut sorted = cells.to_vec();
    sorted.sort_by(|a, b| (a.bbox[1] + a.bbox[3]).total_cmp(&(b.bbox[1] + b.bbox[3])));
    let mut lines: Vec<Vec<&Cell>> = vec![];
    for c in sorted {
        let y = (c.bbox[1] + c.bbox[3]) / 2.;
        if let Some(line) = lines.last_mut()
            && line
                .iter()
                .any(|p| ((p.bbox[1] + p.bbox[3]) / 2. - y).abs() < p.size.max(c.size) * 0.45)
        {
            line.push(c)
        } else {
            lines.push(vec![c])
        }
    }
    let mid = width / 2.;
    lines
        .into_iter()
        .map(|mut line| {
            line.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
            let (code, other): (Vec<&Cell>, Vec<&Cell>) =
                line.iter().copied().partition(|c| mono(c));
            let left = code.iter().map(|c| c.bbox[0]).fold(f32::MAX, f32::min);
            let right = code.iter().map(|c| c.bbox[2]).fold(f32::MIN, f32::max);
            // A neighbouring column on the other half of the page does not
            // belong to the line.
            let apart = |c: &&Cell| right < mid && c.bbox[0] > mid || left > mid && c.bbox[2] < mid;
            let ok = !code.is_empty() && other.iter().all(apart);
            let cells: Vec<&Cell> = if ok { code } else { line.clone() };
            let y = cells
                .iter()
                .map(|c| (c.bbox[1] + c.bbox[3]) / 2.)
                .sum::<f32>()
                / cells.len() as f32;
            Row {
                y,
                size: cells.iter().map(|c| c.size).fold(0., f32::max),
                left: cells.iter().map(|c| c.bbox[0]).fold(f32::MAX, f32::min),
                right: cells.iter().map(|c| c.bbox[2]).fold(f32::MIN, f32::max),
                cells,
                code: ok,
            }
        })
        .collect()
}

fn number(c: &Cell) -> Option<u32> {
    let t = c.text.trim();
    (t.len() <= 5).then(|| t.parse().ok()).flatten()
}

/// Line numbers form their own narrow column, left of the code.
fn numbered(rows: &[&Row]) -> bool {
    let mut last = 0;
    let mut hits = 0;
    for r in rows {
        if let Some(n) = number(r.cells[0])
            && r.cells
                .get(1)
                .is_none_or(|c| c.bbox[0] > r.cells[0].bbox[2])
        {
            if n < last {
                return false;
            }
            last = n;
            hits += 1
        }
    }
    // The source path above a listing carries no number.
    let lines = rows.len() - usize::from(number(rows[0].cells[0]).is_none());
    hits >= 1 && hits * 5 >= lines * 3
}

fn signs(t: &str) -> bool {
    let t = t.trim();
    t.ends_with([';', '{', '}', '\\', ','])
        || t.starts_with(['#', '$', '}', '.', '@'])
        || t.starts_with(">>>")
        || t.starts_with("AT")
        || t.contains("//")
        || t.contains("/*")
        || t.contains(" = ")
        || t.contains("->")
        || t.contains("::")
        || t.contains("()")
        || t.contains("0x")
        || t.contains('(') && t.contains(')')
        || t.ends_with(':') && !t.contains(' ')
}

/// A monospaced table repeats its column starts on every row and carries
/// no code punctuation.
fn tabular(rows: &[&Row], pitch: f32) -> bool {
    let mut starts: Vec<Vec<f32>> = vec![];
    for r in rows {
        let mut s = vec![r.cells[0].bbox[0]];
        for w in r.cells.windows(2) {
            if w[1].bbox[0] - w[0].bbox[2] > pitch * 2.5 {
                s.push(w[1].bbox[0])
            }
        }
        starts.push(s)
    }
    let split = starts.iter().filter(|s| s.len() >= 2).count();
    let code = rows
        .iter()
        .filter(|r| signs(&r.cells.iter().map(|c| c.text.as_str()).collect::<String>()))
        .count();
    split * 5 >= rows.len() * 3 && code * 10 < rows.len() * 3
}

fn pitch(cells: impl Iterator<Item = impl std::ops::Deref<Target = Cell>>) -> Option<f32> {
    let mut v = cells
        .filter_map(|c| {
            let n = c.text.chars().count();
            (n >= 3).then(|| width(&c) / n as f32)
        })
        .filter(|p| *p > 0.)
        .collect::<Vec<_>>();
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Render rows of monospaced cells on a character grid.
fn render<'a>(rows: &[&Row<'a>]) -> String {
    let lead = numbered(rows);
    let body = |r: &&Row<'a>| -> Vec<&'a Cell> {
        let skip = usize::from(lead && number(r.cells[0]).is_some());
        r.cells[skip..].to_vec()
    };
    let all = rows.iter().flat_map(body).collect::<Vec<_>>();
    let pitch = pitch(all.iter().copied()).unwrap_or(rows[0].size * 0.6);
    // A heading in a heavier weight above the listing, such as the
    // listing's source path, starts at the margin.
    let header = |i: usize| {
        i == 0
            && rows.len() > 1
            && rows[0].cells.len() == 1
            && heavy(&rows[0].cells[0].font)
            && !heavy(&rows[1].cells.last().unwrap().font)
    };
    let left = rows
        .iter()
        .enumerate()
        .filter(|(i, _)| !header(*i))
        .flat_map(|(_, r)| body(r))
        .map(|c| c.bbox[0])
        .fold(f32::MAX, f32::min);
    let mut steps = rows
        .windows(2)
        .map(|w| w[1].y - w[0].y)
        .filter(|d| *d > 0.)
        .collect::<Vec<_>>();
    steps.sort_by(f32::total_cmp);
    let step = steps.get(steps.len() / 4).copied().unwrap_or(f32::MAX);
    // A wrapped source line centres its number between its two printed
    // lines. Give the number to the first of them.
    let mut numbers = rows
        .iter()
        .map(|r| number(r.cells[0]).filter(|_| lead))
        .collect::<Vec<_>>();
    let mut skip = vec![false; rows.len()];
    for i in 1..rows.len() {
        if lead
            && rows[i].cells.len() == 1
            && numbers[i].is_some()
            && numbers[i - 1].is_none()
            && !header(i - 1)
            && rows[i].y - rows[i - 1].y < step * 0.75
        {
            numbers[i - 1] = numbers[i].take();
            skip[i] = true;
        }
    }
    let mut out: Vec<String> = vec![];
    for (i, r) in rows.iter().enumerate() {
        if skip[i] {
            continue;
        }
        if i > 0 && !lead {
            let gap = ((r.y - rows[i - 1].y) / step).round() as usize;
            for _ in 1..gap.min(4) {
                out.push(String::new())
            }
        }
        let mut line = String::new();
        if let Some(n) = numbers[i] {
            line = n.to_string();
            line.push(' ');
        }
        let start = line.chars().count();
        for c in body(r) {
            let t = c.text.trim_end();
            if header(i) {
                line += t.trim_start();
                continue;
            }
            let col = start + ((c.bbox[0] - left) / pitch).round().max(0.) as usize;
            let len = line.chars().count();
            if col > len {
                line.extend(std::iter::repeat_n(' ', col - len));
            } else if len > start && !line.ends_with(' ') && !t.starts_with(' ') {
                line.push(' ')
            }
            line += t;
        }
        out.push(line.trim_end().to_owned())
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out.join("\n")
}

/// Find the listings among the given cells of one page. A frame drawn
/// around a listing is not a table, but a ruled divider inside one is.
pub(crate) fn find(cells: &[&Cell], rules: &[[f32; 4]], width: f32) -> Vec<Listing> {
    let cells = cells
        .iter()
        .copied()
        .filter(|c| !c.text.trim().is_empty())
        .collect::<Vec<_>>();
    if !cells.iter().any(|c| named(&c.font)) && cells.len() < 6 {
        return vec![];
    }
    let fixed = fixed(&cells);
    let mono = |c: &Cell| {
        named(&c.font)
            || fixed.contains(&c.font)
                && c.text.chars().filter(char::is_ascii).count() * 10 >= c.text.chars().count() * 9
    };
    if !cells.iter().any(|c| mono(c)) {
        return vec![];
    }
    let rows = rows(&cells, mono, width);
    let mut blocks: Vec<Vec<&Row>> = vec![];
    let mut open: Option<(Vec<&Row>, [f32; 2], f32)> = None;
    for r in &rows {
        if let Some((b, [l, rr], y)) = &mut open {
            let overlap = r.left < *rr && r.right > *l;
            let size = r.size.max(b[0].size);
            // A heavier single line, such as the source path of the next
            // listing, starts a new block.
            let title = r.cells.len() == 1
                && heavy(&r.cells[0].font)
                && !b.last().unwrap().cells.iter().any(|c| heavy(&c.font));
            if r.code && overlap && !title && r.y - *y < size * 4.5 && r.left > *l - size * 6. {
                b.push(r);
                *l = l.min(r.left);
                *rr = rr.max(r.right);
                *y = r.y;
                continue;
            }
            if overlap || !r.code && r.y - *y > size * 4.5 {
                if let Some((b, ..)) = open.take() {
                    blocks.push(b)
                }
            } else if !r.code {
                continue;
            } else {
                if let Some((b, ..)) = open.take() {
                    blocks.push(b)
                }
            }
        }
        if r.code {
            open = Some((vec![r], [r.left, r.right], r.y));
        }
    }
    if let Some((b, ..)) = open.take() {
        blocks.push(b)
    }
    let mut out = vec![];
    for b in blocks {
        let lead = numbered(&b);
        let text = b
            .iter()
            .map(|r| {
                let skip = usize::from(lead && number(r.cells[0]).is_some());
                r.cells[skip..]
                    .iter()
                    .map(|c| c.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>();
        let evidence = text.iter().filter(|t| signs(t)).count();
        let pitch =
            pitch(b.iter().flat_map(|r| r.cells.iter().copied())).unwrap_or(b[0].size * 0.6);
        let enough = match b.len() {
            1 => {
                let t = text[0].trim();
                t.len() >= 12
                    && (t.starts_with("$ ")
                        || [";", "(", ")", "=", "{"]
                            .iter()
                            .filter(|s| t.contains(**s))
                            .count()
                            >= 3)
            }
            2 => evidence >= 1,
            _ => true,
        };
        if !enough || !lead && tabular(&b, pitch) {
            continue;
        }
        let rect = b
            .iter()
            .flat_map(|r| r.cells.iter().map(|c| c.bbox))
            .reduce(figures::union)
            .unwrap();
        // Prose beside the stack in the same column makes it a table
        // column or a margin note, not a listing.
        let mid = width / 2.;
        let [l, t, r, bottom] = rect;
        // A line or two of code between other cells of the same band is
        // a table cell.
        let pad = if b.len() <= 2 { b[0].size * 3. } else { 0. };
        let member = |c: &Cell| {
            b.iter()
                .any(|r| r.cells.iter().any(|m| std::ptr::eq(*m, c)))
        };
        if cells.iter().any(|c| {
            let y = (c.bbox[1] + c.bbox[3]) / 2.;
            !member(c)
                && !(r < mid && c.bbox[0] > mid || l > mid && c.bbox[2] < mid)
                && (!mono(c) && y > t && y < bottom
                    || y > t - pad && y < bottom + pad && (c.bbox[2] < l || c.bbox[0] > r))
        }) {
            continue;
        }
        // A full-height divider between columns makes a ruled table.
        if !lead
            && rules.iter().any(|&[x, y, u, v]| {
                u - x < 1.
                    && x > l + pitch * 2.
                    && x < r - pitch * 2.
                    && v.min(bottom) - y.max(t) > 0.45 * (bottom - t)
            })
        {
            continue;
        }
        out.push(Listing {
            rect,
            text: render(&b),
        })
    }
    out
}

/// Render the cells of a detected code region.
#[cfg(feature = "full")]
pub(crate) fn text(cells: &[&Cell], width: f32) -> String {
    let rows = rows(cells, |_| true, width);
    let refs = rows.iter().collect::<Vec<_>>();
    if refs.is_empty() {
        return String::new();
    }
    render(&refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cell(x: f32, y: f32, t: &str, font: &str) -> Cell {
        Cell {
            text: t.into(),
            font: font.into(),
            hyperlink: None,
            size: 6.4,
            bbox: [x, y, x + 3.84 * t.chars().count() as f32, y + 6.4],
        }
    }
    #[test]
    fn numbered_listing_keeps_indentation() {
        let mono = "ABCDEF+RobotoMono-Regular";
        let mut cells = vec![cell(
            88.,
            50.,
            "Examples: demo/main.c",
            "ABCDEF+RobotoMono-SemiBold",
        )];
        for (i, t) in ["int main() {", "    init();", "", "    return 0;", "}"]
            .iter()
            .enumerate()
        {
            let y = 62. + i as f32 * 10.7;
            cells.push(cell(75., y, &(19 + i).to_string(), mono));
            if !t.is_empty() {
                cells.push(cell(88.76, y, t, mono));
            }
        }
        cells.push(cell(
            70.,
            130.,
            "Plain prose follows the listing.",
            "Roboto",
        ));
        let refs = cells.iter().collect::<Vec<_>>();
        let found = find(&refs, &[], 595.);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].text,
            "Examples: demo/main.c\n19 int main() {\n20     init();\n21\n22     return 0;\n23 }"
        );
    }
    #[test]
    fn indentation_from_position_and_blank_lines() {
        let mono = "Courier";
        let cells = [
            cell(70., 10., "loop:", mono),
            cell(70. + 4. * 3.84, 20.7, "out pins, 1", mono),
            cell(70. + 4. * 3.84, 41.4, "jmp loop", mono),
        ];
        let refs = cells.iter().collect::<Vec<_>>();
        let found = find(&refs, &[], 595.);
        assert_eq!(found[0].text, "loop:\n    out pins, 1\n\n    jmp loop");
    }
    #[test]
    fn prose_and_tables_are_not_listings() {
        let mono = "Courier";
        let mut cells = vec![];
        for i in 0..4 {
            let y = 10. + i as f32 * 10.;
            cells.push(cell(70., y, "GPIO", mono));
            cells.push(cell(150., y, "Input", mono));
            cells.push(cell(250., y, "Pull-up", mono));
        }
        // An inline code word inside a line of prose.
        cells.push(cell(70., 80., "Set the ", "Roboto"));
        cells.push(cell(110., 80., "EN", mono));
        cells.push(cell(120., 80., " bit.", "Roboto"));
        let refs = cells.iter().collect::<Vec<_>>();
        assert!(find(&refs, &[], 595.).is_empty());
    }
    #[test]
    fn equal_advances_identify_a_fixed_pitch_face() {
        let lines = [
            "#include <stdio.h>",
            "int main(void)",
            "{",
            "    puts(\"hello\");",
            "    return 0;",
            "}",
            "static int exit_code;",
            "/* end of file */",
        ];
        let cells = lines
            .iter()
            .enumerate()
            .map(|(i, t)| cell(70., 10. + i as f32 * 9., t, "F12"))
            .collect::<Vec<_>>();
        let refs = cells.iter().collect::<Vec<_>>();
        let found = find(&refs, &[], 595.);
        assert_eq!(found.len(), 1);
        assert!(found[0].text.contains("\n    puts(\"hello\");\n"));
    }
}
