pub(super) mod captions;
mod continuations;
mod equations;
mod labels;
pub(super) use equations::equation_fractions;
mod reading;
use super::*;
#[cfg(feature = "full")]
pub(super) use learned::prepare;
#[derive(Clone)]
struct Part {
    x: f32,
    end: f32,
    y: f32,
    size: f32,
    top: f32,
    bottom: f32,
    bold: bool,
    mono: bool,
    t: String,
}
impl Part {
    fn from(c: &Cell) -> Self {
        let [x, top, end, bottom] = c.bbox;
        let f = c.font.to_ascii_lowercase();
        Self {
            x,
            end,
            y: (top + bottom) / 2.,
            size: c.size,
            top,
            bottom,
            mono: f.contains("mono") || f.contains("courier") || f.contains("consolas"),
            bold: f.contains("bold") || f.contains("black") || f.contains("heavy"),
            t: if c.text.is_ascii() {
                c.text.clone()
            } else {
                text::symbols(&c.text)
            },
        }
    }
    fn script(&self, b: &Self) -> bool {
        b.size < self.size * 0.92
            && (b.y - self.y).abs() > self.size * 0.12
            && (b.x - self.end).abs() < self.size * 0.22
    }
    fn add(&mut self, b: &Self) {
        if self.script(b) {
            if b.y < self.y
                && self.t.ends_with(|c: char| c.is_ascii_digit())
                && b.t.chars().all(|c| c.is_ascii_digit())
                && !b.t.is_empty()
            {
                self.t.push('^');
            }
        } else if b.x - self.end > self.size.max(b.size) * 0.14
            && !self.t.ends_with(' ')
            && !b.t.starts_with(' ')
        {
            self.t.push(' ')
        }
        self.top = self.top.min(b.top);
        self.bottom = self.bottom.max(b.bottom);
        if !self.script(b) {
            self.bold &= b.bold;
            self.mono &= b.mono;
        }

        self.t += &b.t;
        self.end = self.end.max(b.end);
        self.size = self.size.max(b.size)
    }
}
fn sanitize(t: &str) -> String {
    words(t)
        .replace('ﬁ', "fi")
        .replace('ﬂ', "fl")
        .replace('ﬀ', "ff")
        .replace('ﬃ', "ffi")
        .replace('ﬄ', "ffl")
        .replace('\u{ad}', "")
}
fn join(s: &mut String, t: &str) {
    let last = s.split_whitespace().next_back().unwrap_or("");
    if let Some(stem) = last.strip_suffix('-')
        && stem.chars().count() > 1
        && stem.ends_with(char::is_lowercase)
        && t.starts_with(char::is_alphabetic)
    {
        s.pop();
    } else if !s.is_empty() && !last.ends_with(['-', '/']) {
        s.push(' ')
    }
    s.push_str(t);
}
fn lines(parts: Vec<Part>) -> Vec<Vec<Part>> {
    // When the text stream paints a script immediately after its base,
    // attach it before rows in adjacent columns compete for tiny runs.
    let mut attached: Vec<Part> = Vec::with_capacity(parts.len());
    for p in parts {
        if let Some(prev) = attached.last_mut()
            && (prev.script(&p)
                && (p.y - prev.y).abs()
                    < prev.size * if captions::note(&p.t) { 0.85 } else { 0.65 }
                && !prev.t.ends_with(char::is_whitespace)
                && !p.t.starts_with(char::is_whitespace)
                || matches!(p.t.as_str(), "µ" | "Ω")
                    && (prev.end - p.x).abs() < prev.size * 0.1
                    && (p.y - prev.y).abs() < prev.size * 0.3)
        {
            prev.add(&p);
        } else {
            attached.push(p);
        }
    }
    let mut parts = attached;
    parts.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut rows: Vec<Vec<Part>> = vec![];
    // A raised footnote or a fraction can be the first run encountered.
    // Track the main type size and centre rather than its small neighbour.
    let mut anchor = (0., 0.);
    for p in parts {
        if let Some(r) = rows.last_mut()
            && (p.y - anchor.0).abs() < p.size.max(anchor.1) * 0.52
        {
            if p.size > anchor.1 {
                anchor = (p.y, p.size);
            }
            r.push(p)
        } else {
            anchor = (p.y, p.size);
            rows.push(vec![p])
        }
    }
    for r in &mut rows {
        r.sort_by(|a, b| a.x.total_cmp(&b.x));
        r.dedup_by(|a, b| (a.x - b.x).abs() < 0.5 && a.t == b.t);
    }
    rows
}
fn compact(row: &[Part]) -> Vec<Part> {
    let mut result: Vec<Part> = vec![];
    for p in row {
        if let Some(a) = result.last_mut()
            && (p.x - a.end < a.size * 0.8 || matches!(a.t.trim(), "•" | "–" | "▪" | "◦"))
        {
            a.add(p)
        } else {
            result.push(p.clone())
        }
    }
    result
}
fn flatten(r: &[Part]) -> Part {
    let mut a = r[0].clone();
    for p in &r[1..] {
        a.add(p)
    }
    a.t = sanitize(&a.t);
    a
}
type Placed = (f32, Block, [f32; 4]);
fn unique(coords: &mut Vec<f32>) {
    coords.sort_by(f32::total_cmp);
    coords.dedup_by(|a, b| (*a - *b).abs() < 2.)
}
// Partial horizontal rules delimit independent vertical spans. A wrapped
// label can straddle a boundary in the neighboring column.
fn expand_spans(
    grid: &mut [Vec<String>],
    xs: &[f32],
    bounds: &[f32],
    strokes: &[[f32; 4]],
    vertical: &[[f32; 4]],
) {
    let ruled = |j: usize, y: f32| {
        vertical
            .iter()
            .any(|[x, t, _, b]| (x - xs[j]).abs() < 1.5 && *t < y && *b > y)
    };
    let mut header = false;
    // In register diagrams the bit row is fully divided, the field row
    // is ruled by field and the access/reset row may have no dividers.
    let bits = grid.len().is_multiple_of(3)
        && grid.as_chunks::<3>().0.iter().all(|band| {
            band[0].len() >= 4
                && band[0].windows(2).all(|w| {
                    w[0].parse::<u16>()
                        .ok()
                        .zip(w[1].parse::<u16>().ok())
                        .is_some_and(|(a, b)| b.checked_add(1) == Some(a))
                })
        });
    for (i, row) in grid.iter_mut().enumerate() {
        let mut y = (bounds[i] + bounds[i + 1]) * 0.5;
        if bits && i % 3 == 2 && !(1..row.len()).any(|j| ruled(j, y)) {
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
            if group.len() < 2 || group.iter().filter(|s| !s.is_empty()).count() != 1 {
                continue;
            }
            let t = group.iter().find(|s| !s.is_empty()).unwrap().clone();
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
    if (tier
        || header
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
fn grids(parts: &mut Vec<Part>, rules: &[[f32; 4]], out: &mut Vec<Placed>) {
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
    groups.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
    for (left, right, mut ys) in groups {
        if ys.len() >= 2 {
            let (top, bottom) = (ys[0], *ys.last().unwrap());
            for &[x, y, a, _] in &joined {
                if y > top
                    && y < bottom
                    && x >= left - 2.
                    && a <= right + 2.
                    && a - x > (right - left) * 0.15
                    && (x - left < 4. || right - a < 4. || a - x > (right - left) * 0.22)
                {
                    ys.push(y)
                }
            }
        }
        unique(&mut ys);
        if ys.len() < 3 {
            continue;
        }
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
        // Split successive tables where the vertical borders stop.
        let mut start = 0;
        for i in 1..=ys.len() {
            if i < ys.len() {
                let mid = (ys[i - 1] + ys[i]) / 2.;
                if rules.iter().any(|[x, y, a, b]| {
                    a - x < 1.
                        && *x >= left - 2.
                        && *x <= right + 2.
                        && *y <= mid
                        && *b >= mid
                        && ((*x - left).abs() < 2.
                            || (*x - right).abs() < 2.
                            || (*y <= ys[i - 1] + 1. && *b >= ys[i] - 1.))
                }) {
                    continue;
                }
            }
            let bounds = &ys[start..i];
            start = i;
            if bounds.len() < 3 {
                continue;
            }
            let top = bounds[0];
            let bottom = bounds[bounds.len() - 1];
            let mut xs = vec![left, right];
            for col in vertical.chunk_by(|a, b| (a[0] - b[0]).abs() < 1.) {
                let x = col[0][0];
                if x <= left + 3. || x >= right - 3. {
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
            if xs.len() < 3 || xs.len() > 64 {
                continue;
            }
            let inside = |p: &Part| p.y >= top && p.y < bottom && p.x >= left - 1. && p.x < right;
            let rows = lines(parts.iter().filter(|p| inside(p)).cloned().collect());
            if rows.len() >= 3
                && rows.iter().filter(|r| r.iter().any(|p| p.mono)).count() * 2 > rows.len()
                && xs.len() == 3
            {
                out.push((
                    top,
                    Block::Code(
                        String::new(),
                        rows.iter()
                            .map(|r| flatten(r).t)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    [left, top, right, bottom],
                ));
                parts.retain(|p| !inside(p));
                continue;
            }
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
                continue;
            }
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
                        && !vertical.iter().any(|&[x, t, _, b]| {
                            (x - xs[col + 1]).abs() < 1.5 && t < p.y && b > p.y
                        })
                    {
                        join(&mut grid[ri][col + 1], &p.t);
                    }
                    join(&mut grid[ri][col], &p.t);
                }
            }
            if grid.iter().flatten().filter(|t| !t.is_empty()).count() * 3
                < grid.len() * (xs.len() - 1)
            {
                continue;
            }
            expand_spans(&mut grid, &xs, bounds, &joined, &vertical);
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
    }
}
// Build line groups before graph traversal. An isolated wide space can
// belong to an aligned table. Repeated long runs on both sides of a
// gutter are stronger evidence for independent columns.
fn order(rows: Vec<Vec<Part>>, width: f32, height: f32, rules: &[[f32; 4]]) -> Vec<Vec<Part>> {
    let mut gutters = vec![];
    for r in &rows {
        for pair in r.windows(2) {
            if pair[0].t.len() > 25
                && pair[1].t.len() > 25
                && pair[1].x - pair[0].end > width * 0.025
            {
                gutters.push((pair[0].end, pair[1].x));
            }
        }
    }
    let gutter = gutters
        .iter()
        .map(|&(_, x)| x - 2.)
        .max_by_key(|&x| gutters.iter().filter(|&&(l, r)| l < x && x < r).count())
        .filter(|&x| gutters.iter().filter(|&&(l, r)| l < x && x < r).count() >= 3);
    let mut groups: Vec<(Vec<Vec<Part>>, [f32; 4])> = vec![];
    for mut r in rows {
        let cut = gutter.map_or(r.len(), |x| r.partition_point(|p| p.x < x));
        let right = if cut > 0 && cut < r.len() && r[cut - 1].end < gutter.unwrap() {
            r.split_off(cut)
        } else {
            vec![]
        };
        for line in [r, right] {
            if line.is_empty() {
                continue;
            }
            let p = &line[0];
            let bounds = [
                p.x,
                p.y - p.size * 0.4,
                line.last().unwrap().end,
                p.y + p.size * 0.4,
            ];
            if let Some((group, rect)) = groups.iter_mut().rev().take(3).find(|(_, b)| {
                (p.x - b[0]).abs() < 3.
                    && bounds[1] >= b[3] - 1.
                    && bounds[1] - b[3] < p.size
                    && gutter.is_none_or(|x| (b[2] < x) == (bounds[2] < x))
            }) {
                *rect = figures::union(*rect, bounds);
                group.push(line);
            } else {
                groups.push((vec![line], bounds))
            }
        }
    }
    let boxes = groups.iter().map(|v| v.1).collect::<Vec<_>>();
    reading::order(&boxes, width, height, rules)
        .into_iter()
        .flat_map(|i| std::mem::take(&mut groups[i].0))
        .collect()
}
fn marker(t: &str) -> Option<(&str, &str)> {
    let (first, rest) = t.split_once(' ')?;
    if matches!(first, "-" | "•" | "–" | "▪" | "◦" | "●" | "‣" | "·") {
        return Some(("-", rest));
    }
    if first.len() < 6
        && first
            .strip_suffix(['.', ')'])
            .is_some_and(|s| s.parse::<u16>().is_ok())
    {
        return Some((first, rest));
    }
    None
}
fn extent(rows: &[Vec<Part>]) -> [f32; 4] {
    rows.iter()
        .flatten()
        .map(|p| [p.x, p.y - p.size / 2., p.end, p.y + p.size / 2.])
        .reduce(figures::union)
        .unwrap_or_default()
}
fn flow(rows: Vec<Vec<Part>>, base: f32, out: &mut Vec<Block>, bounds: &mut Vec<[f32; 4]>) {
    let mut i = 0;
    let mut prev: Option<Part> = None;
    while i < rows.len() {
        let row = &rows[i];
        let mut end = i + 1;
        if row.iter().all(|p| p.mono) {
            while end < rows.len()
                && rows[end].iter().all(|p| p.mono)
                && rows[end][0].y > rows[end - 1][0].y
                && rows[end][0].y - rows[end - 1][0].y < base * 2.5
            {
                end += 1
            }
            if end - i >= 3 {
                out.push(Block::Code(
                    String::new(),
                    rows[i..end]
                        .iter()
                        .map(|r| flatten(r).t)
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
                bounds.push(extent(&rows[i..end]));
                i = end;
                prev = None;
                continue;
            }
            end = i + 1;
        }
        if row.len() >= 2 && row.len() < 32 && !row[0].t.starts_with('•') {
            while end < rows.len()
                && rows[end].len() == row.len()
                && rows[end][0].y > rows[end - 1][0].y
                && rows[end][0].y - rows[end - 1][0].y < base * 3.
                && rows[end].iter().zip(row).all(|(a, b)| {
                    (a.x - b.x).abs() < 3.
                        || (a.end - b.end).abs() < 3.
                        || (a.x + a.end - b.x - b.end).abs() < 6.
                })
            {
                end += 1
            }
            if end - i >= 3 {
                out.push(Block::Table(
                    rows[i..end]
                        .iter()
                        .map(|r| r.iter().map(|v| sanitize(&v.t)).collect())
                        .collect(),
                ));
                bounds.push(extent(&rows[i..end]));
                i = end;
                prev = None;
                continue;
            }
        }
        // Separate identifiers printed on the opposite side of a plate
        // from its heading, even when the baselines coincide.
        if row.len() == 2
            && row[0].bold
            && row[1].bold
            && row[0].size >= base
            && row[1].x - row[0].end > base * 8.
            && row[0].t.chars().any(|c| c.is_ascii_digit())
            && row[0].t.chars().all(|c| c.is_alphanumeric() || c == '-')
        {
            for part in row {
                out.push(Block::Text(sanitize(&part.t)));
                bounds.push([part.x, part.top, part.end, part.bottom]);
            }
            i += 1;
            prev = None;
            continue;
        }
        let p = flatten(row);
        i += 1;
        let near = prev.as_ref().is_some_and(|q| {
            p.y > q.y
                && p.y - q.y < q.size.max(p.size) * 1.65
                && (p.size - q.size).abs() < 1.
                && (p.x - q.x).abs()
                    < base
                        * if matches!(out.last(), Some(Block::Footnote(_))) {
                            3.
                        } else {
                            2.5
                        }
        });
        let t = p.t.clone();
        let old = out.len();
        let caption = captions::numbered(&p.t)
            && !(near && !p.bold && p.t.len() > 80 && matches!(out.last(), Some(Block::Text(_))));
        let subsection = p.t.split_once(' ').is_some_and(|(id, title)| {
            let id = id.trim_end_matches('.');
            id.matches('.').count() >= 2
                && id.split('.').all(|v| v.parse::<u16>().is_ok())
                && title.starts_with(char::is_alphabetic)
        });
        let heading = !p.t.contains(".....")
            && (p.size > base * 1.32
                || p.bold
                    && (p.size > base * 1.08
                        || subsection && p.size >= base * 0.85
                        || p.size >= base * 0.98
                            && p.t.len() < 90
                            && p.t.chars().any(char::is_alphabetic)
                            && row.len() == 1
                            && !p.t.ends_with(':')));
        if caption {
            out.push(Block::Caption(t))
        } else if heading {
            if let Some(Block::Heading(_, s)) = out.last_mut()
                && prev.as_ref().is_some_and(|q| {
                    (p.size - q.size).abs() < 0.2 && p.y > q.y && p.y - q.y < p.size * 1.4
                })
            {
                join(s, &t)
            } else {
                out.push(Block::Heading(2, t))
            }
        } else if let Some((m, v)) = marker(&t) {
            out.push(Block::List {
                depth: 0,
                marker: m.into(),
                text: v.into(),
            })
        } else if captions::note(&t)
            && matches!(out.last(), Some(Block::Table(_) | Block::Footnote(_)))
        {
            out.push(Block::Footnote(t))
        } else if near
            && let Some(Block::Text(s) | Block::Footnote(s) | Block::List { text: s, .. }) =
                out.last_mut()
        {
            join(s, &t)
        } else {
            out.push(Block::Text(t))
        }
        let rect = extent(std::slice::from_ref(row));
        if old == out.len()
            && let Some(last) = bounds.last_mut()
        {
            *last = figures::union(*last, rect)
        } else {
            bounds.push(rect)
        }
        prev = Some(p)
    }
}
// Where two section headings start on a common baseline, a figure or
// table in one column must not interrupt the other column. Establish the
// column boundaries before compacting text runs onto lines.
fn columns(page: &mut Page, parts: Vec<Part>, placed: Vec<Placed>, rules: &[[f32; 4]], base: f32) {
    let w = page.width;
    let mid = w / 2.;
    let titles = parts
        .iter()
        .filter(|p| p.bold && p.size > base * 1.05 && p.t.len() >= 5 && p.y < page.height * 0.4)
        .take(32)
        .collect::<Vec<_>>();
    let start = titles
        .iter()
        .filter(|p| {
            p.x < w * 0.25
                && p.end < mid
                && titles.iter().any(|q| {
                    q.x > mid
                        && q.x < w * 0.6
                        && (p.y - q.y).abs() < 1.
                        && (p.size - q.size).abs() < 1.
                })
        })
        .map(|p| p.top - 1.)
        .min_by(f32::total_cmp);
    if let Some(start) = start {
        let end = parts
            .iter()
            .filter(|p| p.top > start && p.x < mid && p.end > mid)
            .map(|p| p.top)
            .chain(
                placed
                    .iter()
                    .filter(|(_, _, b)| b[1] > start && b[0] < mid && b[2] > mid)
                    .map(|(_, _, b)| b[1]),
            )
            .fold(page.height, f32::min);
        let column = |x: f32, y: f32| {
            if y < start {
                0
            } else if y >= end {
                3
            } else if x < mid {
                1
            } else {
                2
            }
        };
        if end - start > page.height * 0.2
            && [1, 2].into_iter().all(|i| {
                parts
                    .iter()
                    .filter(|p| column(p.x, p.y) == i && p.t.len() >= 4)
                    .take(8)
                    .count()
                    == 8
            })
        {
            let mut segments: [(Vec<Part>, Vec<Placed>); 4] = Default::default();
            for p in parts {
                segments[column(p.x, p.y)].0.push(p)
            }
            for item in placed {
                segments[column(item.2[0], item.2[1])].1.push(item)
            }
            for (text, art) in segments {
                banded(page, text, art, rules, base)
            }
            return;
        }
    }
    banded(page, parts, placed, rules, base)
}
fn banded(
    page: &mut Page,
    parts: Vec<Part>,
    mut placed: Vec<Placed>,
    rules: &[[f32; 4]],
    base: f32,
) {
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rows = lines(parts).into_iter().map(|r| compact(&r)).peekable();
    for (y, b, rect) in placed {
        let mut band = vec![];
        while let Some(r) = rows.next_if(|r| r[0].y < y) {
            band.push(r)
        }
        flow(
            order(band, page.width, page.height, rules),
            base,
            &mut page.blocks,
            &mut page.bounds,
        );
        page.bounds.push(rect);
        page.blocks.push(b)
    }
    flow(
        order(rows.collect(), page.width, page.height, rules),
        base,
        &mut page.blocks,
        &mut page.bounds,
    );
}

// Derive list nesting from the actual marker positions. A new text
// block, heading, or table resets the stack.
fn indents(page: &mut Page) {
    let mut stack: Vec<f32> = vec![];
    for (block, b) in page.blocks.iter_mut().zip(&page.bounds) {
        if let Block::List { depth, .. } = block {
            let x = b[0];
            while stack.len() > 1 && stack.last().is_some_and(|&l| x < l - 5.) {
                stack.pop();
            }
            if stack.last().is_none_or(|&l| x > l + 7.) && stack.len() < 10 {
                stack.push(x)
            }
            *depth = stack.len() - 1;
        } else {
            stack.clear()
        }
    }
}
// A picture's labels need the native linework and the layout's
// assembled math. Resolve them once before restoring raw PDF cells.
fn finish_page(d: &mut Document, mut page: Page, rules: &[[f32; 4]]) {
    captions::combine(&mut page);
    indents(&mut page);
    if !d.strict_docling
        && let Some(n) = page.number
    {
        for (i, (b, &rect)) in page.blocks.iter().zip(&page.bounds).enumerate() {
            if matches!(b, Block::Picture(_) | Block::MissingPicture) {
                let rows = labels::figure_labels(&page, rect, rules);
                if !rows.is_empty() {
                    d.pdf_labels.insert((n, i), rows);
                }
            }
        }
    }
    d.pages.push(page);
}

pub(super) fn assemble(
    d: &mut Document,
    mut cs: Vec<Canvas>,
    pdf: Option<&RenderPdf>,
    options: &Options,
) -> anyhow::Result<()> {
    let mut sizes = HashMap::new();
    let mut margins = HashMap::new();
    let signature = |cell: &Cell, y: f32| {
        (
            (y * 200.).round() as i32,
            cell.text
                .chars()
                .filter(|c| !c.is_ascii_digit())
                .collect::<String>(),
        )
    };
    for c in &cs {
        let mut seen = std::collections::HashSet::new();
        for cell in &c.page.cells {
            *sizes.entry(cell.size.round() as i32).or_insert(0usize) += cell.text.len();
            let y = cell.bbox[1] / c.page.height;
            if !(0.078..0.92).contains(&y) {
                seen.insert(signature(cell, y));
            }
        }
        for v in seen {
            *margins.entry(v).or_insert(0usize) += 1
        }
    }
    let base = sizes
        .into_iter()
        .max_by_key(|(k, v)| (*v, *k))
        .map_or(10., |(k, _)| k as f32)
        .max(1.);
    let count = cs.len();
    // A running chapter title can vary across the book. Near the outer
    // edge, repeated placement in a section is sufficient evidence.
    let running = |cell: &Cell, height: f32| {
        let y = cell.bbox[1] / height;
        !(0.078..0.92).contains(&y)
            && margins
                .get(&signature(cell, y))
                .is_some_and(|&n| n >= 3 && (n * 5 > count || n >= 5 && !(0.06..0.94).contains(&y)))
    };
    // Keep the host callback on the caller's thread in source order. Bound
    // speculative work during parallel inference and stop between pages.
    for batch in cs.chunks_mut(12) {
        options.check_cancelled()?;
        #[cfg(feature = "full")]
        if let Some(pdf) = pdf {
            heron::infer(pdf, batch, options)?;
        }
        for canvas in batch {
            options.check_cancelled()?;
            let mut c = std::mem::take(canvas);
            let panels = figures::panels::find(&c);
            #[cfg(feature = "full")]
            if let Some(pdf) = pdf
                && panels.is_none()
                && learned::assemble(d, &mut c, pdf, base)
            {
                // The detector may absorb a running header into the edge
                // of a logo. Record that text as furniture so it is not
                // duplicated in the picture's native labels.
                learned::running_text(&mut c.page, running);
                finish_page(d, c.page, &c.rules);
                options.completed(d.pages.len(), count)?;
                continue;
            }
            let mut placed = figures::extract(d, &mut c, pdf, panels);
            let mut page = c.page;
            placed.extend(c.pics.into_iter().map(|(r, b)| (r[1], b, r)));
            for cell in &page.cells {
                if running(cell, page.height) {
                    page.blocks.push(Block::Furniture(
                        cell.bbox[1] < page.height / 2.,
                        cell.text.clone(),
                    ));
                    page.bounds.push(cell.bbox);
                }
            }
            let mut parts: Vec<_> = page
                .cells
                .iter()
                .filter(|cell| {
                    !cell.text.trim().is_empty()
                        && !running(cell, page.height)
                        && !c.regions.iter().any(|r| figures::inside(*r, cell.bbox))
                })
                .map(Part::from)
                .collect();
            let (art, rules): (Vec<_>, Vec<_>) = c
                .rules
                .into_iter()
                .partition(|s| c.regions.iter().any(|&r| figures::inside(r, *s)));
            grids(&mut parts, &rules, &mut placed);
            columns(&mut page, parts, placed, &rules, base);
            finish_page(d, page, &art);
            options.completed(d.pages.len(), count)?;
        }
    }
    continuations::carry_headers(&mut d.pages);
    if !d.strict_docling {
        for page in d.pages.iter_mut().filter(|p| p.no_text) {
            let n = page.number.expect("PDF page");
            page.blocks
                .push(Block::Text(format!("[Page {n} has no text layer]")));
            page.bounds.push([0., 0., page.width, page.height]);
        }
    }
    compact_assets(d);
    Ok(())
}

// An embedded bitmap can become part of a rendered composite. Only publish
// assets that are still referenced, with contiguous identifiers in page order.
fn compact_assets(d: &mut Document) {
    let mut old = std::mem::take(&mut d.assets)
        .into_iter()
        .map(Some)
        .collect::<Vec<_>>();
    for b in d.pages.iter_mut().flat_map(|p| &mut p.blocks) {
        if let Block::Picture(i) = b {
            let a = old[*i].take().expect("unique PDF asset per paint");
            *i = d.assets.len();
            d.assets.push(a);
        }
    }
}

#[cfg(feature = "full")]
mod learned;

#[cfg(test)]
mod grid_tests {
    use super::*;
    fn at(x: f32, y: f32, t: &str) -> Part {
        Part {
            x,
            end: x + 8.,
            y,
            size: 8.,
            top: y - 4.,
            bottom: y + 4.,
            bold: false,
            mono: false,

            t: t.into(),
        }
    }
    #[test]
    fn spans_and_blank_limits() {
        let rules = [
            [0., 0., 180., 0.],
            [0., 20., 180., 20.],
            [60., 40., 180., 40.],
            [0., 60., 180., 60.],
            [0., 0., 0., 60.],
            [60., 0., 60., 60.],
            [120., 20., 120., 60.],
            [180., 0., 180., 60.],
        ];
        let mut p = vec![
            at(5., 10., "Signal"),
            at(110., 10., "Limits"),
            at(5., 32., "Input"),
            at(5., 45., "voltage"),
            at(70., 30., "-3"),
            at(130., 50., "+5"),
        ];
        let mut out = vec![];
        grids(&mut p, &rules, &mut out);
        let Block::Table(g) = &out[0].1 else { panic!() };
        assert_eq!(g[0], ["Signal", "Limits", "Limits"]);
        assert_eq!(g[1], ["Input voltage", "-3", ""]);
        assert_eq!(g[2], ["Input voltage", "", "+5"]);
    }
}
