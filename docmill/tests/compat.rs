use docmill::{ImageMode, convert};
use std::{fs, path::Path};

fn reference() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("REFERENCE")
}
#[test]
fn pinned_versions() {
    let root = reference();
    if root.exists() {
        assert_eq!(
            fs::read(root.join("docling-raw/VERSIONS.json")).unwrap(),
            include_bytes!("../../VERSIONS.json")
        )
    }
}
fn compare(dir: &Path, raw: &Path, failures: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            compare(&path, &raw.join(path.file_name().unwrap()), failures);
            continue;
        }
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("docx" | "xlsx" | "pptx" | "csv" | "md" | "markdown" | "html" | "htm")
        ) || path.to_string_lossy().ends_with(".docling.md")
        {
            continue;
        }
        let d = convert(&path).unwrap();
        for (mode, suffix) in [
            (ImageMode::Placeholder, "placeholder.md"),
            (ImageMode::Referenced, "md"),
        ] {
            let want =
                fs::read_to_string(raw.join(path.file_name().unwrap()).with_extension(suffix))
                    .unwrap();
            let got = d.markdown(mode);
            if got != want {
                let pos = got
                    .bytes()
                    .zip(want.bytes())
                    .position(|(a, b)| a != b)
                    .unwrap_or(got.len().min(want.len()));
                failures.push(format!("{} {suffix} byte {pos}", path.display()))
            }
        }
        for asset in &d.assets {
            assert_eq!(
                image::image_dimensions(raw.join(&asset.path)).unwrap(),
                image::load_from_memory(&asset.png)
                    .map(|i| (i.width(), i.height()))
                    .unwrap()
            )
        }
    }
}
#[test]
fn raw_markdown() {
    let root = reference();
    if root.exists() {
        let mut failures = vec![];
        compare(
            &root.join("corpus/docs"),
            &root.join("docling-raw"),
            &mut failures,
        );
        assert!(failures.is_empty(), "{failures:#?}")
    }
}
#[test]
fn repeat_with_assets() {
    let run = || {
        let d=docmill::parse("html",br#"<h1>A_B</h1><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==">"#).unwrap();
        assert_eq!(d.to_markdown(), "# A\\_B\n\n<!-- image -->");
        assert_eq!(d.to_text(), "A_B");
        assert_eq!(d.assets.len(), 1);
        (
            d.markdown(ImageMode::Referenced),
            d.markdown(ImageMode::Embedded),
            d.json_with_mode(ImageMode::Embedded),
            d.assets
                .into_iter()
                .map(|a| (a.path, a.png))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(run(), run())
}

fn replay(dir: &Path, failures: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            replay(&path, failures);
            continue;
        }
        if path.extension().is_none_or(|s| s != "json")
            || !path.with_extension("placeholder.md").exists()
        {
            continue;
        }
        let mut model = docmill::DoclingDocument(
            serde_json::from_reader(std::io::BufReader::new(fs::File::open(&path).unwrap()))
                .unwrap(),
        );
        let referenced = fs::read_to_string(path.with_extension("md")).unwrap();
        let stem = path.file_stem().unwrap().to_str().unwrap();
        // Absolute reference directories depend on where save_as_markdown ran.
        let dir = referenced
            .split_once("![Image](")
            .and_then(|(_, tail)| tail.split_once(&format!("{stem}_artifacts/")))
            .map_or("", |(dir, _)| dir);
        let assets = model.reference_images(stem, Path::new(dir)).unwrap();
        for a in assets {
            assert_eq!(
                image::image_dimensions(path.parent().unwrap().join(&a.path)).unwrap(),
                (a.width, a.height)
            );
        }
        if model.markdown(ImageMode::Referenced) != referenced {
            failures.push(format!("{} referenced", path.display()))
        }
        let got = model.markdown(ImageMode::Placeholder);
        let want = fs::read_to_string(path.with_extension("placeholder.md")).unwrap();
        if got != want {
            let pos = got
                .bytes()
                .zip(want.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(got.len().min(want.len()));
            failures.push(format!(
                "{} byte {pos}, line {}",
                path.display(),
                got[..got.floor_char_boundary(pos)].lines().count() + 1
            ))
        }
    }
}
#[test]
fn replay_docling_graph() {
    let root = reference();
    if root.exists() {
        let mut failures = vec![];
        replay(&root.join("docling-raw"), &mut failures);
        assert!(failures.is_empty(), "{failures:#?}")
    }
}
#[test]
fn graph_is_the_export_source() {
    use docmill::DoclingDocument;
    let doc=docmill::parse("html",br#"<h1>Intro</h1><p>A <b>bold <a href="a_b">link</a></b></p><table><tr><th colspan=2>Group<tr><th>Left<th>Right<tr><td>A<td>B</table>"#).unwrap();
    let mut graph =
        DoclingDocument(serde_json::from_str(&doc.json_with_mode(ImageMode::Placeholder)).unwrap());
    assert_eq!(graph.markdown(ImageMode::Placeholder), doc.to_markdown());
    assert_eq!(
        graph.0["tables"][0]["data"]["table_cells"][0]["col_span"],
        2
    );
    assert_eq!(graph.0["tables"][0]["data"]["grid"][0][1]["text"], "Group");
    graph.0["texts"][0]["text"] = "New_title".into();
    assert!(
        graph
            .markdown(ImageMode::Placeholder)
            .starts_with("# New\\_title\n\nA **bold** [**link**](a_b)")
    );
    assert!(graph.text().starts_with("New_title\n\nA bold link"));
}
#[test]
fn office_graphs() {
    let root = reference();
    if !root.exists() {
        return;
    }
    fn check(dir: &Path, raw: &Path) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            let target = raw.join(path.file_name().unwrap());
            if path.is_dir() {
                check(&path, &target)
            } else if matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("pptx" | "docx" | "xlsx")
            ) {
                let expected: serde_json::Value =
                    serde_json::from_slice(&fs::read(target.with_extension("json")).unwrap())
                        .unwrap();
                let d = convert(&path).unwrap();
                let actual: serde_json::Value =
                    serde_json::from_str(&d.json_with_mode(ImageMode::Embedded)).unwrap();
                assert!(actual == expected, "model differs in {}", path.display());
            }
        }
    }
    check(&root.join("corpus/docs"), &root.join("docling-raw"))
}

#[test]
fn caption_has_one_owner() {
    let d = docmill::parse(
        "html",
        b"<table><caption>Limits</caption><tr><th>A<tr><td>2</table>",
    )
    .unwrap();
    let m = d.model(ImageMode::Placeholder);
    let table = &m.0["tables"][0];
    assert_eq!(table["captions"][0]["$ref"], "#/texts/0");
    assert_eq!(table["children"][0], table["captions"][0]);
    assert_eq!(m.0["texts"][0]["parent"]["$ref"], "#/tables/0");
    assert_eq!(d.to_markdown().matches("Limits").count(), 1);
}

#[test]
#[ignore = "converts every attachment twice, including full neural inference when enabled"]
fn repeat_corpus() {
    let root = reference();
    if !root.exists() {
        return;
    }
    fn walk(dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let input = entry.unwrap().path();
            if input.is_dir() {
                walk(&input);
                continue;
            }
            let name = input.display().to_string();
            if name.ends_with(".docling.md")
                || !matches!(
                    input.extension().and_then(|s| s.to_str()),
                    Some(
                        "pdf"
                            | "docx"
                            | "pptx"
                            | "xlsx"
                            | "html"
                            | "htm"
                            | "csv"
                            | "md"
                            | "markdown"
                    )
                )
            {
                continue;
            }
            eprintln!("Checking {name}");
            let first = convert(&input).unwrap();
            let second = convert(&input).unwrap();
            assert!(
                first.markdown(ImageMode::Referenced) == second.markdown(ImageMode::Referenced),
                "{name}"
            );
            assert!(first.to_markdown() == second.to_markdown(), "{name}");
            assert_eq!(first.assets.len(), second.assets.len(), "{name}");
            for (a, b) in first.assets.iter().zip(second.assets.iter()) {
                assert!(a.path == b.path && a.png == b.png, "{name} {}", a.path)
            }
        }
    }
    walk(&root.join("corpus/docs"))
}
