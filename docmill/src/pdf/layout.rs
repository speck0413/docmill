pub(super) mod captions;
mod contents;
mod equations;
mod labels;
pub(super) mod listing;
pub(super) use equations::equation_fractions;
mod reading;
use super::*;
#[cfg(feature = "ml")]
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
            && !(self.mono
                && b.mono
                && b.t.starts_with('.')
                && b.t
                    .chars()
                    .nth(1)
                    .is_some_and(|c| c.is_alphabetic() || c == '_')
                && b.x - self.end < self.size * 0.45)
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
fn ideograph(c: char) -> bool {
    matches!(c,'\u{3041}'..='\u{30ff}'|'\u{3400}'..='\u{4dbf}'|'\u{4e00}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{20000}'..='\u{323af}')
}
fn join(s: &mut String, t: &str) {
    if s.ends_with(ideograph) && t.starts_with(ideograph) {
        s.push_str(t);
        return;
    }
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
        contents::typography(r);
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
mod ruled;
use ruled::grids;

// Inspect the native linework before regions compete for cells.
pub(super) fn native_tables(c: &Canvas) -> Vec<Placed> {
    if c.rules.is_empty() {
        return Vec::new();
    }
    let mut parts = c
        .page
        .cells
        .iter()
        .filter(|p| !p.text.trim().is_empty())
        .map(Part::from)
        .collect();
    let mut placed = Vec::new();
    grids(&mut parts, &c.rules, &mut placed);
    placed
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
        if contents::entry(row) {
            out.push(Block::Text(flatten(row).t));
            bounds.push(extent(&rows[i..end]));
            prev = None;
            i = end;
            continue;
        }
        let enumerated = |row: &[Part]| {
            row[0]
                .t
                .strip_suffix(['.', ')'])
                .is_some_and(|v| v.parse::<u16>().is_ok())
        };
        if row.len() >= 2 && row.len() < 32 && !row[0].t.starts_with('•') && !enumerated(row) {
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
fn paired_headings(page: &Page, parts: &[Part], base: f32) -> Option<f32> {
    let w = page.width;
    let mid = w * 0.5;
    let titles = parts
        .iter()
        .filter(|p| p.bold && p.size > base * 1.05 && p.t.len() >= 5 && p.y < page.height * 0.4)
        .take(32)
        .collect::<Vec<_>>();
    titles
        .iter()
        .filter(|p| {
            p.x < w * 0.25
                && p.end < mid
                && titles.iter().any(|q| {
                    q.x > mid
                        && q.x < w * 0.6
                        && (p.y - q.y).abs() < p.size * 0.4
                        && (p.size - q.size).abs() < 1.
                })
        })
        .map(|p| p.top - 1.)
        .min_by(f32::total_cmp)
}
fn columns(page: &mut Page, parts: Vec<Part>, placed: Vec<Placed>, rules: &[[f32; 4]], base: f32) {
    let w = page.width;
    let mid = w / 2.;
    let start = paired_headings(page, &parts, base);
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
            contents::order(band, page.width, page.height, rules),
            base,
            &mut page.blocks,
            &mut page.bounds,
        );
        page.bounds.push(rect);
        page.blocks.push(b)
    }
    flow(
        contents::order(rows.collect(), page.width, page.height, rules),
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
fn finish_page(d: &mut Document, mut page: Page, rules: &[[f32; 4]], strokes: &[ink::Segment]) {
    captions::combine(&mut page);
    indents(&mut page);
    if !d.strict_docling
        && let Some(n) = page.number
    {
        for (i, (b, &rect)) in page.blocks.iter().zip(&page.bounds).enumerate() {
            // A scanned page's own picture: its recognized text is the
            // page's body, not labels of the picture.
            let scan = page.ocr
                && !page.no_text
                && (rect[2] - rect[0]) * (rect[3] - rect[1]) >= page.width * page.height * 0.6;
            if matches!(b, Block::Picture(_) | Block::MissingPicture) && !scan {
                let rows = labels::figure_labels(&page, rect, rules, strokes);
                if !rows.rows.is_empty() {
                    d.pdf_labels.insert((n, i), rows);
                }
            }
        }
    }
    d.pages.push(page);
}

fn pad([l, t, r, b]: [f32; 4], m: f32) -> [f32; 4] {
    [l - m, t - m, r + m, b + m]
}
/// The whole of `inner` lies inside `outer`.
fn enclosed(outer: [f32; 4], inner: [f32; 4]) -> bool {
    inner[0] >= outer[0] && inner[1] >= outer[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}
fn ink(t: &str) -> usize {
    t.chars().filter(|c| !c.is_whitespace()).count()
}

// Group the cells of the page margins into printed phrases: cells on one
// line separated by less than about an em. Each phrase carries its height
// bin and its text without digits or spaces, like a cell signature.
fn phrases(page: &Page, edge: impl Fn(&Cell, f32) -> bool) -> Vec<(Vec<usize>, (i32, String))> {
    let mut lines: Vec<Vec<usize>> = vec![];
    let mut order: Vec<usize> = (0..page.cells.len())
        .filter(|&i| edge(&page.cells[i], page.height) && ink(&page.cells[i].text) > 0)
        .collect();
    order.sort_by(|&a, &b| page.cells[a].bbox[1].total_cmp(&page.cells[b].bbox[1]));
    for i in order {
        let [_, t, _, b] = page.cells[i].bbox;
        let line = lines.iter_mut().find(|l| {
            let [_, lt, _, lb] = page.cells[l[0]].bbox;
            let h = (b - t).min(lb - lt).max(0.1);
            ((t + b) - (lt + lb)).abs() / 2. < h * 0.5
        });
        match line {
            Some(l) => l.push(i),
            None => lines.push(vec![i]),
        }
    }
    let mut out = vec![];
    for mut l in lines {
        l.sort_by(|&a, &b| page.cells[a].bbox[0].total_cmp(&page.cells[b].bbox[0]));
        let mut phrase: Vec<usize> = vec![];
        let mut end = f32::NEG_INFINITY;
        for i in l {
            let c = &page.cells[i];
            if !phrase.is_empty() && c.bbox[0] - end > c.size.max(1.) * 1.2 {
                out.push(std::mem::take(&mut phrase));
            }
            end = end.max(c.bbox[2]);
            phrase.push(i);
        }
        out.push(phrase);
    }
    out.into_iter()
        .map(|p| {
            let top = p
                .iter()
                .map(|&i| page.cells[i].bbox[1])
                .fold(f32::INFINITY, f32::min);
            let text = p
                .iter()
                .flat_map(|&i| page.cells[i].text.chars())
                .filter(|c| !c.is_whitespace() && !c.is_ascii_digit())
                .collect::<String>();
            (p, ((top / page.height * 200.).round() as i32, text))
        })
        .collect()
}

pub(super) fn assemble(
    d: &mut Document,
    mut cs: Vec<Canvas>,
    pdf: Option<&RenderPdf>,
    options: &Options,
) -> anyhow::Result<()> {
    // The layout model reads rendered pages. Without it, or without a
    // renderer, the heuristic layout gives the default build's output.
    #[cfg(feature = "ml")]
    let use_model = pdf.is_some() && heron::model().is_ok();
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
    let edge = |cell: &Cell, height: f32| !(0.078..0.92).contains(&(cell.bbox[1] / height));
    let mut repeated = HashMap::new();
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
        let seen: std::collections::HashSet<_> =
            phrases(&c.page, edge).into_iter().map(|(_, s)| s).collect();
        for v in seen {
            *repeated.entry(v).or_insert(0usize) += 1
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
    let repeats =
        |n: usize, y: f32| n >= 3 && (n * 5 > count || n >= 5 && !(0.06..0.94).contains(&y));
    let running = |cell: &Cell, height: f32| {
        let y = cell.bbox[1] / height;
        !(0.078..0.92).contains(&y)
            && margins
                .get(&signature(cell, y))
                .is_some_and(|&n| repeats(n, y))
    };
    // Keep the host callback on the caller's thread in source order. Bound
    // speculative work during parallel inference and stop between pages.
    for batch in cs.chunks_mut(12) {
        options.check_cancelled()?;
        #[cfg(feature = "ml")]
        if use_model && let Some(pdf) = pdf {
            heron::infer(pdf, batch, options)?;
        }
        for canvas in batch {
            options.check_cancelled()?;
            let mut c = std::mem::take(canvas);
            // Repeated margins identify normal running matter. On an
            // isolated page a link below a long footer rule is enough.
            // Do not suppress links in ordinary paragraphs or table cells.
            let divider = c
                .rules
                .iter()
                .filter(|&&[l, t, r, b]| {
                    b - t < 1. && r - l > c.page.width * 0.6 && t > c.page.height * 0.89
                })
                .map(|r| r[1])
                .min_by(f32::total_cmp)
                .unwrap_or(f32::INFINITY);
            // Words repeated at the same height are running matter only
            // when their printed phrase repeats too, or they make up most
            // of it. Common words of a body line at the top or bottom of
            // the text block stay in the body.
            let mut quiet = std::collections::HashSet::new();
            for (cells, sig) in phrases(&c.page, edge) {
                let y = sig.0 as f32 / 200.;
                if repeated.get(&sig).is_some_and(|&n| repeats(n, y)) {
                    continue;
                }
                // Weigh letters: leaders, numbers and signs recur anywhere.
                let weight = |i: &usize| {
                    c.page.cells[*i]
                        .text
                        .chars()
                        .filter(|c| c.is_alphabetic())
                        .count()
                };
                let total: usize = cells.iter().map(weight).sum();
                let echoed: usize = cells
                    .iter()
                    .filter(|&&i| running(&c.page.cells[i], c.page.height))
                    .map(weight)
                    .sum();
                if echoed * 2 < total {
                    quiet.extend(
                        cells
                            .into_iter()
                            .map(|i| c.page.cells[i].bbox.map(f32::to_bits)),
                    );
                }
            }
            let running = |cell: &Cell, height: f32| {
                running(cell, height) && !quiet.contains(&cell.bbox.map(f32::to_bits))
                    || cell.hyperlink.is_some()
                        && cell.bbox[1] > divider
                        && cell.bbox[1] > height * 0.92
                        && cell.size <= base * 1.1
            };
            let mut crops = figures::Crops::new(pdf, &c.page);
            if pdf.is_some() {
                figures::images::consolidate(&mut c);
            }
            let panels: Option<figures::vectors::Regions> = figures::panels::find(&c)
                .map(|v| v.into_iter().map(|(i, r)| (Some(i), r)).collect());
            // Vector heuristics locate drawings from linework alone. With a
            // layout model they only add drawings the model did not see:
            // its boxes decide wherever both found something.
            let vectors = panels
                .is_none()
                .then(|| figures::vectors::find(&c))
                .flatten();
            #[cfg(feature = "ml")]
            if use_model && panels.is_none() {
                let words = std::mem::take(&mut c.words);
                c.page.cells.extend(words);
            }
            #[cfg(feature = "ml")]
            if use_model
                && panels.is_none()
                && learned::assemble(d, &mut c, &mut crops, base, running, vectors.as_deref())
            {
                finish_page(d, c.page, &c.rules, &c.strokes);
                options.laid_out(d.pages.len(), count)?;
                continue;
            }
            let mut placed = figures::extract(d, &mut c, &mut crops, panels.or(vectors));
            crops.remaining(d, &mut c);
            let mut page = c.page;
            page.cells.extend(c.words);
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
                        && !c
                            .regions
                            .iter()
                            .chain(&c.recognized)
                            .any(|r| figures::inside(*r, cell.bbox))
                })
                .map(Part::from)
                .collect();
            let (art, mut rules): (Vec<_>, Vec<_>) = c
                .rules
                .into_iter()
                .partition(|s| c.regions.iter().any(|&r| figures::inside(r, *s)));
            let eligible = page
                .cells
                .iter()
                .filter(|cell| {
                    !running(cell, page.height)
                        && !c
                            .regions
                            .iter()
                            .chain(&c.recognized)
                            .any(|r| figures::inside(*r, cell.bbox))
                })
                .collect::<Vec<_>>();
            for l in listing::find(&eligible, &rules, page.width) {
                parts.retain(|p| !figures::inside(l.rect, [p.x, p.top, p.end, p.bottom]));
                let frame = pad(l.rect, 12.);
                rules.retain(|s| !enclosed(frame, *s));
                placed.push((l.rect[1], Block::Code(String::new(), l.text), l.rect));
            }
            grids(&mut parts, &rules, &mut placed);
            columns(&mut page, parts, placed, &rules, base);
            finish_page(d, page, &art, &c.strokes);
            options.laid_out(d.pages.len(), count)?;
        }
    }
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

#[cfg(feature = "ml")]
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
