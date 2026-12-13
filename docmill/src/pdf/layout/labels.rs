//! A label is a spatial unit. Keep separate copies at different locations
//! (in particular a bus full of zeroes), and join only adjacent glyphs.
use super::*;
mod links;
mod pairs;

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
                && (p.t.starts_with('=')
                    || a.t.ends_with(['=', ','])
                    || a.t.chars().any(char::is_lowercase)
                    || p.t.chars().any(char::is_lowercase)
                    || a.bold && p.bold
                    || gap < 0.26
                        && a.t.len() >= 4
                        && p.t.len() >= 2
                        && a.t.chars().all(char::is_uppercase));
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
    if (a.t.ends_with('_') || a.t.ends_with('/'))
        && (aligned || (a.end - b.end).abs() < a.size * 0.3)
    {
        return true;
    }
    // A signal name followed by a right-aligned parenthetical at a line
    // break belongs to the signal, even across the row of data bits.
    if a.t.chars().all(char::is_uppercase)
        && b.t.starts_with('(')
        && b.t.ends_with(')')
        && b.t.contains(char::is_lowercase)
        && (a.end - b.end).abs() < a.size * 0.5
    {
        return true;
    }
    if centered
        && a.t.contains('-')
        && a.t.contains(char::is_uppercase)
        && !a.t.contains(char::is_lowercase)
        && b.t.len() >= 4
        && b.t.chars().all(char::is_uppercase)
    {
        return true;
    }
    if centered
        && (b.t == "TYP" && a.t.parse::<f32>().is_ok()
            || a.t.contains(' ') && b.t.len() >= 4 && b.t.chars().all(char::is_uppercase)
            || b.t.starts_with("A/") && a.t.chars().all(|c| c.is_uppercase() && !c.is_ascii()))
    {
        return true;
    }
    // Wrap annotations within their own column, but never join a stack of
    // numeric limits, independent tick labels, pins or bit names.
    (centered || aligned)
        && !a
            .t
            .chars()
            .all(|c| c.is_ascii_digit() || "−-+.,x^".contains(c))
        && (a.t.chars().any(char::is_lowercase) || b.t.chars().any(char::is_lowercase))
        && !b.t.starts_with(|c: char| c.is_ascii_digit())
        && (a.t.len() > 1 && b.t.len() > 1)
        && !(a.t.contains('=') && b.t.contains('='))
        && !(a.t.len() > 25
            && a.t.split_whitespace().next().is_some_and(|s| s.len() <= 3)
            && b.t.len() > 25
            && b.t.split_whitespace().next().is_some_and(|s| s.len() <= 3))
}

// Multiple devices under one caption often have a supply and a return
// at the same horizontal position in each panel. Split only at a whitespace
// gutter near each midpoint so all of a device's pins stay together.
fn device_panels(rows: &[Vec<Part>]) -> Option<Vec<f32>> {
    let top = rows.first()?;
    let bottom = rows.last()?;
    let repeated = |v: &[Part]| {
        v[0].t.len() > 1
            && v[0].t.chars().any(char::is_alphabetic)
            && v.iter().all(|p| p.t == v[0].t)
    };
    if !(2..=6).contains(&top.len())
        || bottom.len() != top.len()
        || rows.len() < 5
        || !repeated(top)
        || !repeated(bottom)
        || top
            .iter()
            .zip(bottom)
            .any(|(a, b)| (a.x + a.end - b.x - b.end).abs() > a.size * 2.)
    {
        return None;
    }
    let mut spans = rows
        .iter()
        .flatten()
        .map(|p| (p.x, p.end))
        .collect::<Vec<_>>();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut right = spans[0].1;
    for (l, r) in spans {
        if l - right > top[0].size * 0.25 {
            gaps.push((right + l) / 2.);
        }
        right = right.max(r);
    }
    top.windows(2)
        .map(|w| {
            let x = (w[0].x + w[0].end + w[1].x + w[1].end) / 4.;
            gaps.iter()
                .copied()
                .filter(|g| (g - x).abs() < (w[1].x - w[0].x) * 0.18)
                .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
        })
        .collect()
}

// Some scales put a signed quantity on the axis baseline, then a
// stacked power-of-two fraction beside it. Require the physical bar,
// aligned numeric operands, and the power, not just stacked numbers.
fn powers(rows: &mut [Vec<Part>], rules: &[Rect]) {
    for i in 1..rows.len().saturating_sub(1) {
        let (before, after) = rows.split_at_mut(i);
        let above = &mut before[i - 1];
        if !above
            .iter()
            .any(|p| p.t.chars().any(|c| c.is_ascii_digit()))
        {
            continue;
        }
        let (middle, after) = after.split_at_mut(1);
        let below = &mut after[0];
        for p in &mut middle[0] {
            if !p.t.starts_with(['+', '−', '-']) || !p.t.chars().any(char::is_alphabetic) {
                continue;
            }
            let size = p.size;
            let Some(&[l, t, r, _]) = rules.iter().find(|&&[x, t, r, b]| {
                (b - t).abs() < 0.5
                    && (t - p.y).abs() < 0.2 * size
                    && (0.0..size).contains(&(x - p.end))
                    && (size..6. * size).contains(&(r - x))
            }) else {
                continue;
            };
            let inside =
                |a: &Part| a.x >= l - 0.5 && a.end <= r + 0.5 && (t - a.y).abs() < 1.8 * size;
            let operand = |row: &[Part]| {
                let runs = row
                    .iter()
                    .filter(|v| inside(v))
                    .cloned()
                    .collect::<Vec<_>>();
                if runs.is_empty() {
                    return None;
                }
                let term = flatten(&runs);
                ((term.x + term.end - l - r).abs() < 0.6 * size
                    && term
                        .t
                        .chars()
                        .all(|c| c.is_ascii_digit() || " +−-.^".contains(c))
                    && term.t.contains('^'))
                .then_some(term)
            };
            if let (Some(num), Some(den)) = (operand(above), operand(below)) {
                p.t += &format!(" ({})/{}", num.t, den.t);
                p.end = r;
                p.top = num.top;
                p.bottom = den.bottom;
                above.retain(|a| !inside(a));
                below.retain(|a| !inside(a));
            }
        }
    }
}

// The producer sometimes paints a whole multi-line annotation, then
// places a small subscript snugly against an earlier letter. Resolve
// that pair before a neighbouring row of pin numbers can take the run.
fn delayed_scripts(parts: impl Iterator<Item = Part>) -> Vec<Part> {
    let mut result: Vec<Part> = vec![];
    for p in parts {
        if p.t.len() <= 6
            && p.t.chars().all(char::is_uppercase)
            && let Some(base) = result.iter_mut().rev().take(8).find(|a| {
                a.t.len() == 1
                    && a.t.starts_with(char::is_alphabetic)
                    && (p.x - a.end).abs() < a.size * 0.08
                    && p.size <= a.size * 0.8
                    && (a.size * 0.18..a.size * 0.6).contains(&(p.y - a.y))
            })
        {
            base.add(&p);
        } else {
            result.push(p)
        }
    }
    result
}

pub(super) fn figure_labels(
    page: &Page,
    rect: Rect,
    rules: &[Rect],
    strokes: &[ink::Segment],
) -> FigureText {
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
        .map(Part::from);
    let mut lines = lines(delayed_scripts(parts));
    powers(&mut lines, rules);
    let mut rows = pairs::callouts(&lines).unwrap_or_else(|| assemble(lines));
    let mut associations = if let Some(cuts) = device_panels(&rows) {
        let mut panels = vec![Vec::new(); cuts.len() + 1];
        for p in rows.into_iter().flatten() {
            panels[cuts.partition_point(|&cut| cut < p.x)].push(p);
        }
        rows = panels;
        vec![]
    } else {
        pairs::adjacent(&mut rows)
    };
    // A verified pin sequence already assigns the terminal text.
    // Do not turn every lead into another link to the package name.
    if !associations.iter().any(|a| a.kind == "pin") {
        associations.extend(links::connect(&rows, rect, rules, strokes));
    }
    let rows = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|p| (sanitize(&p.t), [p.x, p.top, p.end, p.bottom]))
                .collect()
        })
        .collect();
    FigureText { rows, associations }
}

fn assemble(lines: Vec<Vec<Part>>) -> Vec<Vec<Part>> {
    let mut rows: Vec<Vec<Part>> = Vec::new();
    for row in lines {
        let mut current: Vec<Part> = Vec::new();
        for mut p in horizontally_joined(row) {
            p.t = sanitize(&p.t);
            if p.t.is_empty() {
                continue;
            }
            if let Some(prev) = current
                .iter_mut()
                .rev()
                .take(8)
                .chain(rows.iter_mut().rev().take(5).flatten())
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
    rows
}
