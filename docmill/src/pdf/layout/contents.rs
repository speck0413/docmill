//! Dotted leaders supply a printed record boundary, even in two columns.
//! Preserve the title, hierarchy prefix and folio as one reading-order unit.
use super::*;

/// A leader can be a text string, a series of separate dots or ellipses.
fn leader<'a>(text: impl Iterator<Item = &'a str>) -> bool {
    let mut run = 0;
    for c in text.flat_map(str::chars) {
        match c {
            '.' | '·' => run += 1,
            '…' => run += 3,
            _ if c.is_whitespace() => continue,
            _ => run = 0,
        }
        if run >= 5 {
            return true;
        }
    }
    false
}

pub(super) fn entry(row: &[Part]) -> bool {
    row.last()
        .is_some_and(|p| p.t.trim_end().ends_with(|c: char| c.is_ascii_digit()))
        && leader(row.iter().map(|p| p.t.as_str()))
}

#[cfg(feature = "full")]
pub(super) fn detected(page: &Page) -> bool {
    // Detector regions often classify an entire list as one table.
    let mut ys = Vec::new();
    for p in &page.cells {
        if (leader(std::iter::once(p.text.as_str())) || p.text.trim() == ".")
            && !ys.iter().any(|y: &f32| (*y - p.bbox[1]).abs() < 1.)
        {
            ys.push(p.bbox[1]);
            if ys.len() >= 3 {
                return true;
            }
        }
    }
    false
}

pub(super) fn typography(row: &mut Vec<Part>) {
    if row.len() < 2 {
        return;
    }
    // Ordinary spaces before lowercase words are significant. Rejoin
    // split initials only when a title shares the line with its leaders.
    let toc = leader(row.iter().map(|p| p.t.as_str()));
    let mut i = 0;
    while i + 1 < row.len() {
        let a = &row[i];
        let b = &row[i + 1];
        let letter = |p: &Part| p.t.chars().count() == 1 && p.t.starts_with(char::is_uppercase);
        if !letter(a)
            || (a.size - b.size).abs() > 0.1
            || (a.y - b.y).abs() > a.size * 0.1
            || !(0.0..=a.size * 0.26).contains(&(b.x - a.end))
        {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        if toc && b.t.chars().take_while(|c| c.is_lowercase()).take(2).count() == 2 {
            end += 1;
        } else if letter(b) {
            // Require regular tracking across several glyphs. Isolated
            // initials and groups of subscripted symbols are not words.
            let step = b.x - a.x;
            while end < row.len()
                && letter(&row[end])
                && (row[end].size - a.size).abs() < 0.1
                && (row[end].y - a.y).abs() < a.size * 0.1
                && (row[end].x - row[end - 1].x - step).abs() < a.size * 0.05
                && row[end].x - row[end - 1].end < a.size * 0.26
            {
                end += 1;
            }
            if end - i < 4 {
                end = i + 1
            }
        }
        if end > i + 1 {
            let tail = row.drain(i + 1..end).collect::<Vec<_>>();
            for p in tail {
                row[i].t.push_str(&p.t);
                row[i].end = p.end;
            }
        }
        i += 1;
    }
}

// Return the first column break supported by leaders on *both* sides.
// A gap between the title, leader and folio is internal to one entry.
fn cut(row: &[Part], w: f32) -> Option<usize> {
    (1..row.len()).find(|&j| {
        let p = &row[j];
        (0.39 * w..0.67 * w).contains(&p.x)
            && p.x - row[j - 1].end > p.size * 0.8
            && entry(&row[..j])
            && entry(&row[j..])
    })
}

/// When a long title wraps the first line may have no leaders. Only
/// connect to an unnumbered line with leaders in the same column.
fn append(rows: &mut Vec<Vec<Part>>, row: Vec<Part>) {
    if let Some(prev) = rows.last_mut()
        && !entry(prev)
        && entry(&row)
        && row[0].t.starts_with(char::is_alphabetic)
        && (row[0].y - prev[0].y) < prev[0].size * 1.8
    {
        let mut label = flatten(prev);
        join(&mut label.t, &flatten(&row).t);
        label.bottom = row[0].bottom;
        label.end = row.last().unwrap().end;
        *prev = vec![label];
    } else {
        rows.push(row);
    }
}

pub(super) fn order(
    mut rows: Vec<Vec<Part>>,
    w: f32,
    h: f32,
    rules: &[[f32; 4]],
) -> Vec<Vec<Part>> {
    let gaps = rows
        .iter()
        .filter_map(|r| {
            let j = cut(r, w)?;
            Some((r[j - 1].end, r[j].x))
        })
        .collect::<Vec<_>>();
    let l = gaps.iter().map(|b| b.0).fold(0., f32::max);
    let r = gaps.iter().map(|b| b.1).fold(w, f32::min);
    if gaps.len() < 2 || r <= l {
        return super::order(rows, w, h, rules);
    }
    // Multiple lines with two folios prove a shared gutter. Use that
    // gutter on neighbouring lines, even where a title leaves room
    // for only one or two dots or ends on the next line.
    let x = (l + r) * 0.5;
    let inside = |row: &Vec<Part>| {
        let j = row.partition_point(|p| p.x < x);
        (j == 0 || row[j - 1].end <= x) && (entry(&row[..j]) || entry(&row[j..]))
    };
    let mut result = Vec::new();
    let mut plain = Vec::new();
    let mut left = Vec::new();
    let mut right = Vec::new();
    for mut row in rows.drain(..) {
        if !inside(&row) {
            result.append(&mut left);
            result.append(&mut right);
            plain.push(row);
            continue;
        }
        if !plain.is_empty() {
            result.extend(super::order(std::mem::take(&mut plain), w, h, rules))
        }
        let j = row.partition_point(|p| p.x < x);
        if j < row.len() {
            append(&mut right, row.split_off(j));
        }
        if !row.is_empty() {
            append(&mut left, row);
        }
    }
    result.append(&mut left);
    result.append(&mut right);
    result.extend(super::order(plain, w, h, rules));
    result
}

#[test]
fn leaders_across_runs() {
    assert!(leader(["1. Reading. ", ". . .", ".4"].into_iter()));
    assert!(!leader(["0.25 .. ", "1.5"].into_iter()));
}
