mod support;
use docmill::{
    AgentIndex, DoclingDocument, ImageMode, IndexSource, MarkdownOptions, Options, convert_bytes,
    convert_path,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs};

#[test]
fn duplicate_text_and_literal_syntax_do_not_move_lines() {
    let contents=b"# Repeated\n\n```txt\n# Repeated\n<!-- image -->\n| made | up |\n```\n\n# Repeated\n\n| P | Q |\n|---|---|\n| 1 | 2 |\n";
    let doc = convert_bytes(
        contents,
        "source.v2.md",
        &Options {
            compact_tables: true,
            ..Default::default()
        },
    )
    .unwrap();
    let index = doc.agent_index();
    assert_eq!(index.source.file_name, "source.v2.md");
    assert_eq!(
        index.source.sha256,
        Sha256::digest(contents)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    assert_eq!(index.headings.len(), 2);
    assert_eq!(index.headings[0].line, 1);
    assert_eq!(index.headings[1].line, 9);
    assert_eq!(index.figures.len(), 0);
    assert_eq!(index.tables.len(), 1);
    assert_eq!(index.tables[0].first_line, 11);
    assert_eq!(index.tables[0].last_line, 13);
    assert_eq!(index.tables[0].row_count, 1);
    assert_eq!(index.tables[0].header, ["P", "Q"]);
    let (md, both) = doc.markdown_with_index();
    assert_eq!(md, doc.to_markdown());
    assert_eq!(both, index);
    assert_eq!(
        serde_json::from_str::<AgentIndex>(&index.json()).unwrap(),
        index
    );
}

#[test]
fn page_ranges_include_blank_pages_and_exclude_caption_and_notes_from_table() {
    let mut doc = convert_bytes(
        b"Name,Value\nX,1",
        "x.csv",
        &Options {
            page_markers: true,
            ..Default::default()
        },
    )
    .unwrap();
    doc.pages[0].number = Some(1);
    doc.pages[0]
        .blocks
        .insert(0, docmill::Block::Caption("Table 1. Values".into()));
    doc.pages[0]
        .blocks
        .push(docmill::Block::Footnote("Foot.".into()));
    doc.pages.push(docmill::Page {
        number: Some(2),
        ..Default::default()
    });
    doc.pages.push(docmill::Page {
        number: Some(3),
        blocks: vec![docmill::Block::Heading(2, "End".into())],
        ..Default::default()
    });
    let (md, index) = doc.markdown_with_index();
    assert_eq!(index.pages[&1].as_ref().unwrap().first_line, 1);
    assert_eq!(index.pages[&1].as_ref().unwrap().last_line, 9);
    assert!(index.pages[&2].is_none());
    assert_eq!(index.pages[&3].as_ref().unwrap().first_line, 11);
    assert_eq!(index.headings[0].line, 13);
    assert_eq!(index.tables[0].caption.as_deref(), Some("Table 1. Values"));
    assert_eq!(
        (index.tables[0].first_line, index.tables[0].last_line),
        (5, 7),
        "{md}"
    );
    check(&md, &index, &doc.model(ImageMode::Placeholder), true);
}

fn cell_text(line: &str) -> Vec<&str> {
    line.strip_prefix('|')
        .unwrap()
        .strip_suffix('|')
        .unwrap()
        .split('|')
        .map(str::trim)
        .collect()
}
fn caption<'a>(doc: &'a DoclingDocument, n: &Value) -> Option<&'a str> {
    let r = n["captions"][0]["$ref"].as_str()?;
    doc.0.pointer(&r[1..]).unwrap()["text"].as_str()
}
fn check(md: &str, index: &AgentIndex, doc: &DoclingDocument, markers: bool) {
    let lines: Vec<_> = md.lines().collect();
    assert_eq!(index.version, 1);
    assert_eq!(index.counts.lines, lines.len());
    assert_eq!(index.counts.pages, index.pages.len());
    assert_eq!(index.counts.figures, index.figures.len());
    assert_eq!(index.counts.tables, index.tables.len());
    assert_eq!(index.counts.headings, index.headings.len());
    assert_eq!(
        index.counts.labels,
        index.figures.iter().map(|f| f.labels.len()).sum::<usize>()
    );
    let mut cursor = 0;
    for (&page, r) in &index.pages {
        let Some(r) = r else { continue };
        assert!(
            (1..=lines.len()).contains(&r.first_line)
                && (r.first_line..=lines.len()).contains(&r.last_line)
        );
        assert!(r.first_line > cursor, "page {page}: {r:?} after {cursor}");
        assert!(lines[cursor..r.first_line - 1].iter().all(|l| l.is_empty()));
        if markers && doc.0["pages"][page.to_string()].is_object() {
            assert_eq!(lines[r.first_line - 1], format!("<!-- page: {page} -->"));
        }
        assert!(!lines[r.last_line - 1].is_empty());
        cursor = r.last_line;
    }
    assert_eq!(cursor, lines.len());
    let within = |page: usize, a: usize, b: usize| {
        let r = index.pages[&page].as_ref().unwrap();
        assert!(
            r.first_line <= a && a <= b && b <= r.last_line,
            "{page} {a}..{b} {r:?}"
        );
    };
    for h in &index.headings {
        within(h.page, h.line, h.line);
        assert_eq!(
            lines[h.line - 1],
            format!("{} {}", "#".repeat(h.level), h.text)
        );
    }
    let mut ids = HashSet::new();
    for t in &index.tables {
        assert!(ids.insert(t.id.clone()));
        let node = doc.0.pointer(t.id.strip_prefix('#').unwrap()).unwrap();
        assert!(matches!(
            node["label"].as_str(),
            Some("table" | "document_index")
        ));
        assert_eq!(t.caption.as_deref(), caption(doc, node));
        assert_eq!(t.pages.len(), 1);
        within(t.pages[0], t.first_line, t.last_line);
        let body = &lines[t.first_line - 1..t.last_line];
        assert_eq!(body.len(), t.row_count + 2);
        assert_eq!(t.header, cell_text(body[0]));
        for line in body {
            assert_eq!(cell_text(line).len(), t.header.len())
        }
        assert!(
            cell_text(body[1])
                .iter()
                .all(|c| c.starts_with('-') && c.chars().all(|v| v == '-'))
        );
        assert!(lines.get(t.last_line).is_none_or(|l| !l.starts_with('|')));
    }
    for f in &index.figures {
        assert!(ids.insert(f.id.clone()));
        let node = doc.0.pointer(f.id.strip_prefix('#').unwrap()).unwrap();
        assert_eq!(node["label"], "picture");
        assert_eq!(f.caption.as_deref(), caption(doc, node));
        within(f.page, f.first_line, f.last_line);
        let body = &lines[f.first_line - 1..f.last_line];
        assert!(
            body[0] == "<!-- image -->"
                || body[0].starts_with("![Image](")
                || body[0].starts_with("<!-- 🖼")
        );
        let expected = node["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| doc.0.pointer(&v["$ref"].as_str().unwrap()[1..]).unwrap())
            .filter(|n| n["label"] == "text")
            .map(|n| n["text"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(f.labels, expected);
        if expected.is_empty() {
            assert_eq!(body.len(), 1)
        } else {
            assert!(body[1].is_empty());
            assert_eq!(
                body.len(),
                2 + node["meta"]["docmill__label_rows"]
                    .as_array()
                    .unwrap()
                    .len()
            );
            assert!(body[2..].iter().all(|line| line.starts_with("> ")));
        }
    }
}

#[test]
fn every_corpus_range_matches_the_emitted_file_in_all_modes() {
    let paths = support::corpus();
    for path in &paths {
        eprintln!("Index check {}", path.display());
        let source = IndexSource::new(
            path.file_name().unwrap().to_str().unwrap(),
            &fs::read(path).unwrap(),
        );
        let doc = convert_path(path, &Options::default()).unwrap();
        for mode in [
            ImageMode::Placeholder,
            ImageMode::Referenced,
            ImageMode::Embedded,
        ] {
            let graph = doc.model(mode);
            for compact_tables in [false, true] {
                let mut unmarked = std::collections::BTreeMap::new();
                for page_markers in [false, true] {
                    let opts = MarkdownOptions {
                        page_markers,
                        compact_tables,
                    };
                    let (md, index) = graph.export_indexed(mode, opts, source.clone());
                    assert_eq!(source, index.source);
                    assert!(md == graph.export_markdown(mode, opts));
                    check(&md, &index, &graph, page_markers);
                    let lines: Vec<_> = md.lines().collect();
                    for (&n, span) in &index.pages {
                        let Some(span) = span else { continue };
                        let mut page = &lines[span.first_line - 1..span.last_line];
                        if page_markers && graph.0["pages"][n.to_string()].is_object() {
                            page = &page[1..];
                            if page.first() == Some(&"") {
                                page = &page[1..]
                            }
                        }
                        let digest = Sha256::digest(page.join("\n"));
                        if page_markers {
                            assert_eq!(unmarked.get(&n), Some(&digest), "page {n}")
                        } else {
                            unmarked.insert(n, digest);
                        }
                    }
                }
            }
        }
    }
    eprintln!(
        "Checked all line ranges across {} documents and 12 render modes",
        paths.len()
    );
}

#[test]
fn documentation_matches_a_real_export() {
    let spec = include_str!("../../INDEX.md");
    let sample = |lang: &str| {
        spec.split_once(&format!("```{lang}\n"))
            .unwrap()
            .1
            .split_once("\n```")
            .unwrap()
            .0
    };
    let doc = convert_bytes(
        sample("html").as_bytes(),
        "ports.html",
        &Options {
            compact_tables: true,
            ..Default::default()
        },
    )
    .unwrap();
    let (text, index) = doc.markdown_with_index();
    assert_eq!(sample("markdown"), text);
    assert_eq!(index, serde_json::from_str(sample("json")).unwrap());
}
