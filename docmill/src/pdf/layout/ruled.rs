//! Physical grid boundaries from the PDF painting operators. Coordinates
//! here and in the rest of layout are top-left points on the displayed page.
use super::*;

// Partial horizontal rules delimit independent vertical spans. A wrapped
// label can straddle a boundary in the neighboring column.
fn expand_spans(
    grid: &mut [Vec<String>],
    xs: &[f32],
    bounds: &[f32],
    strokes: &[[f32; 4]],
    vertical: &[[f32; 4]],
    second_heading: bool,
) {
    let ruled = |j: usize, y: f32| {
        vertical
            .iter()
            .any(|[x, t, _, b]| (x - xs[j]).abs() < 1.5 && *t < y && *b > y)
    };
    let mut header = false;
    // In register diagrams the bit row is fully divided, the field row
    // is ruled by field and the access/reset row may have no dividers.
    fn numbered(bits: &[String]) -> bool {
        let start = usize::from(bits[0].parse::<u16>().is_err());
        bits.len() >= start + 4
            && bits[start..].windows(2).all(|w| {
                w[0].parse::<u16>()
                    .ok()
                    .zip(w[1].parse::<u16>().ok())
                    .is_some_and(|(a, b)| b.checked_add(1) == Some(a))
            })
    }
    let bits = numbered(&grid[0]);
    let access =
        bits && grid.len().is_multiple_of(3) && grid.chunks(3).all(|band| numbered(&band[0]));
    for (i, row) in grid.iter_mut().enumerate() {
        let mut y = (bounds[i] + bounds[i + 1]) * 0.5;
        if access && i % 3 == 2 && !(1..row.len()).any(|j| ruled(j, y)) {
            y = (bounds[i - 1] + bounds[i]) * 0.5;
        }
        let mut start = 0;
        for end in 1..=row.len() {
            if end < row.len() && !ruled(end, y) {
                continue;
            }
            let group = &mut row[start..end];
            start = end;
            // Header-only dividers often separate unruled min/typ/max in
            // the body. Do not fill a blank numeric limit from its neighbor.
            let mut values = group.iter().filter(|s| !s.is_empty());
            let Some(value) = values.next() else { continue };
            if group.len() < 2 || values.any(|v| !bits || v != value) {
                continue;
            }
            let t = value.clone();
            if i == 0
                || bits
                || (t.chars().any(char::is_alphabetic)
                    && !t.chars().any(char::is_numeric)
                    && t.len() < 96
                    && (t.to_uppercase() == t
                        || (end - group.len() > 0
                            && !ruled(end - 1, (bounds[0] + bounds[1]) * 0.5))))
            {
                group.fill(t);
            }
        }
    }
    // Some PDFs stroke a background across both header levels.
    // Detect the new internal divider even when the horizontal line
    // traverses the entire table.
    let tier = (1..xs.len() - 1).any(|j| {
        !ruled(j, (bounds[0] + bounds[1]) * 0.5)
            && ruled(j, (bounds[1] + bounds[2]) * 0.5)
            && grid[0][j] == grid[0][j - 1]
            && !grid[0][j].is_empty()
            && !grid[1][j].is_empty()
            && !grid[1][j - 1].is_empty()
    });
    for (j, pair) in xs.windows(2).enumerate() {
        let mid = (pair[0] + pair[1]) * 0.5;
        let mut from = 0;
        for end in 1..=grid.len() {
            if end < grid.len()
                && !strokes
                    .iter()
                    .any(|[x, y, a, _]| *x <= mid && mid <= *a && (*y - bounds[end]).abs() < 1.5)
            {
                if end == 1 {
                    header = true;
                }
                continue;
            }
            let span = &mut grid[from..end];
            from = end;
            if (2..=32).contains(&span.len()) {
                let mut label = String::new();
                for r in span.iter().filter(|r| !r[j].is_empty()) {
                    if !label.is_empty() && (r[j].starts_with(char::is_numeric) || label == r[j]) {
                        label.clear();
                        break;
                    }
                    join(&mut label, &r[j]);
                }
                if !label.is_empty() && label.len() < 200 {
                    for r in span {
                        r[j].clone_from(&label)
                    }
                }
            }
        }
    }
    // Markdown has one header row. Combine only genuine tiers.
    // A single spanner with data directly below it is a title,
    // not a tier over a second row of column names.
    let title = grid[0].iter().all(|v| v == &grid[0][0]);
    if (!title || second_heading)
        && !bits
        && (tier
            || header
                && second_heading
                && grid[0]
                    .iter()
                    .zip(&grid[1])
                    .any(|(a, b)| a == b && !a.is_empty()))
        && grid.len() > 2
        && grid[1].iter().all(|v| !v.starts_with(char::is_numeric))
    {
        let (first, rest) = grid.split_first_mut().unwrap();
        for (a, b) in first.iter_mut().zip(&mut rest[0]) {
            if !b.is_empty() && a != b {
                if !a.is_empty() {
                    a.push_str(" - ")
                }
                a.push_str(b);
            }
            b.clear();
        }
    }
}
pub(super) fn grids(parts: &mut Vec<Part>, rules: &[[f32; 4]], out: &mut Vec<Placed>) {
    // Cluster coincident x positions. Many producers stroke each cell separately.
    let mut vertical: Vec<_> = rules
        .iter()
        .filter(|[x, y, a, b]| a - x < 1. && b - y > 4.)
        .copied()
        .collect();
    vertical.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut hs: Vec<_> = rules
        .iter()
        .filter(|[x, y, a, b]| b - y < 1. && a - x > 3.)
        .copied()
        .collect();
    hs.sort_by_key(|[x, y, ..]| ((y * 2.).round() as i32, *x as i32));
    let mut joined: Vec<[f32; 4]> = vec![];
    for h in hs {
        if let Some(last) = joined.last_mut()
            && (last[1] - h[1]).abs() < 0.6
            && h[0] <= last[2] + 2.
            && h[0] >= last[0] - 2.
        {
            last[2] = last[2].max(h[2])
        } else {
            joined.push(h)
        }
    }
    let mut groups: Vec<(f32, f32, Vec<f32>)> = vec![];
    for &[x, y, a, _] in &joined {
        if a - x < 40. {
            continue;
        }
        if let Some(g) = groups.iter_mut().rev().find(|(l, r, ys)| {
            (x - l).abs() < 3.
                && (a - r).abs() < 3.
                && (y - ys.last().unwrap() < 180.
                    || vertical.iter().any(|[u, t, _, b]| {
                        (u - l).abs() < 4. && *t <= ys.last().unwrap() + 1. && *b >= y - 1.
                    }))
        }) {
            g.2.push(y)
        } else {
            groups.push((x, a, vec![y]))
        }
    }
    // Repeated short segments still form an uninterrupted side. Combine
    // only for connectivity. The original endpoints carry span evidence.
    let mut edges = Vec::<[f32; 4]>::new();
    for group in vertical.chunk_by(|a, b| (a[0] - b[0]).abs() < 0.45) {
        let mut sorted = group.to_vec();
        sorted.sort_by(|a, b| a[1].total_cmp(&b[1]));
        for p in sorted {
            if let Some(last) = edges.last_mut()
                && (last[0] - p[0]).abs() < 0.7
                && p[1] <= last[3] + 0.65
                && p[1] >= last[1] - 0.1
            {
                last[3] = last[3].max(p[3]);
            } else {
                edges.push(p)
            }
        }
    }
    groups.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
    for (left, right, mut ys) in groups {
        unique(&mut ys);
        if ys.len() < 2 {
            continue;
        }
        if let Some((item, rect)) = open_table(parts, &vertical, &ys, left, right) {
            parts.retain(|p| !within(p, rect));
            out.push((ys[0], Block::Table(item), rect));
            continue;
        }
        let ys = row_edges(parts, &vertical, &joined, left, right, ys);
        // Split successive tables where the vertical borders stop.
        let mut start = 0;
        for i in 1..=ys.len() {
            if i < ys.len() {
                let mid = (ys[i - 1] + ys[i]) / 2.;
                if edges.iter().chain(rules).any(|[x, y, a, b]| {
                    a - x < 1.
                        && *x >= left - 2.
                        && *x <= right + 2.
                        && *y <= mid
                        && *b >= mid
                        && (*y <= ys[i - 1] + 1. && *b >= ys[i] - 1.
                            || ((*x - left).abs() < 2. || (*x - right).abs() < 2.)
                                && b - y >= (ys[i] - ys[i - 1]) * 0.75)
                }) {
                    continue;
                }
            }
            let bounds = &ys[start..i];
            start = i;
            if bounds.len() == 2 {
                let rect = [left, bounds[0], right, bounds[1]];
                if let Some(grid) = one_band(parts, &vertical, rect) {
                    parts.retain(|p| !within(p, rect));
                    out.push((bounds[0], Block::Table(grid), rect));
                }
            }
            if bounds.len() < 3 {
                continue;
            }
            let xs = column_edges(parts, rules, &vertical, &joined, left, right, bounds);
            if (3..=65).contains(&xs.len()) {
                read_band(parts, &vertical, &joined, &xs, bounds, out)
            }
        }
    }
}

fn row_edges(
    parts: &[Part],
    vertical: &[[f32; 4]],
    joined: &[[f32; 4]],
    left: f32,
    right: f32,
    mut ys: Vec<f32>,
) -> Vec<f32> {
    let (top, bottom) = (ys[0], *ys.last().unwrap());
    // Keep a nested box (for example a code block) inside its
    // enclosing cell. Partial boundaries must reach a real rail.
    let mut rails = vertical
        .iter()
        .filter_map(|&[x, t, _, b]| {
            (b > top + 3.
                && t < bottom - 3.
                && (b - t > (bottom - top) * 0.25
                    || ys.iter().any(|&y| (y - t).abs() < 1. || (y - b).abs() < 1.)))
            .then_some(x)
        })
        .collect::<Vec<_>>();
    unique(&mut rails);
    // A short horizontal stroke can be a highlight or underline
    // behind inline code. Only admit a partial boundary tied into
    // both sides of the grid by a rail or T-junction.
    let (head_edge, last_edge) = (ys[1], ys[ys.len() - 2]);
    let meets = |x: f32, y: f32| {
        if (x - left).abs() < 2. || (x - right).abs() < 2. {
            return true;
        }
        if !rails.iter().any(|u| (x - u).abs() < 2.) {
            return false;
        }
        let start = vertical.partition_point(|v| v[0] < x - 1.7);
        let mut above = false;
        let mut below = false;
        for &[u, t, _, b] in &vertical[start..] {
            if u > x + 1.7 {
                break;
            }
            if t <= y + 1. && b >= y - 1. {
                above |= t < y - 2.;
                below |= b > y + 2.;
                if above && below
                    || (t - top).abs() < 1. && b >= head_edge - 1.
                    || (b - bottom).abs() < 1. && t <= last_edge + 1.
                {
                    return true;
                }
            }
        }
        false
    };
    for &[x, y, a, _] in joined {
        if y > top
            && y < bottom
            && x >= left - 2.
            && a <= right + 2.
            && a - x > (right - left) * 0.15
            && meets(x, y)
            && meets(a, y)
        {
            ys.push(y)
        }
    }
    unique(&mut ys);
    // A fragmented or open bottom border need not terminate the
    // grid. Look for a common end to both side rails and at least
    // one interior divider, with a populated band just below it.
    let last = ys[ys.len() - 1];
    let edge: Vec<_> = vertical
        .iter()
        .filter(|[x, t, _, b]| {
            *x >= left - 2.
                && *x <= right + 2.
                && *t <= last + 1.
                && *b > last + 4.
                && *b - last < (last - ys[ys.len() - 2]) * 2.5
        })
        .collect();
    if let Some(end) = edge.iter().find(|p| (left - p[0]).abs() < 2.).map(|p| p[3])
        && edge
            .iter()
            .any(|p| (right - p[0]).abs() < 2. && (p[3] - end).abs() < 1.)
        && edge
            .iter()
            .any(|p| p[0] > left + 4. && p[0] < right - 4. && (p[3] - end).abs() < 1.)
        && parts
            .iter()
            .filter(|p| p.x >= left - 1. && p.x < right && p.y > last && p.y < end)
            .count()
            >= 2
    {
        ys.push(end);
    }
    ys
}
fn column_edges(
    parts: &[Part],
    rules: &[[f32; 4]],
    vertical: &[[f32; 4]],
    joined: &[[f32; 4]],
    left: f32,
    right: f32,
    bounds: &[f32],
) -> Vec<f32> {
    let top = bounds[0];
    let bottom = bounds[bounds.len() - 1];
    let mut xs = vec![left, right];
    for col in vertical.chunk_by(|a, b| (a[0] - b[0]).abs() < 1.) {
        let x = col[0][0];
        if x <= left + 3. || x >= right - 3. {
            continue;
        }
        // A series of little boxes can cover much of a column.
        // Their edges do not terminate at actual row boundaries.
        let touches = |y: f32| bounds.iter().any(|&b| (y - b).abs() < 1.05);
        if !col.iter().any(|&[_, y, _, b]| {
            (touches(y) && touches(b)
                || (y - top).abs() < 1. && b > bounds[1] - 1.
                || (b - bottom).abs() < 1. && y < bounds[bounds.len() - 2] + 1.)
                && b > top + 2.
                && y < bottom - 2.
        }) {
            continue;
        }
        let mut intervals: Vec<_> = col
            .iter()
            .map(|[_, y, _, b]| (y.max(top), b.min(bottom)))
            .filter(|(y, b)| b > y)
            .collect();
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut covered = 0.;
        let mut cursor = top;
        for (a, b) in intervals {
            covered += (b - a.max(cursor)).max(0.);
            cursor = cursor.max(b)
        }
        // A short internal divider may split just one parameter
        // into two independently ruled sub-rows. Require multiple
        // labels set against that divider and a T-junction.
        let subcolumn = covered > 20.
            && col.iter().any(|&[_, t, _, b]| {
                t > top
                    && b < bottom
                    && b - t > 20.
                    && joined
                        .iter()
                        .any(|&[l, y, ..]| (l - x).abs() < 1. && y > t + 3. && y < b - 3.)
                    && parts
                        .iter()
                        .filter(|p| p.y > t && p.y < b && (p.x - x - 2.).abs() < 1.2)
                        .take(2)
                        .count()
                        == 2
            });
        if subcolumn
            || covered > (bottom - top) * 0.25
            || col.iter().any(|[_, y, _, b]| {
                *y >= top - 1.
                    && *y < bounds[1] + 1.
                    && *b >= bounds[1] - 1.
                    && (*y <= top + 1. || *b >= bounds[2] - 1.)
                    && *b <= bottom + 1.
            })
        {
            xs.push(x)
        }
    }
    // Some producers omit the symbol/description divider, but
    // stroke the two cells separately along their bottom edges.
    let mut starts = vec![];
    for &[x, y, a, b] in rules {
        if b - y < 1.
            && y > top
            && y < bottom + 1.
            && bounds.iter().any(|&b| (y - b).abs() < 1.3)
            && x > left + 10.
            && x < right - 10.
            && a - x > 20.
            && parts
                .iter()
                .any(|p| p.y > top && p.y < bottom && (p.x - x - 2.).abs() < 1.)
        {
            starts.push(x)
        }
    }
    starts.sort_by(f32::total_cmp);
    for g in starts.chunk_by(|a, b| (a - b).abs() < 1.) {
        if g.len() >= 3
            && !vertical
                .iter()
                .any(|&[x, t, _, b]| (x - g[0]).abs() < 1. && b > top && t < bottom)
            && parts
                .iter()
                .filter(|p| p.y > top && p.y < bottom && (p.x - g[0] - 2.).abs() < 1.)
                .count()
                >= 3
        {
            xs.push(g[0])
        }
    }
    unique(&mut xs);
    xs
}

fn read_band(
    parts: &mut Vec<Part>,
    vertical: &[[f32; 4]],
    joined: &[[f32; 4]],
    xs: &[f32],
    bounds: &[f32],
    out: &mut Vec<Placed>,
) {
    let [left, top, right, bottom] = [xs[0], bounds[0], xs[xs.len() - 1], bounds[bounds.len() - 1]];
    let inside = |p: &Part| p.y >= top && p.y < bottom && p.x >= left - 1. && p.x < right;
    let rows = lines(parts.iter().filter(|p| inside(p)).cloned().collect());
    // A monospaced column is common for identifiers and operands.
    // Prefer a connected grid to the font-based code heuristic.
    // Register maps may print multiple aligned bit rows inside
    // a single ruled band.
    if bounds.len() == 3
        && xs.len() >= 5
        && rows.len() > 2
        && rows.iter().all(|r| compact(r).len() == xs.len() - 1)
    {
        out.push((
            top,
            Block::Table(
                rows.iter()
                    .map(|r| compact(r).iter().map(|p| sanitize(&p.t)).collect())
                    .collect(),
            ),
            [left, top, right, bottom],
        ));
        parts.retain(|p| !inside(p));
        return;
    }
    let second_heading = rows
        .iter()
        .find(|r| r[0].y >= bounds[1] && r[0].y < bounds[2])
        .is_some_and(|r| r.len() >= 2 && r.iter().all(|p| p.bold));
    // A sparse field of construction lines should not allocate a
    // large empty grid. A centred label can cover two positions.
    if rows.iter().map(Vec::len).sum::<usize>() * 6 < (xs.len() - 1) * (bounds.len() - 1) {
        return;
    }
    let mut lists = std::collections::BTreeMap::new();
    let mut grid = vec![vec![String::new(); xs.len() - 1]; bounds.len() - 1];
    for row in rows {
        let ri = bounds.partition_point(|v| *v <= row[0].y) - 1;
        for chunk in row.chunk_by(|a, b| {
            xs.partition_point(|x| *x <= a.x + 1.) == xs.partition_point(|x| *x <= b.x + 1.)
        }) {
            let p = flatten(chunk);
            let col = xs
                .partition_point(|x| *x <= p.x + 1.)
                .saturating_sub(1)
                .min(xs.len() - 2);
            // A centred bit-field label crossing a missing ruling
            // belongs to both positions. Blank, unruled limits on
            // either side of a numeric value must stay blank.
            if col + 1 < xs.len() - 1
                && p.t.chars().any(char::is_alphabetic)
                && p.x < xs[col + 1] - 1.
                && p.end > xs[col + 1] + 1.
                && (p.x + p.end - xs[col] - xs[col + 2]).abs() < 3.
                && !vertical
                    .iter()
                    .any(|&[x, t, _, b]| (x - xs[col + 1]).abs() < 1.5 && t < p.y && b > p.y)
            {
                join(&mut grid[ri][col + 1], &p.t);
            }
            if bounds[ri + 1] - bounds[ri] > p.size * 4. {
                lists
                    .entry((ri, col))
                    .or_insert_with(Vec::new)
                    .push(p.t.clone());
            }
            join(&mut grid[ri][col], &p.t);
        }
    }
    if grid.iter().flatten().filter(|t| !t.is_empty()).count() * 3 < grid.len() * (xs.len() - 1) {
        return;
    }
    expand_spans(&mut grid, xs, bounds, joined, vertical, second_heading);
    for ((i, j), values) in lists.into_iter().rev() {
        if let Some(k) = numbered_start(&values) {
            let keep = 1.max(k);
            grid[i][j] = values[..keep].join(" ");
            let width = xs.len() - 1;
            let extra = values.into_iter().skip(keep).map(|s| {
                let mut row = vec![String::new(); width];
                row[j] = s;
                row
            });
            grid.splice(i + 1..i + 1, extra);
        }
    }
    grid.retain(|r| r.iter().any(|v| !v.is_empty()));
    if grid.len() >= 2
        && grid
            .iter()
            .any(|r| r.iter().filter(|v| !v.is_empty()).count() > 1)
    {
        out.push((top, Block::Table(grid), [left, top, right, bottom]));
        parts.retain(|p| !inside(p))
    }
}

fn within(p: &Part, [l, t, r, b]: [f32; 4]) -> bool {
    p.x >= l - 1. && p.x < r && p.y >= t && p.y < b
}

type Grid = Vec<Vec<String>>;

/// Horizontal rulings alone can delimit a table. Require a distinct header
/// with repeated left edges beneath it. A wrapped value or a spaced pair of
/// operands remains a single cell until the next supported column start.
fn open_table(
    parts: &[Part],
    vertical: &[[f32; 4]],
    ys: &[f32],
    l: f32,
    r: f32,
) -> Option<(Grid, [f32; 4])> {
    if ys.len() < 4 || r - l < 80. {
        return None;
    }
    let (t, b) = (ys[0], *ys.last()?);
    if ys.windows(2).any(|a| a[1] - a[0] < 5. || a[1] - a[0] > 90.)
        || vertical.iter().any(|&[x, y, _, z]| {
            x > l + 1.
                && x < r - 1.
                && y < b
                && z > t
                && (z.min(b) - y.max(t) > (b - t) * 0.2 || (y - t).abs() < 1. && z >= ys[1] - 1.)
        })
    {
        return None;
    }
    let rect = [l, t, r, b];
    let rows = lines(parts.iter().filter(|p| within(p, rect)).cloned().collect());
    let head = compact(rows.first()?);
    if !(2..=32).contains(&head.len())
        || head.iter().any(|p| !p.bold || p.y >= ys[1])
        || rows.len() + 1 < ys.len()
    {
        return None;
    }
    let mut edges = vec![l];
    for c in head.iter().skip(1) {
        let aligned = rows[1..]
            .iter()
            .filter(|row| row.iter().any(|p| (p.x - c.x).abs() < c.size * 0.5))
            .count();
        if aligned * 2 < ys.len() - 1 {
            return None;
        }
        edges.push(c.x - 0.5 * c.size);
    }
    let mut grid = vec![vec![String::new(); head.len()]; ys.len() - 1];
    let column = |p: &Part| edges.partition_point(|&x| x <= p.x + 1.).saturating_sub(1);
    for row in rows {
        let i = ys.partition_point(|&y| y <= row[0].y) - 1;
        for group in row.chunk_by(|a, b| column(a) == column(b)) {
            let j = column(&group[0]);
            join(&mut grid[i][j], &flatten(group).t);
        }
    }
    grid.iter()
        .all(|r| r.iter().any(|s| !s.is_empty()))
        .then_some((grid, rect))
}

/// A run of numbered entries inside one cell must not be fused into a
/// single string. Require a consecutive sequence through the end of the
/// cell so that numeric measurements are not mistaken for list markers.
fn numbered_start(values: &[String]) -> Option<usize> {
    let item = |s: &str| {
        let (n, t) = s.split_once(' ')?;
        if !t.starts_with(char::is_alphabetic) {
            return None;
        }
        n.trim_end_matches(['.', ')']).parse::<u32>().ok()
    };
    let mut i = values.len().checked_sub(1)?;
    let mut n = item(&values[i])?;
    while i > 0 && n > 0 && item(&values[i - 1]) == Some(n - 1) {
        n -= 1;
        i -= 1
    }
    (values.len() - i >= 4).then_some(i)
}

fn one_band(parts: &[Part], vertical: &[[f32; 4]], rect: [f32; 4]) -> Option<Grid> {
    let [l, t, r, b] = rect;
    let mut xs = vertical
        .iter()
        .filter_map(|&[x, a, _, z]| {
            ((a - t).abs() < 1.5 && (z - b).abs() < 1.5 && x >= l - 1.5 && x <= r + 1.5)
                .then_some(x)
        })
        .collect::<Vec<_>>();
    unique(&mut xs);
    if !(3..=32).contains(&xs.len()) || xs[0] > l + 2. || *xs.last()? < r - 2. {
        return None;
    }
    let rows = lines(parts.iter().filter(|p| within(p, rect)).cloned().collect());
    let mut g = Vec::new();
    for row in &rows {
        let mut cells = vec![String::new(); xs.len() - 1];
        let column = |p: &Part| {
            xs.partition_point(|&x| x <= p.x + 1.)
                .saturating_sub(1)
                .min(xs.len() - 2)
        };
        for chunk in row.chunk_by(|a, b| column(a) == column(b)) {
            cells[column(&chunk[0])] = flatten(chunk).t;
        }
        g.push(cells)
    }
    // An isolated header at a page break can be the entire first fragment.
    if g.len() == 1
        && rows[0][0].bold
        && g[0].iter().all(|v| !v.is_empty())
        && b - t < 2.8 * rows[0][0].size
    {
        return Some(g);
    }
    if g.len() < 4 {
        return None;
    }
    let j = g[0].iter().position(|v| !v.is_empty())?;
    let seq = g.iter().map(|a| a[j].clone()).collect::<Vec<_>>();
    (numbered_start(&seq) == Some(0)).then_some(g)
}
