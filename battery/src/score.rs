use super::{
    observe::{Page, Picture},
    truth::{Case, Figure, Rect, Table},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub hit: usize,
    pub total: usize,
}
impl Count {
    fn add(&mut self, yes: bool) -> bool {
        self.total += 1;
        self.hit += usize::from(yes);
        yes
    }
}
impl std::fmt::Display for Count {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.total == 0 {
            f.write_str("-")
        } else {
            write!(f, "{}/{}", self.hit, self.total)
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    pub pages: usize,
    pub failed: usize,
    pub cells: Count,
    pub wrong: usize,
    pub shape: Count,
    pub crops: Count,
    pub labels: Count,
    pub garbled: usize,
    pub associations: Count,
    pub false_links: usize,
    pub order: Count,
    pub text: Count,
    pub invented: usize,
    pub replacement: usize,
}

impl Score {
    pub fn points(&self) -> i64 {
        (self.cells.hit
            + self.shape.hit
            + self.crops.hit
            + self.labels.hit
            + self.associations.hit
            + self.order.hit
            + self.text.hit) as i64
            - 2 * (self.wrong + self.false_links + self.invented + self.failed + self.replacement)
                as i64
    }
    pub fn total(&self) -> usize {
        self.cells.total
            + self.shape.total
            + self.crops.total
            + self.labels.total
            + self.associations.total
            + self.order.total
            + self.text.total
    }
    pub fn merge(&mut self, other: &Self) {
        self.pages += other.pages;
        self.failed += other.failed;
        self.wrong += other.wrong;
        self.garbled += other.garbled;
        self.false_links += other.false_links;
        self.invented += other.invented;
        self.replacement += other.replacement;
        for (a, b) in [
            (&mut self.cells, other.cells),
            (&mut self.shape, other.shape),
            (&mut self.crops, other.crops),
            (&mut self.labels, other.labels),
            (&mut self.associations, other.associations),
            (&mut self.order, other.order),
            (&mut self.text, other.text),
        ] {
            a.hit += b.hit;
            a.total += b.total;
        }
    }
}
fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect()
}
fn tokens(s: &str) -> BTreeSet<String> {
    s.nfkc()
        .collect::<String>()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}
fn area(b: Rect) -> f32 {
    (b[2] - b[0]).max(0.) * (b[3] - b[1]).max(0.)
}
fn overlap(a: Rect, b: Rect) -> f32 {
    area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ])
}
fn covers(rect: Rect, [x, y]: [f32; 2]) -> bool {
    rect[0] <= x && x <= rect[2] && rect[1] <= y && y <= rect[3]
}
fn grid_score(t: &Table, g: &[Vec<String>], s: &mut Score, miss: &mut Vec<String>) {
    let cols = g.iter().map(Vec::len).max().unwrap_or_default();
    if !s
        .shape
        .add(t.cols == cols && t.rows.is_none_or(|r| r == g.len()))
    {
        miss.push(format!(
            "shape {}x{} expected {:?}x{}",
            g.len(),
            cols,
            t.rows,
            t.cols
        ));
    }
    let value = |i: usize, j: usize| g.get(i).and_then(|r| r.get(j)).map(|v| norm(v));
    for (i, j, path, expected) in &t.cells {
        let v = value(*i, *j);
        let h = value(0, *j);
        let header = h.as_deref() == Some(&norm(path));
        if !s.cells.add(header && v.as_deref() == Some(&norm(expected))) {
            let wrong = v.is_some_and(|ref v| !v.is_empty())
                || !header && h.as_ref().is_some_and(|h| !h.is_empty()) && expected.is_empty();
            s.wrong += usize::from(wrong);
            miss.push(format!(
                "{} [{i},{j}] {path:?} {expected:?} got {h:?} {:?}",
                if wrong { "wrong" } else { "missing" },
                value(*i, *j)
            ));
        }
    }
    for (a, b, name) in &t.fields {
        let expected = (a.min(b).to_owned()..=a.max(b).to_owned()).collect::<BTreeSet<_>>();
        let found = g.windows(2).any(|band| {
            let bits = band[0]
                .iter()
                .zip(&band[1])
                .filter_map(|(v, label)| {
                    (norm(label) == norm(name))
                        .then(|| v.parse::<u16>().ok())
                        .flatten()
                })
                .collect::<BTreeSet<_>>();
            bits == expected
        });
        if !s.associations.add(found) {
            miss.push(format!("field {a}:{b} {name}"))
        }
    }
}

fn same_link(actual: &[String], expected: &[String]) -> bool {
    actual.len() == expected.len() && actual.iter().zip(expected).all(|(a, b)| norm(a) == norm(b))
}
fn paired(rows: &[Vec<String>], link: &[String]) -> bool {
    // Count already unambiguous printed pairs too. No arbitrary co-occurrence.
    if !matches!(link[0].as_str(), "pin" | "component" | "axis") || link.len() != 3 {
        return false;
    }
    rows.iter().any(|row| {
        // A printed axis title with a parenthesized or bracketed unit is
        // already a complete relation. Require the entire native label.
        link[0] == "axis"
            && link[2].starts_with(['(', '['])
            && row.iter().any(|v| {
                norm(v) == norm(&link[1..].join(" ")) || norm(v) == norm(&link[1..].concat())
            })
            || row.len() == 2 && norm(&row[0]) == norm(&link[1]) && norm(&row[1]) == norm(&link[2])
            || link[0] == "pin"
                && row.len().is_multiple_of(2)
                && row
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|r| r[0].parse::<u16>().is_ok() && r[1].chars().any(char::is_alphabetic))
                && row.as_chunks::<2>().0.iter().any(|r| r == &link[1..])
    })
}
// Distance to the *line*, not just its vertices. Check several
// separated points so two curves crossing once cannot pass for one another.
fn follows(trace: &[[f32; 2]], truth: &[[f32; 2]]) -> bool {
    truth.iter().all(|&[x, y]| {
        trace.windows(2).any(|w| {
            let [[l, t], [r, b]] = [w[0], w[1]];
            let (dx, dy) = (r - l, b - t);
            let k = (((x - l) * dx + (y - t) * dy) / (dx * dx + dy * dy).max(0.001)).clamp(0., 1.);
            (l + dx * k - x).hypot(t + dy * k - y) <= 1.5
        })
    })
}
fn local(p: &Picture, r: Rect, id: usize) -> bool {
    if p.positions.is_empty() {
        return true;
    }
    let [x, y, u, v] = p.positions[id];
    let [l, t, r, b] = r;
    covers(
        [l - 3., t - 3., r + 3., b + 3.],
        [(x + u) * 0.5, (y + v) * 0.5],
    )
}
fn supports(p: &Picture, i: usize, f: &Figure) -> bool {
    if p.origins
        .get(i)
        .is_some_and(|o| !o.iter().all(|&j| local(p, f.rect, j)))
    {
        return false;
    }
    let a = &p.links[i];
    if a.len() == 2 && a[0] == "interval" {
        return p.spans.iter().any(|(t, x, y)| {
            a[1] == *t
                && f.spans.iter().any(|(n, l, r)| {
                    norm(t) == norm(n) && (x - l).abs() <= 3. && (y - r).abs() <= 3.
                })
        });
    }
    if a.len() == 2 && a[0] == "series" {
        return f.traces.iter().any(|(key, _)| norm(key) == norm(&a[1]));
    }
    f.links.iter().any(|e| same_link(a, e))
}
// Either one crop per panel or a reasonably tight montage. The whole
// page cannot pass for an isolated panel.
fn picture_score(f: &Figure, p: &Picture, peers: &[Figure], s: &mut Score, miss: &mut Vec<String>) {
    let a = overlap(p.rect, f.rect);
    let coverage = a / area(f.rect);
    let mut target = f.rect;
    if f.panel {
        for other in peers
            .iter()
            .filter(|o| o.panel && overlap(o.rect, p.rect) >= 0.85 * area(o.rect))
        {
            for i in [0, 1] {
                target[i] = target[i].min(other.rect[i]);
                target[i + 2] = target[i + 2].max(other.rect[i + 2]);
            }
        }
    }
    let intersection = overlap(target, p.rect);
    let iou = intersection / (area(target) + area(p.rect) - intersection);
    if !s
        .crops
        .add(coverage >= 0.85 && iou >= 0.50 && p.pixels.into_iter().all(|n| n >= 96))
    {
        miss.push(format!(
            "crop {:?} got {:?} {:.2} coverage, {:.2} IoU {:?}",
            f.rect, p.rect, coverage, iou, p.pixels
        ));
    }
    let nearby = |id: usize| local(p, f.rect, id);
    let mut i = 0;
    let rows = p
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|v| {
                    let here = nearby(i);
                    i += 1;
                    // Preserve row positions so filtering cannot create a pair.
                    if here { norm(v) } else { String::new() }
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut labels = rows
        .iter()
        .flatten()
        .filter(|v| !v.is_empty())
        .cloned()
        .collect::<Vec<_>>();
    let joined: String = labels.iter().flat_map(|v| v.split_whitespace()).collect();
    for label in &f.labels {
        let pos = labels.iter().position(|v| *v == norm(label));
        if let Some(i) = pos {
            labels.remove(i);
        }
        if !s.labels.add(pos.is_some()) {
            let split = joined.contains(&label.split_whitespace().collect::<String>())
                || labels
                    .iter()
                    .any(|s| s.contains('�') && s.replace('�', "") == label.replace('�', ""));
            s.garbled += usize::from(split);
            miss.push(format!(
                "label {label:?}{}",
                if split { " fragmented/merged" } else { "" }
            ));
        }
    }
    for link in &f.links {
        if !s.associations.add(
            p.links.iter().enumerate().any(|(i, a)| {
                same_link(a, link)
                    && p.origins
                        .get(i)
                        .is_none_or(|ids| ids.iter().copied().all(nearby))
            }) || paired(&rows, link),
        ) {
            miss.push(format!("link {link:?}"));
        }
    }
    for (label, left, right) in &f.spans {
        if !s.associations.add(p.spans.iter().any(|(t, a, b)| {
            norm(t) == norm(label) && (left - a).abs() <= 3. && (right - b).abs() <= 3.
        })) {
            miss.push(format!("span {label:?} {left}..{right}"));
        }
    }
    for (key, points) in &f.traces {
        let mut predicted = false;
        let hits = p.traces.iter().any(|(i, line)| {
            let a = &p.links[*i];
            if a.len() < 2
                || a[0] != "series"
                || norm(&a[1]) != norm(key)
                || !nearby(p.origins[*i][0])
            {
                return false;
            }
            predicted = true;
            follows(line, points)
        });
        if !s.associations.add(hits) {
            s.false_links += usize::from(predicted);
            miss.push(format!("curve {key:?}"))
        }
    }
}

pub fn score(c: &Case, observed: Option<&Page>) -> (Score, Vec<String>) {
    let empty = Page::default();
    let page = observed.unwrap_or(&empty);
    let mut s = Score {
        pages: 1,
        failed: usize::from(observed.is_none()),
        replacement: page.replacement,
        ..Score::default()
    };
    let mut miss = vec![];
    if observed.is_none() {
        miss.push("conversion failed or page missing".into())
    }
    if s.replacement > 0 {
        miss.push(format!("{} replacement characters", s.replacement))
    }
    let mut used = BTreeSet::new();
    for (id, t) in c.tables.iter().enumerate() {
        let item = page
            .grids
            .iter()
            .enumerate()
            .filter(|(i, (r, _))| !used.contains(i) && t.at.map_or(id == *i, |p| covers(*r, p)))
            .min_by(|(_, a), (_, b)| area(a.0).total_cmp(&area(b.0)));
        grid_score(
            t,
            item.map_or(&[], |(i, (_, g))| {
                used.insert(i);
                g.as_slice()
            }),
            &mut s,
            &mut miss,
        );
    }
    let mut mapped = BTreeSet::new();
    for f in &c.figures {
        let blank = Picture::default();
        let pic = page
            .pictures
            .iter()
            .enumerate()
            .filter(|(i, p)| (f.panel || !mapped.contains(i)) && overlap(f.rect, p.rect) > 0.)
            .max_by(|(_, a), (_, b)| {
                let fit = |p: &Picture| {
                    overlap(f.rect, p.rect)
                        / (area(f.rect) + area(p.rect) * if f.panel { 0.01 } else { 0.5 })
                };
                fit(a).total_cmp(&fit(b))
            });
        picture_score(
            f,
            pic.map_or(&blank, |(i, p)| {
                mapped.insert(i);
                p
            }),
            &c.figures,
            &mut s,
            &mut miss,
        );
    }
    let known = c.vocabulary.is_some();
    if known || c.no_figures {
        for (i, p) in page.pictures.iter().enumerate() {
            if !mapped.contains(&i) {
                s.invented += 1;
                miss.push(format!("extra picture {:?}", p.rect))
            }
            if known {
                for (link, a) in p.links.iter().enumerate() {
                    if !c.figures.iter().any(|f| supports(p, link, f)) {
                        s.false_links += 1;
                        miss.push(format!("false link {a:?}"));
                    }
                }
            }
        }
    }
    if known || c.no_tables {
        for (i, (r, _)) in page.grids.iter().enumerate() {
            if !used.contains(&i) {
                s.invented += 1;
                miss.push(format!("extra table {r:?}"))
            }
        }
    }
    let body = norm(&page.blocks.join(" "));
    if let Some(v) = &c.vocabulary {
        for word in tokens(&body).difference(&tokens(v)) {
            s.invented += 1;
            miss.push(format!("novel token {word}"));
        }
    }
    for pair in c.order.windows(2) {
        let ok = body
            .find(&norm(&pair[0]))
            .zip(body.find(&norm(&pair[1])))
            .is_some_and(|(a, b)| a < b);
        if !s.order.add(ok) {
            miss.push(format!("order {pair:?}"))
        }
    }
    for pair in c.separate.windows(2) {
        let position = |k: usize| {
            page.blocks
                .iter()
                .position(|b| norm(b).contains(&norm(&pair[k])))
        };
        if !s
            .order
            .add(position(0).zip(position(1)).is_some_and(|(a, b)| a < b))
        {
            miss.push(format!("separate {pair:?}"))
        }
    }
    for (check, positive) in [(&c.must, true), (&c.forbid, false)] {
        for t in check {
            if !s
                .text
                .add(observed.is_some() && body.contains(&norm(t)) == positive)
            {
                miss.push(format!("present={positive} {t:?}"))
            }
        }
    }
    for (enabled, ok, what) in [
        (c.no_figures, page.pictures.is_empty(), "no pictures"),
        (c.no_tables, page.grids.is_empty(), "no tables"),
        (
            c.no_text_layer,
            page.text_warning && body.contains("no text layer"),
            "scan signal",
        ),
    ] {
        if enabled && !s.text.add(observed.is_some() && ok) {
            miss.push(what.to_string())
        }
    }
    (s, miss)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blank_is_a_fact_and_headers_matter() {
        let mut t = Table::grid(&[vec!["A".into(), "B".into()], vec!["".into(), "2".into()]]);
        t.cells.retain(|(r, _, _, _)| *r > 0);
        for (a, b, v, w, hits, wrong) in [
            ("A", "B", "", "2", 2, 0),
            ("A", "B", "2", "", 0, 1),
            ("A", "X", "", "2", 1, 1),
            ("A", "B", "", "", 1, 0),
        ] {
            let mut s = Score::default();
            grid_score(
                &t,
                &[vec![a.into(), b.into()], vec![v.into(), w.into()]],
                &mut s,
                &mut vec![],
            );
            assert_eq!((s.cells.hit, s.wrong), (hits, wrong));
            assert_eq!(s.points(), 1 + hits as i64 - 2 * wrong as i64);
        }
    }
    #[test]
    fn right_words_wrong_relation_or_crop() {
        let f = Figure {
            rect: [10., 10., 180., 200.],
            labels: vec!["VCC".into(), "1".into()],
            links: vec![vec!["pin".into(), "1".into(), "VCC".into()]],
            ..Figure::default()
        };
        let p = Picture {
            rect: [10., 10., 90., 200.],
            pixels: [160, 380],
            rows: vec![
                vec!["1".into(), "GND".into()],
                vec!["2".into(), "VCC".into()],
            ],
            ..Picture::default()
        };
        let mut s = Score::default();
        picture_score(&f, &p, &[], &mut s, &mut vec![]);
        assert_eq!((s.labels.hit, s.associations.hit, s.crops.hit), (2, 0, 0));
    }
}

#[cfg(test)]
#[test]
fn montage_cannot_borrow_another_panels_legend() {
    let f = Figure {
        rect: [10., 10., 180., 200.],
        panel: true,
        labels: vec!["3 V".into()],
        links: vec![vec!["axis".into(), "Gain".into(), "(dB)".into()]],
        ..Default::default()
    };
    let mut p = Picture {
        rect: [10., 10., 410., 210.],
        pixels: [800, 400],
        rows: vec![vec!["Gain (dB)".into()], vec!["3 V".into()]],
        positions: vec![[215., 10., 245., 20.], [215., 30., 245., 40.]],
        ..Default::default()
    };
    for x in [0., -140.] {
        for pos in &mut p.positions {
            pos[0] += x;
            pos[2] += x;
        }
        let mut s = Score::default();
        picture_score(
            &f,
            &p,
            &[Figure {
                rect: [211., 10., 410., 200.],
                panel: true,
                ..Default::default()
            }],
            &mut s,
            &mut vec![],
        );
        assert_eq!(s.crops.hit, 1);
        assert_eq!(
            (s.labels.hit, s.associations.hit),
            if x == 0. { (0, 0) } else { (1, 1) }
        );
    }
}

#[cfg(test)]
#[test]
fn a_crossing_is_not_a_curve_match() {
    let path = [[20., 20.], [50., 50.], [100., 100.]];
    assert!(follows(&path, &[[24., 24.], [80., 81.]]));
    assert!(!follows(&path, &[[20., 80.], [50., 50.], [80., 20.]]));
}
