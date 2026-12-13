//! Header propagation is deliberately conservative. Require matching table
//! geometry *and* a continuing sequence of row keys at a physical page break.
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

pub(super) fn carry_headers(pages: &mut [Page]) {
    for i in 1..pages.len() {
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
        let (Block::Table(rows), Block::Table(more)) = (&prev.blocks[a], &mut now.blocks[b]) else {
            continue;
        };
        if rows.len() < 3
            || more.len() < 2
            || rows[0].len() < 2
            || rows[0].len() != more[0].len()
            || rows[0] == more[0]
        {
            continue;
        }
        let last = rows.len() - 1;
        if rows[0][0].chars().any(char::is_alphabetic)
            && !next_key(&rows[0][0], &rows[1][0])
            && next_key(&rows[last - 1][0], &rows[last][0])
            && next_key(&rows[last][0], &more[0][0])
            && next_key(&more[0][0], &more[1][0])
        {
            more.insert(0, rows[0].clone());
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
