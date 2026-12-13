//! Offline end-to-end benchmark. See battery/README.md.
mod generate;
mod observe;
mod score;
mod truth;
use anyhow::{Context, Result, bail, ensure};
use docmill::{Options, convert_bytes};
use generate::{BOOKS, TRAIN};
use observe::{Page, pages};
use score::{Score, score};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};
use truth::Case;

#[derive(Default)]
struct Args {
    only: Option<String>,
    file: Option<String>,
    save: Option<PathBuf>,
    replay: Option<PathBuf>,
    generate: Option<PathBuf>,
    json: Option<PathBuf>,
    verbose: bool,
}
impl Args {
    fn read() -> Result<Self> {
        let mut a = Self::default();
        let mut args = env::args().skip(1);
        while let Some(opt) = args.next() {
            let mut value = || {
                args.next()
                    .with_context(|| format!("expected argument to {opt}"))
            };
            match opt.as_str() {
                "--only" => {
                    let split = value()?;
                    ensure!(
                        matches!(split.as_str(), "train" | "validation" | "real"),
                        "invalid split"
                    );
                    a.only = Some(split)
                }
                "--file" => a.file = Some(value()?),
                "--save" => a.save = Some(value()?.into()),
                "--replay" => a.replay = Some(value()?.into()),
                "--generate" => a.generate = Some(value()?.into()),
                "--json" => a.json = Some(value()?.into()),
                "--verbose" => a.verbose = true,
                _ => bail!(
                    "usage: docmill-battery [--only train|validation|real] [--file basename] [--verbose] [--generate dir] [--save dir | --replay dir] [--json file]"
                ),
            }
        }
        ensure!(
            a.save.is_none() || a.replay.is_none(),
            "save and replay are exclusive"
        );
        Ok(a)
    }
    fn enabled(&self, split: &str, file: &str) -> bool {
        self.only.as_ref().is_none_or(|v| v == split)
            && self.file.as_ref().is_none_or(|v| v == file)
    }
}

fn sibling(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name)
}
fn truth_file() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("DOCMILL_TRUTH") {
        return Some(PathBuf::from(dir).join("cases.jsonl"));
    }
    [
        PathBuf::from("/home/speck/.bt/docmill-battery-truth"),
        sibling("docmill-battery-truth"),
    ]
    .into_iter()
    .map(|p| p.join("cases.jsonl"))
    .find(|p| p.is_file())
}
fn real() -> Result<BTreeMap<String, Vec<Case>>> {
    let mut grouped: BTreeMap<String, Vec<Case>> = BTreeMap::new();
    let Some(file) = truth_file() else {
        eprintln!("SKIP external real-page truth (DOCMILL_TRUTH not present)");
        return Ok(grouped);
    };
    let mut seen = BTreeSet::new();
    for (i, s) in fs::read_to_string(&file)?.lines().enumerate() {
        if s.trim().is_empty() {
            continue;
        }
        let c: Case = serde_json::from_str(s)
            .with_context(|| format!("{} line {}", file.display(), i + 1))?;
        c.validate();
        ensure!(
            Path::new(&c.file).file_name().and_then(|v| v.to_str()) == Some(c.file.as_str()),
            "invalid input basename"
        );
        ensure!(
            seen.insert((c.file.clone(), c.page)),
            "duplicate case in line {}",
            i + 1
        );
        grouped.entry(c.file.clone()).or_default().push(c);
    }
    Ok(grouped)
}
fn find(root: &Path, file: &str, depth: usize) -> Option<PathBuf> {
    if root.join(file).is_file() {
        return Some(root.join(file));
    }
    if depth == 0 {
        return None;
    }
    for entry in fs::read_dir(root).ok()?.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && let Some(p) = find(&entry.path(), file, depth - 1)
        {
            return Some(p);
        }
    }
    None
}
fn source(name: &str) -> Option<PathBuf> {
    [
        env::var_os("DOCMILL_CORPUS").map_or_else(|| sibling("REFERENCE/corpus"), PathBuf::from),
        env::var_os("DOCMILL_TRAIN_PDFS").map_or_else(
            || PathBuf::from("/home/speck/.bt/docmill-train-pdfs"),
            PathBuf::from,
        ),
        env::var_os("DOCMILL_FINDINGS")
            .map_or_else(
                || PathBuf::from("/home/speck/.bt/docrag-findings-for-docmill"),
                PathBuf::from,
            )
            .join("fixtures"),
    ]
    .iter()
    .find_map(|root| find(root, name, 7))
}
type Observations = BTreeMap<usize, Page>;
type Scores = BTreeMap<String, BTreeMap<String, Score>>;

fn run(
    a: &Args,
    split: &str,
    input: Option<Vec<u8>>,
    cases: &[Case],
    scores: &mut Scores,
) -> Result<()> {
    let file = &cases[0].file;
    let snapshot = format!("{file}.observations.json");
    let wanted = cases.iter().map(|c| c.page).collect::<BTreeSet<_>>();
    let observations: Observations = if let Some(dir) = &a.replay {
        serde_json::from_slice(&fs::read(dir.join(&snapshot)).with_context(|| snapshot.clone())?)?
    } else {
        let data = if let Some(bytes) = input {
            bytes
        } else if let Some(path) = source(file) {
            fs::read(path)?
        } else {
            eprintln!("SKIP missing source {file}");
            return Ok(());
        };
        match convert_bytes(&data, file, &Options::default()) {
            Ok(doc) => pages(&doc, &wanted),
            Err(err) => {
                eprintln!("FAIL {file} {err}");
                BTreeMap::new()
            }
        }
    };
    if let Some(dir) = &a.save {
        fs::create_dir_all(dir)?;
        fs::write(dir.join(snapshot), serde_json::to_vec(&observations)?)?;
    }
    let board = scores.entry(split.to_string()).or_default();
    for case in cases {
        let (score, miss) = score(case, observations.get(&case.page));
        if a.verbose && !miss.is_empty() {
            eprintln!(
                "{file} {} {}: {}",
                case.page,
                case.category,
                miss.join(" | ")
            );
        }
        for cat in [case.category.as_str(), "TOTAL"] {
            board.entry(cat.to_owned()).or_default().merge(&score);
        }
    }
    Ok(())
}
fn print_scores(scores: &Scores) {
    for (split, board) in scores {
        println!(
            "\n{split}\ncategory\tpages\tcells\twrong\tshape\tcrops\tlabels\tgarbled\tlinks\tfalse_links\torder\ttext\tinvented\tFFFD\tfailed\tpoints"
        );
        for (cat, s) in board
            .iter()
            .filter(|(k, _)| *k != "TOTAL")
            .chain(board.get_key_value("TOTAL"))
        {
            println!(
                "{cat}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}/{}",
                s.pages,
                s.cells,
                s.wrong,
                s.shape,
                s.crops,
                s.labels,
                s.garbled,
                s.associations,
                s.false_links,
                s.order,
                s.text,
                s.invented,
                s.replacement,
                s.failed,
                s.points(),
                s.total()
            );
        }
    }
}
fn main() -> Result<()> {
    let a = Args::read()?;
    let mut scores = Scores::new();
    println!(
        "docmill-battery {} ({})",
        env!("CARGO_PKG_VERSION"),
        if cfg!(feature = "full") {
            "full"
        } else {
            "default"
        }
    );
    for i in 0..BOOKS {
        let split = if i < TRAIN { "train" } else { "validation" };
        let file = format!("seed-{i:03}.pdf");
        if !a.enabled(split, &file) {
            continue;
        }
        let (bytes, cases) = generate::book(i);
        if let Some(dir) = &a.generate {
            fs::create_dir_all(dir)?;
            fs::write(dir.join(&file), &bytes)?;
            fs::write(
                dir.join(format!("{file}.truth.json")),
                serde_json::to_vec_pretty(&cases)?,
            )?;
        }
        run(&a, split, Some(bytes), &cases, &mut scores)?;
    }
    if a.only.as_deref().is_none_or(|s| s == "real") {
        for (file, cases) in real()? {
            if a.enabled("real", &file) {
                run(&a, "real", None, &cases, &mut scores)?;
            }
        }
    }
    ensure!(
        !scores.is_empty() || a.only.as_deref() == Some("real") && a.file.is_none(),
        "no matching cases"
    );
    print_scores(&scores);
    if let Some(file) = &a.json {
        fs::write(file, serde_json::to_vec_pretty(&scores)?)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_booklets_are_reproducible() {
        assert!(std::hint::black_box(BOOKS) * generate::PAGES >= 300);
        let (pdf, cases) = generate::book(0);
        assert_eq!(pdf, generate::book(0).0);
        assert_eq!(
            cases.len(),
            lopdf::Document::load_mem(&pdf).unwrap().get_pages().len()
        );
        assert_ne!(pdf, generate::book(1).0);
        assert_ne!(pdf, generate::undecodable());
    }
    #[test]
    fn external_inventory_when_supplied() {
        let cases = real().unwrap();
        if cases.is_empty() {
            return;
        }
        assert!(cases.values().map(Vec::len).sum::<usize>() >= 60);
    }
}

#[cfg(test)]
#[test]
fn unreadable_subset_is_never_a_silent_success() {
    let e = convert_bytes(&generate::undecodable(), "subset.pdf", &Options::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("page 1") && e.contains("glyph"), "{e}");
}

#[cfg(test)]
#[test]
fn subset_signs_are_distinct_and_stay_with_the_number() {
    let (bytes, cases) = generate::book(0);
    let c = cases.iter().find(|c| c.category == "subset-signs").unwrap();
    let doc = convert_bytes(&bytes, "math.pdf", &Options::default()).unwrap();
    let p = pages(&doc, &BTreeSet::from([c.page]));
    let (s, miss) = score(c, p.get(&c.page));
    assert_eq!(s.text.hit, s.text.total, "{miss:?}");
}

#[cfg(test)]
#[test]
fn cell_values_paths_and_shapes_survive_conversion() {
    // Includes both a repeated and an omitted heading, a page break
    // inside a list, partially ruled spans and short shaded rectangles.
    let (bytes, cases) = generate::book(5);
    let selected = cases
        .iter()
        .filter(|c| !c.tables.is_empty())
        .map(|c| c.page)
        .collect();
    let doc = convert_bytes(&bytes, "grids.pdf", &Options::default()).unwrap();
    let observed = pages(&doc, &selected);
    for case in cases.iter().filter(|c| !c.tables.is_empty()) {
        let (s, miss) = score(case, observed.get(&case.page));
        assert_eq!(s.cells.hit, s.cells.total, "{} {miss:?}", case.category);
        assert_eq!(s.shape.hit, s.shape.total);
        assert_eq!(s.associations.hit, s.associations.total);
        assert_eq!(s.wrong, 0);
    }
}

#[cfg(test)]
#[test]
fn ordered_picture_links_round_trip_without_changing_strict_output() {
    use docmill::ImageMode;
    let (bytes, cases) = generate::book(3);
    let doc = convert_bytes(&bytes, "packages.pdf", &Options::default()).unwrap();
    let mut graph = doc.model(ImageMode::Placeholder);
    let (md, index) = doc.markdown_with_index();
    let index = serde_json::to_value(index).unwrap();
    for case in cases
        .iter()
        .filter(|q| matches!(q.category.as_str(), "qfn" | "soic" | "framed" | "wiring"))
    {
        let mut links = 0;
        for figure in index["figures"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["page"] == case.page)
        {
            let node = graph
                .0
                .pointer(&figure["id"].as_str().unwrap()[1..])
                .unwrap();
            assert_eq!(
                figure["associations"],
                node["meta"]["docmill__associations"]
            );
            for a in figure["associations"].as_array().expect("typed links") {
                assert_eq!(a["kind"], "pin");
                let text = |k: usize| {
                    figure["labels"][a["labels"][k].as_u64().unwrap() as usize]
                        .as_str()
                        .unwrap()
                };
                assert!(
                    md.contains(&format!("{} {}", text(0), text(1))),
                    "{} {}",
                    text(0),
                    text(1)
                );
                links += 1;
            }
        }
        assert_eq!(
            links,
            case.figures.iter().map(|f| f.links.len()).sum::<usize>(),
            "{}",
            case.category
        );
    }
    graph.remove_figure_labels();
    assert!(!graph.json().contains("docmill__"));
    let strict = Options {
        strict_docling: true,
        ..Default::default()
    };
    let plain = convert_bytes(&bytes, "packages.pdf", &strict).unwrap();
    assert_eq!(
        plain.markdown(ImageMode::Placeholder),
        graph.markdown(ImageMode::Placeholder)
    );
}
