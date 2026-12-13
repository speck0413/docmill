//! Header propagation is deliberately conservative. Require matching table
//! columns and styles, or continuing serial keys at a physical page break.
use super::*;

fn edge(page: &Page, first: bool) -> Option<usize> {
    let mut real = page.blocks.iter().enumerate().filter(|(i, b)| {
        let r = page.bounds[*i];
        !matches!(b, Block::Furniture(..))
            && r[3] > page.height * 0.075
            && r[1] < page.height * 0.92
    });
    let (i, b) = if first {
        real.next()?
    } else {
        real.next_back()?
    };
    matches!(b, Block::Table(_)).then_some(i)
}

fn serial(s: &str) -> Option<(&str, u64)> {
    let prefix = s.trim_end_matches(|c: char| c.is_ascii_digit());
    Some((prefix, s[prefix.len()..].parse().ok()?))
}

fn next_key(a: &str, b: &str) -> bool {
    let (Some((p, a)), Some((q, b))) = (serial(a), serial(b)) else {
        return false;
    };
    p == q && a.checked_add(1) == Some(b)
}

/// Store only rails near a page break. The drawing paths can be released
/// with each canvas, even for a large manual.
pub(super) struct Rails(Vec<[f32; 4]>);

impl Rails {
    pub(super) fn new(c: &Canvas) -> Self {
        Self(
            c.rules
                .iter()
                .copied()
                .filter(|&[x, y, a, b]| {
                    a - x < 1.
                        && b - y >= 7.
                        && (y < c.page.height * 0.2 || b > c.page.height * 0.8)
                })
                .collect(),
        )
    }

    fn positions(&self, [l, t, r, b]: [f32; 4]) -> Vec<f32> {
        let mut xs = self
            .0
            .iter()
            .filter_map(|&[x, y, _, z]| {
                (x >= l - 2.
                    && x <= r + 2.
                    && z <= b + 2.
                    && y >= t - 2.
                    && ((y - t).abs() < 1.8 || (z - b).abs() < 1.8))
                    .then_some(x)
            })
            .collect::<Vec<_>>();
        unique(&mut xs);
        xs
    }
}

fn style(page: &Page, rect: [f32; 4], xs: &[f32]) -> (bool, bool) {
    let cells = page
        .cells
        .iter()
        .filter(|c| figures::inside(rect, c.bbox) && !c.text.trim().is_empty());
    let first = cells
        .clone()
        .map(|c| c.bbox[1])
        .min_by(f32::total_cmp)
        .unwrap_or_default();
    let mut columns = std::collections::BTreeSet::new();
    for c in cells.filter(|c| c.bbox[1] < first + c.size * 0.65) {
        let part = Part::from(c);
        if part.bold {
            columns.insert(xs.partition_point(|x| *x <= part.x + 1.));
        }
    }
    (columns.contains(&1), columns.len() > 1)
}

pub(super) fn carry_headers(pages: &mut [Page], rails: &[Rails]) {
    let mut carried = None;
    for i in 1..pages.len() {
        let inherited = carried.take();
        let (before, after) = pages.split_at_mut(i);
        let (prev, now) = (&before[i - 1], &mut after[0]);
        let (Some(a), Some(b)) = (edge(prev, false), edge(now, true)) else {
            continue;
        };
        let (p, q) = (prev.bounds[a], now.bounds[b]);
        if p[3] < 0.81 * prev.height
            || q[1] > 0.18 * now.height
            || (p[0] - q[0]).abs() > 4.
            || (p[2] - q[2]).abs() > 4.
        {
            continue;
        }
        let xs = rails[i - 1].positions(p);
        let ys = rails[i].positions(q);
        let (first, heading) = style(prev, p, &xs);
        let (_, new_heading) = style(now, q, &ys);
        let (Block::Table(rows), Block::Table(more)) = (&prev.blocks[a], &mut now.blocks[b]) else {
            continue;
        };
        if rows.is_empty()
            || more.len() < 2
            || rows[0].len() < 2
            || rows[0].len() != more[0].len()
            || rows[0] == more[0]
            || !rows[0][0].chars().any(char::is_alphabetic)
        {
            continue;
        }
        let last = rows.len() - 1;
        let sequence = rows.len() >= 3
            && !next_key(&rows[0][0], &rows[1][0])
            && next_key(&rows[last - 1][0], &rows[last][0])
            && next_key(&rows[last][0], &more[0][0])
            && next_key(&more[0][0], &more[1][0]);
        // Require the same internal dividers, not just the page margins.
        // A different styled header starts a new table. A table can itself
        // have inherited its header several pages back.
        let aligned = xs.len() == rows[0].len() + 1
            && xs.len() == ys.len()
            && xs.iter().zip(&ys).all(|(u, v)| (u - v).abs() < 3.8);
        let title = rows[0].iter().all(|v| v == &rows[0][0]);
        let continued = aligned
            && !new_heading
            && rows[0][0] != more[0][0]
            && (heading || first && (title || rows[0].len() == 2) || inherited == Some(a));
        if continued || sequence {
            more.insert(0, rows[0].clone());
            carried = Some(b);
        }
    }
}

#[test]
fn identifier_sequences() {
    assert!(next_key("P09", "P10"));
    assert!(!next_key("P09", "A10"));
    assert!(!next_key("1", "1"));
    assert!(!next_key("18446744073709551615", "0"));
}
