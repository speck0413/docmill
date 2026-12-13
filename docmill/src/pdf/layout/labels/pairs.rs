//! Reading order within diagrams whose labels have matching keys.
//! Keep both source items and both bounding boxes, even for tiny pin numbers.
use super::{Association, Part};

/// A row of large symbols above staggered callouts. Require one aligned
/// description per symbol. This rules out ordinary titles and plot axes.
pub(super) fn callouts(rows: &[Vec<Part>]) -> Option<Vec<Vec<Part>>> {
    let (top, rest) = rows.split_first()?;
    if !(3..=16).contains(&rest.len()) || top.len() < 3 || rest.iter().any(|r| r.len() != 1) {
        return None;
    }
    let mut keys = top.clone();
    // A PDF run may cover the prefix and the first digit separated by
    // thin space. Use the repeated digit width and inter-digit gap.
    if top.len() + 1 == rest.len()
        && let Some((prefix, digit)) = top[0].t.split_once('\u{2009}')
        && !prefix.is_empty()
        && digit.len() == 1
        && digit.starts_with(|c: char| c.is_ascii_digit())
        && top[1..]
            .iter()
            .all(|p| p.t.len() == 1 && p.t.starts_with(|c: char| c.is_ascii_digit()))
    {
        let mut v = top[0].clone();
        v.t = digit.into();
        v.x = v.end - (top[1].end - top[1].x);
        keys[0].end = v.x - (top[1].x - top[0].end).max(0.);
        if keys[0].end <= keys[0].x || v.end <= v.x {
            return None;
        }
        keys[0].t = prefix.into();
        keys.insert(1, v);
    }
    if keys.len() != rest.len() {
        return None;
    }
    let mut notes = rest.iter().map(|r| &r[0]).collect::<Vec<_>>();
    notes.sort_by(|a, b| a.x.total_cmp(&b.x));
    keys.into_iter()
        .zip(notes)
        .map(|(key, note)| {
            (key.size > note.size * 1.8
                && key.t.len() <= 6
                && note.t.contains(' ')
                && ((key.x + key.end) * 0.5 - note.x).abs() < note.size * 0.6)
                .then(|| vec![key, note.clone()])
        })
        .collect()
}

type Pair = (usize, usize);

pub(super) fn signal(t: &str) -> bool {
    !t.contains(char::is_whitespace)
        && t.len() <= 32
        && (t.chars().any(char::is_uppercase) && !t.contains(char::is_lowercase)
            || t.contains('.') && t.chars().all(|c| c.is_alphabetic() || c == '.'))
}

fn pin_gap(p: &Part, q: &Part) -> Option<f32> {
    if !signal(&q.t) || (q.size - p.size).abs() > p.size * 0.4 {
        return None;
    }
    let em = p.size.max(q.size);
    let dx = (p.x + p.end - q.x - q.end).abs() * 0.5;
    let dy = (p.y - q.y).abs();
    // Compare the nearest ends, including for vertical terminal names
    // whose centres move with the number of letters.
    let vertical = (q.end - q.x - q.size).abs() < 0.1 && q.bottom - q.top > q.size * 1.1;
    let (gap, offset) = if vertical || dx < dy && dx < em * 0.75 {
        ((p.top - q.bottom).max(q.top - p.bottom), dx)
    } else {
        ((p.x - q.end).max(q.x - p.end), dy)
    };
    (gap >= -em * 0.15 && gap < em * 5.5 && offset < em * 1.1).then(|| gap.hypot(offset * 2.))
}

fn pins(parts: &[&Part]) -> Vec<Pair> {
    let mut nums = parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.t.parse::<usize>().ok().map(|v| (v, i)))
        .collect::<Vec<_>>();
    nums.sort_unstable();
    let Some(&(count, _)) = nums.last() else {
        return vec![];
    };
    if !(4..=256).contains(&count) || !nums.len().is_multiple_of(count) {
        return vec![];
    }
    let copies = nums.len() / count;
    // Require complete consecutive pin sets. Multiple packages in a
    // circuit may repeat the same numbers. Match locally and never
    // assign the same text child to two different terminals.
    for (k, &(v, i)) in nums.iter().enumerate() {
        let p = parts[i];
        if v != k / copies + 1
            || !nums.iter().any(|&(u, j)| {
                let q = parts[j];
                u != v
                    && (p.y - q.y).abs() > p.size
                    && ((p.x + p.end - q.x - q.end).abs() < p.size * 1.3
                        || (p.x - q.x).abs() < p.size * 0.4
                        || (p.end - q.end).abs() < p.size * 0.4)
            })
        {
            return vec![];
        }
    }
    let mut pairs = Vec::new();
    for (_, i) in nums {
        let Some((j, _)) = parts
            .iter()
            .enumerate()
            .filter_map(|(j, q)| pin_gap(parts[i], q).map(|d| (j, d)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            return vec![];
        };
        if pairs.iter().any(|&(_, id)| id == j) {
            return vec![];
        }
        pairs.push((i, j))
    }
    pairs
}

/// A short reference designator and an engineering value. Require the
/// corresponding unit, otherwise an adjacent supply or clock annotation
/// can win over a component on the next line.
fn compatible(name: &str, value: &str) -> bool {
    let Some((prefix, tail)) = name.split_at_checked(1) else {
        return false;
    };
    if tail.is_empty()
        || tail.len() > 10
        || !tail
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return false;
    }
    let Some(unit) = value.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | ' ')))
    else {
        return false;
    };
    if unit == 0 || !value.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let units = &value[unit..];
    let suffix = units
        .strip_prefix(['p', 'n', 'µ', 'μ', 'u', 'm', 'k', 'K', 'M', 'G'])
        .unwrap_or(units);
    matches!(
        (prefix, suffix),
        ("R", "Ω" | "Ω" | "ohm" | "ohms" | "R") | ("C", "F") | ("L", "H")
    )
}

fn component_gap(a: &Part, b: &Part) -> Option<f32> {
    if !compatible(&a.t, &b.t) || (a.size - b.size).abs() > a.size * 0.38 {
        return None;
    }
    let dx = (b.x - a.end) / a.size;
    let dy = (b.y - a.y) / a.size;
    let align = (a.x - b.x)
        .abs()
        .min((a.x + a.end - b.x - b.end).abs() * 0.5)
        / a.size;
    if (0.0..3.5).contains(&dx) && dy.abs() < 0.55 {
        Some(dx.hypot(dy))
    } else if (0.75..3.2).contains(&dy) && align < 0.8 {
        Some(align.hypot(dy))
    } else {
        None
    }
}

/// A component name can be followed by a value in a smaller column,
/// competing with another component at the very same height.
pub(super) fn adjacent(rows: &mut Vec<Vec<Part>>) -> Vec<Association> {
    let parts = rows.iter().flatten().collect::<Vec<_>>();
    if parts.len() > 512 {
        return vec![];
    }
    let mut pairs = pins(&parts);
    let num_pins = pairs.len();
    for (i, a) in parts.iter().enumerate() {
        if pairs.iter().any(|&(key, value)| i == key || i == value) {
            continue;
        }
        if a.t.starts_with(['C', 'R', 'L'])
            && let Some((j, _)) = parts
                .iter()
                .enumerate()
                .filter_map(|(j, b)| component_gap(a, b).map(|d| (j, d)))
                .filter(|&(j, _)| !pairs.iter().any(|&(key, value)| j == key || j == value))
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            pairs.push((i, j));
            continue;
        }
        if !a.t.contains(' ')
            || !a.t.starts_with(char::is_uppercase)
            || !a.t.contains(char::is_lowercase)
        {
            continue;
        }
        if let Some((j, _)) = parts
            .iter()
            .enumerate()
            .skip(i + 1)
            .take(12)
            .find(|(j, b)| {
                let gap = (b.top - a.bottom) / a.size;
                b.t.starts_with(|c: char| c.is_ascii_digit())
                    && b.t.ends_with(char::is_alphabetic)
                    && (0.0..1.0).contains(&gap)
                    && (a.x + a.end - b.x - b.end).abs() < a.size * 3.
                    && !pairs.iter().any(|&(_, id)| id == *j)
            })
        {
            pairs.push((i, j));
        }
    }
    if pairs.is_empty() {
        return vec![];
    }
    let mut next = vec![None; parts.len()];
    let mut skip = vec![false; parts.len()];
    for (k, (i, j)) in pairs.into_iter().enumerate() {
        let kind = if k < num_pins { "pin" } else { "component" };
        next[i] = Some((kind, parts[j].clone()));
        skip[j] = true;
    }
    let mut index = 0;
    let mut ordinal = 0;
    let mut links = Vec::new();
    for row in rows.iter_mut() {
        let mut new = Vec::new();
        for p in row.drain(..) {
            if !skip[index] {
                new.push(p);
                if let Some((kind, other)) = next[index].take() {
                    links.push(Association::new(kind, [ordinal, ordinal + 1]));
                    new.push(other);
                    ordinal += 1;
                }
                ordinal += 1;
            }
            index += 1;
        }
        *row = new;
    }
    rows.retain(|row| !row.is_empty());
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(t: &str, x: f32, top: f32, bottom: f32) -> Part {
        Part {
            t: t.into(),
            x,
            end: x + 8.,
            y: (top + bottom) / 2.,
            top,
            bottom,
            size: 8.,
            bold: false,
            mono: false,
        }
    }

    #[test]
    fn component_needs_a_compatible_unit_and_may_be_above_the_value() {
        let mut r = vec![
            vec![label("R1", 5., 10., 18.), label("100 nF", 16., 10., 18.)],
            vec![label("20 kΩ", 6., 26., 34.)],
        ];
        let links = adjacent(&mut r);
        assert_eq!(links, [Association::new("component", [0, 1])]);
        assert_eq!(r[0][1].t, "20 kΩ");
        assert_eq!(r[0][2].t, "100 nF");
    }

    #[test]
    fn rotated_names_use_nearest_end_and_require_a_complete_pinout() {
        let mut rows = vec![
            vec![label("IRQ", 10., 15., 35.), label("CLOCK", 21., 1., 35.)],
            vec![label("4", 10., 40., 48.), label("3", 21., 40., 48.)],
            vec![label("1", 10., 62., 70.), label("2", 21., 62., 70.)],
            vec![label("RESET", 10., 75., 112.), label("EN", 21., 75., 89.)],
        ];
        let mut incomplete = rows.clone();
        incomplete[0].pop();
        adjacent(&mut incomplete);
        assert_eq!(incomplete.len(), 4);
        assert_eq!(incomplete[1][1].t, "3");
        adjacent(&mut rows);
        let text = rows
            .iter()
            .map(|row| row.iter().map(|p| p.t.as_str()).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(
            text,
            [["4", "IRQ", "3", "CLOCK"], ["1", "RESET", "2", "EN"]]
        );
    }
}
