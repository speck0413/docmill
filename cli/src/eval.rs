use anyhow::{Result, ensure};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};
use unicode_normalization::UnicodeNormalization;
type Bag = HashMap<String, usize>;
#[derive(Default)]
struct Stats {
    counts: [usize; 4],
    tokens: Bag,
    cells: Bag,
    positions: Bag,
    figures: Bag,
    pages: HashMap<usize, Vec<String>>,
}
fn normalized(t: &str) -> String {
    t.nfkc()
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn stats(s: &str) -> Stats {
    let mut a = Stats::default();
    let mut plain = String::new();
    let mut anchors = vec![(0, 0)];
    let mut cell = None;
    let mut image = false;
    let (mut page, mut table, mut row, mut col) = (0usize, 0, 0, 0);
    for e in Parser::new_ext(s, Options::ENABLE_TABLES) {
        match e {
            Event::Start(Tag::Image { .. }) => {
                image = true;
                *a.figures.entry(page.to_string()).or_default() += 1;
                a.counts[2] += 1
            }
            Event::End(TagEnd::Image) => image = false,
            Event::Start(Tag::Heading { .. }) => a.counts[0] += 1,
            Event::Html(t) if t.starts_with("<!-- page: ") => {
                if let Some(n) = t.split_whitespace().nth(2).and_then(|s| s.parse().ok()) {
                    page = n;
                    anchors.push((plain.len(), page));
                    table = 0
                }
            }
            Event::Start(Tag::Table(_)) => {
                a.counts[1] += 1;
                table += 1;
                row = 0;
                col = 0
            }
            Event::Start(Tag::TableRow) => {
                row += 1;
                col = 0
            }

            Event::Start(Tag::Item) => a.counts[3] += 1,
            Event::Start(Tag::TableCell) => cell = Some(String::new()),
            Event::End(TagEnd::TableCell) => {
                let v = normalized(&cell.take().unwrap());
                if !v.is_empty() {
                    *a.positions
                        .entry(format!("{page}/{table}/{row}/{col}/{v}"))
                        .or_default() += 1;
                    *a.cells.entry(v).or_default() += 1
                }
                col += 1;
                plain.push(' ')
            }
            Event::Text(t) | Event::Code(t) if !image => {
                plain += &t;
                if let Some(c) = &mut cell {
                    *c += &t
                }
            }
            Event::End(TagEnd::Link | TagEnd::Strong | TagEnd::Emphasis) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) => plain.push(' '),
            _ => {}
        }
    }
    anchors.push((plain.len(), 0));
    for pair in anchors.windows(2) {
        let words = normalized(&plain[pair[0].0..pair[1].0]);
        a.pages.entry(pair[0].1).or_default().extend(
            words
                .split(|c: char| !c.is_alphanumeric())
                .filter(|v| !v.is_empty())
                .map(String::from),
        );
    }
    let norm = normalized(&plain);
    let mut prev = "";
    for token in norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|x| !x.is_empty())
    {
        *a.tokens.entry(format!("{prev} {token}")).or_default() += 1;
        prev = token;
    }
    a
}
// Hunt–Szymanski LCS. Reverse positions prevent matching one token twice.
fn ordered(a: &Stats, b: &Stats) -> f64 {
    let n: usize = a.pages.values().chain(b.pages.values()).map(Vec::len).sum();
    if n == 0 {
        return 100.;
    }
    let mut common = 0;
    for (page, words) in &a.pages {
        let Some(reference) = b.pages.get(page) else {
            continue;
        };
        let mut positions = HashMap::new();
        for (i, t) in reference.iter().enumerate() {
            positions.entry(t).or_insert_with(Vec::new).push(i);
        }
        let mut ends = Vec::new();
        for t in words {
            if let Some(js) = positions.get(t) {
                for &j in js.iter().rev() {
                    let i = ends.partition_point(|&k| k < j);
                    if i == ends.len() {
                        ends.push(j)
                    } else {
                        ends[i] = j
                    }
                }
            }
        }
        common += ends.len();
    }
    200. * common as f64 / n as f64
}
fn dice(a: &Bag, b: &Bag) -> f64 {
    let n = a.values().chain(b.values()).sum::<usize>();
    if n == 0 {
        return 100.;
    }
    200. * a
        .iter()
        .map(|(k, v)| *v.min(b.get(k).unwrap_or(&0)))
        .sum::<usize>() as f64
        / n as f64
}
fn files(dir: &Path, v: &mut Vec<PathBuf>) -> Result<()> {
    for x in fs::read_dir(dir)? {
        let x = x?;
        let p = x.path();
        if x.file_type()?.is_dir() {
            files(&p, v)?
        } else if x.file_type()?.is_file()
            && !p.to_string_lossy().ends_with(".docling.md")
            && p.with_extension("docling.md").is_file()
        {
            v.push(p)
        }
    }
    Ok(())
}
pub fn run(dir: &Path, out: &Path) -> Result<()> {
    let mut inputs = vec![];
    files(dir, &mut inputs)?;
    inputs.sort();
    ensure!(!inputs.is_empty(), "no reference pairs");
    let mut table = String::from(
        "# Corpus evaluation\n\nPercent Dice overlap of normalized adjacent word pairs and of nonempty whole cells, counting repetitions. Ordered is token LCS Dice within matching pages, pooled by document. Counts show generated / reference. Position also requires the same page, table ordinal on that page, row and column. A dash means neither has cells.\n\n| File | Text % | Ordered % | Headings | Tables | Figures | List items | Cells % | Position % | Same-page figures | ms | ms/page |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for p in inputs {
        let name = p.file_name().unwrap().to_string_lossy();
        let start = std::time::Instant::now();
        let doc = docmill::convert(&p)?;
        let ms = start.elapsed().as_secs_f64() * 1000.;
        let a = stats(&doc.to_markdown());
        let b = stats(&fs::read_to_string(p.with_extension("docling.md"))?);
        let mut row = format!(
            "| {name} | {:.2} | {:.2} |",
            dice(&a.tokens, &b.tokens),
            ordered(&a, &b)
        );
        for (m, n) in a.counts.iter().zip(b.counts) {
            row += &format!(" {m}/{n} |")
        }
        let score = if a.cells.is_empty() && b.cells.is_empty() {
            "— | —".into()
        } else {
            format!(
                "{:.2} | {:.2}",
                dice(&a.cells, &b.cells),
                dice(&a.positions, &b.positions)
            )
        };
        let matched: usize = a
            .figures
            .iter()
            .map(|(p, n)| (*n).min(*b.figures.get(p).unwrap_or(&0)))
            .sum();
        row += &format!(
            " {score} | {matched} | {ms:.2} | {:.2} |\n",
            ms / doc.pages.len().max(1) as f64
        );
        eprint!("{row}");
        table += &row
    }
    fs::write(out, table)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison() {
        let a = stats(
            "<!-- page: 1 -->\n\n## [One](remote) two\n- three\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n![Image](foo)",
        );
        assert_eq!(a.counts, [1, 1, 1, 1]);
        assert_eq!(a.figures["1"], 1);
        assert_eq!(
            dice(&a.cells, &stats("| A | B |\n|---|---|\n| 1 | 3 |").cells),
            75.0
        );
        assert_eq!(
            dice(&a.tokens, &stats("one two three A B 1 2").tokens),
            100.0
        );
        assert!(dice(&a.tokens, &stats("one three two A B 1 2").tokens) < 100.);
    }
}
#[test]
fn cell_positions_distinguish_reordered_rows() {
    let a = stats("| a | b |\n|---|---|\n| 1 | 2 |");
    let b = stats("| a | b |\n|---|---|\n| 2 | 1 |");
    assert_eq!(dice(&a.cells, &b.cells), 100.);
    assert_eq!(dice(&a.positions, &b.positions), 50.);
}

#[test]
fn order_is_page_local() {
    let a = stats("<!-- page: 1 -->\n\na b c\n\n<!-- page: 2 -->\n\nd");
    let b = stats("<!-- page: 1 -->\n\na c b d");
    assert_eq!(ordered(&a, &a), 100.);
    assert_eq!(ordered(&a, &b), 50.);
}
