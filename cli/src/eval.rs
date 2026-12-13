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
            Event::Html(t) if t.trim() == "<!-- image -->" => {
                *a.figures.entry(page.to_string()).or_default() += 1;
                a.counts[2] += 1
            }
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
            && matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("pdf" | "html" | "htm" | "docx" | "pptx" | "xlsx" | "csv" | "md" | "markdown")
            )
        {
            v.push(p)
        }
    }
    Ok(())
}
fn lines(s: &str) -> Bag {
    let mut counts = Bag::new();
    for line in s.split('\n').filter(|l| !l.is_empty()) {
        *counts.entry(line.to_owned()).or_default() += 1
    }
    counts
}
pub fn run(dir: &Path, out: &Path) -> Result<()> {
    use docmill::{DoclingDocument, ImageMode};
    use std::fmt::Write;
    let raw = dir.join("docling-raw");
    let times: serde_json::Value = serde_json::from_slice(&fs::read(raw.join("TIMES.json"))?)?;
    ensure!(
        fs::read(raw.join("VERSIONS.json"))? == include_bytes!("../../VERSIONS.json"),
        "reference versions changed"
    );
    let docs = dir.join("corpus/docs");
    let mut inputs = vec![];
    files(&docs, &mut inputs)?;
    ensure!(!inputs.is_empty(), "no input documents");
    inputs.sort();
    let mut lengths = [0usize; 3];
    let mut speeds = String::from("| File | Seconds | Docling seconds |\n|---|---:|---:|\n");
    let mut table = String::from(
        "| PDF | Lines % | Text % | Order % | Tables | Cells % | Position % | Figures | Same page |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let mut formats = std::collections::BTreeMap::new();
    for p in inputs {
        let rel = p.strip_prefix(&docs)?;
        let key = rel.to_string_lossy().replace('\\', "/");
        let name = p.file_name().unwrap().to_string_lossy();
        let start = std::time::Instant::now();
        let doc = docmill::convert(&p)?;
        let model = doc.model(ImageMode::Placeholder);
        let md = model.markdown(ImageMode::Placeholder);
        let seconds = start.elapsed().as_secs_f64();
        let reference = raw.join(rel);
        let time = &times[&key]["seconds"];
        writeln!(speeds, "| {name} | {seconds:.6} | {time} |")?;
        eprintln!("{key} {seconds:.6}");
        let want = fs::read_to_string(reference.with_extension("placeholder.md"))?;
        lengths[0] += want.len();
        lengths[1] += md.len();
        lengths[2] += model
            .export_markdown(
                ImageMode::Placeholder,
                docmill::MarkdownOptions {
                    compact_tables: true,
                    ..Default::default()
                },
            )
            .len();
        if p.extension().unwrap() != "pdf" {
            let counts = formats
                .entry(p.extension().unwrap().to_string_lossy().into_owned())
                .or_insert([0usize; 3]);
            counts[0] += 1;
            counts[1] += usize::from(md == want);
            counts[2] += usize::from(
                doc.markdown(ImageMode::Referenced)
                    == fs::read_to_string(reference.with_extension("md"))?,
            );
            continue;
        }
        let reference_model = DoclingDocument(serde_json::from_reader(std::io::BufReader::new(
            fs::File::open(reference.with_extension("json"))?,
        ))?);
        ensure!(
            reference_model.markdown(ImageMode::Placeholder) == want,
            "serializer disagrees with {name}"
        );
        let a = stats(&model.anchored(ImageMode::Placeholder));
        let b = stats(&reference_model.anchored(ImageMode::Placeholder));
        let matched: usize = a
            .figures
            .iter()
            .map(|(p, n)| (*n).min(*b.figures.get(p).unwrap_or(&0)))
            .sum();
        writeln!(
            table,
            "| {name} | {:.2} | {:.2} | {:.2} | {}/{} | {:.2} | {:.2} | {}/{} | {matched} |",
            dice(&lines(&md), &lines(&want)),
            dice(&a.tokens, &b.tokens),
            ordered(&a, &b),
            a.counts[1],
            b.counts[1],
            dice(&a.cells, &b.cells),
            dice(&a.positions, &b.positions),
            a.counts[2],
            b.counts[2]
        )?;
    }
    let mut result = String::from(
        "# Raw Docling comparison\n\n| Format | Placeholder | Referenced |\n|---|---:|---:|\n",
    );
    for (kind, [n, a, b]) in formats {
        writeln!(result, "| {kind} | {a}/{n} | {b}/{n} |")?
    }
    write!(result, "\n{table}\n{speeds}")?;
    writeln!(
        result,
        "\nPlaceholder UTF-8 bytes across all inputs. Raw {}. Generated {}. Compact {}.",
        lengths[0], lengths[1], lengths[2]
    )?;
    fs::write(out, result)?;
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
