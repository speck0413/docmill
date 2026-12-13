use super::*;
#[derive(Clone)]
struct Part {
    x: f32,
    end: f32,
    y: f32,
    size: f32,
    bold: bool,
    mono: bool,
    link: Option<String>,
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
            mono: f.contains("mono") || f.contains("courier") || f.contains("consolas"),
            bold: f.contains("bold") || f.contains("black") || f.contains("heavy"),
            t: c.text.clone(),
            link: c.hyperlink.clone(),
        }
    }
    fn add(&mut self, b: &Self) {
        if b.x - self.end > self.size * 0.14 && !self.t.ends_with(' ') && !b.t.starts_with(' ') {
            self.t.push(' ')
        }
        self.bold &= b.bold;
        self.mono &= b.mono;
        if self.link != b.link {
            self.link = None
        }
        self.t += &b.t;
        self.end = self.end.max(b.end);
        self.size = self.size.max(b.size)
    }
}
fn sanitize(t: &str) -> String {
    words(t)
        .replace(['–', '—', '−'], "-")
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
    } else if !s.is_empty() {
        s.push(' ')
    }
    s.push_str(t);
}
fn lines(mut parts: Vec<Part>) -> Vec<Vec<Part>> {
    parts.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut rows: Vec<Vec<Part>> = vec![];
    for p in parts {
        if let Some(r) = rows.last_mut()
            && (p.y - r[0].y).abs() < p.size.max(r[0].size) * 0.48
        {
            r.push(p)
        } else {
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
type Placed = (f32, Block);
fn unique(coords: &mut Vec<f32>) {
    coords.sort_by(f32::total_cmp);
    coords.dedup_by(|a, b| (*a - *b).abs() < 2.)
}
// Join fragmented strokes before looking for parallel row boundaries.
// A table needs at least two populated columns and two populated rows.
fn expand_spans(grid: &mut [Vec<String>], xs: &[f32], bounds: &[f32], strokes: &[[f32; 4]]) {
    // Repeat a single centered value where a partial horizontal line leaves
    // the column open. Never infer through another occupied cell.
    for (j, pair) in xs.windows(2).enumerate() {
        let mid = (pair[0] + pair[1]) * 0.5;
        let mut from = 0;
        for end in 1..=grid.len() {
            if end < grid.len()
                && !strokes
                    .iter()
                    .any(|[x, y, a, _]| *x <= mid && mid <= *a && (*y - bounds[end]).abs() < 1.5)
            {
                continue;
            }
            let span = &mut grid[from..end];
            from = end;
            if span.len() > 1 && span.len() <= 24 {
                let mut values = span.iter().map(|row| &row[j]).filter(|v| !v.is_empty());
                if let Some(t) = values.next()
                    && values.next().is_none()
                    && t.len() < 96
                {
                    let t = t.clone();
                    for r in span {
                        r[j].clone_from(&t)
                    }
                }
            }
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
            (x - l).abs() < 3. && (a - r).abs() < 3. && y - ys.last().unwrap() < 180.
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
                    && a - x > (right - left) * 0.22
                {
                    ys.push(y)
                }
            }
        }
        unique(&mut ys);
        if ys.len() < 3 {
            continue;
        }
        // Split successive tables where the vertical borders stop.
        let mut start = 0;
        for i in 1..=ys.len() {
            if i < ys.len() {
                let mid = (ys[i - 1] + ys[i]) / 2.;
                if rules.iter().any(|[x, y, a, b]| {
                    a - x < 1. && *x >= left - 2. && *x <= right + 2. && *y <= mid && *b >= mid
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
                if covered > (bottom - top) * 0.25
                    || col
                        .iter()
                        .any(|[_, y, _, b]| *y <= top + 1. && *b >= bounds[1] - 1.)
                {
                    xs.push(x)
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
                    join(&mut grid[ri][col], &p.t);
                }
            }
            if grid.iter().flatten().filter(|t| !t.is_empty()).count() * 3
                < grid.len() * (xs.len() - 1)
            {
                continue;
            }
            expand_spans(&mut grid, &xs, bounds, &joined);
            grid.retain(|r| r.iter().any(|v| !v.is_empty()));
            if grid.len() >= 2
                && grid
                    .iter()
                    .any(|r| r.iter().filter(|v| !v.is_empty()).count() > 1)
            {
                out.push((top, Block::Table(grid)));
                parts.retain(|p| !inside(p))
            }
        }
    }
}
fn order(rows: Vec<Vec<Part>>, width: f32) -> Vec<Vec<Part>> {
    let mid = width / 2.;
    let mut out = vec![];
    let mut left = vec![];
    let mut right = vec![];
    fn drain(out: &mut Vec<Vec<Part>>, left: &mut Vec<Vec<Part>>, right: &mut Vec<Vec<Part>>) {
        let prose =
            |rs: &Vec<Vec<Part>>| rs.iter().filter(|r| flatten(r).t.len() > 25).count() >= 3;
        if !(prose(left) && prose(right)) {
            left.append(right);
            left.sort_by(|a, b| a[0].y.total_cmp(&b[0].y));
            let mut joined: Vec<Vec<Part>> = vec![];
            for row in left.drain(..) {
                if let Some(prev) = joined.last_mut()
                    && (prev[0].y - row[0].y).abs() < 1.
                {
                    prev.extend(row)
                } else {
                    joined.push(row)
                }
            }
            out.append(&mut joined);
        } else {
            out.append(left);
            out.append(right)
        }
    }
    for r in rows {
        if r.iter().any(|p| p.x < mid - 2. && p.end > mid + 2.) {
            drain(&mut out, &mut left, &mut right);
            out.push(r)
        } else {
            let k = r.partition_point(|p| p.x < mid);
            if k > 0 {
                left.push(r[..k].to_vec())
            }
            if k < r.len() {
                right.push(r[k..].to_vec())
            }
        }
    }
    drain(&mut out, &mut left, &mut right);
    out
}
fn marker(t: &str) -> Option<(&str, &str)> {
    let (first, rest) = t.split_once(' ')?;
    if matches!(first, "-" | "•" | "▪" | "◦" | "●" | "‣" | "·") {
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
fn flow(rows: Vec<Vec<Part>>, base: f32, out: &mut Vec<Block>) {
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
                && rows[end]
                    .iter()
                    .zip(row)
                    .all(|(a, b)| (a.x - b.x).abs() < 3. || (a.end - b.end).abs() < 3.)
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
                i = end;
                prev = None;
                continue;
            }
        }
        let p = flatten(row);
        i += 1;
        let near = prev.as_ref().is_some_and(|q| {
            p.y > q.y
                && p.y - q.y < q.size.max(p.size) * 1.65
                && (p.size - q.size).abs() < 1.
                && (p.x - q.x).abs() < base * 2.5
        });
        let mut t = escape(&p.t);
        if let Some(link) = &p.link {
            t = format!(
                "[{t}]({})",
                link.replace(' ', "%20")
                    .replace(')', "%29")
                    .replace('(', "%28")
            )
        }
        let caption = ["Table ", "Figure ", "Fig. "].iter().any(|s| {
            p.t.strip_prefix(s)
                .is_some_and(|s| s.starts_with(char::is_numeric))
        });
        let heading = !p.t.contains(".....")
            && (p.size > base * 1.32
                || p.bold
                    && (p.size > base * 1.08
                        || p.size >= base * 0.98
                            && p.t.len() < 90
                            && p.t.chars().any(char::is_alphabetic)
                            && row.len() == 1
                            && !p.t.ends_with(':')));
        if caption && !(heading && p.t.split_whitespace().count() == 2) {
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
        } else if near && let Some(Block::Text(s) | Block::List { text: s, .. }) = out.last_mut() {
            join(s, &t)
        } else {
            out.push(Block::Text(t))
        }
        prev = Some(p)
    }
}
pub(super) fn assemble(d: &mut Document, cs: Vec<Canvas>, pdf: Option<&RenderPdf>) {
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
    for mut c in cs {
        #[cfg(feature = "full")]
        if let Some(pdf) = pdf
            && learned::assemble(d, &mut c, pdf, base)
        {
            d.pages.push(c.page);
            continue;
        }
        let mut placed = figures::extract(d, &mut c, pdf);
        let mut page = c.page;
        placed.extend(c.pics.into_iter().map(|(r, b)| (r[1], b)));
        let mut parts: Vec<_> = page
            .cells
            .iter()
            .filter(|cell| {
                let y = cell.bbox[1] / page.height;
                if c.regions.iter().any(|r| figures::inside(*r, cell.bbox)) {
                    return false;
                }
                !cell.text.trim().is_empty()
                    && ((0.078..0.92).contains(&y)
                        || !margins
                            .get(&signature(cell, y))
                            .is_some_and(|n| *n >= 3 && n * 5 > count))
            })
            .map(Part::from)
            .collect();
        grids(&mut parts, &c.rules, &mut placed);
        placed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut rows = lines(parts).into_iter().map(|r| compact(&r)).peekable();
        for (y, b) in placed {
            let mut band = vec![];
            while let Some(r) = rows.next_if(|r| r[0].y < y) {
                band.push(r)
            }
            flow(order(band, page.width), base, &mut page.blocks);
            page.blocks.push(b)
        }
        flow(order(rows.collect(), page.width), base, &mut page.blocks);
        d.pages.push(page)
    }
    compact_assets(d);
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
            let mut a = old[*i].take().expect("unique PDF asset per paint");
            *i = d.assets.len();
            a.path = format!("{}_assets/image_{:06}.png", d.name, *i);
            d.assets.push(a);
        }
    }
}

#[cfg(feature = "full")]
mod learned;
