use std::{fs, process::Command};

#[test]
fn describe_index_and_version_without_opening_an_input() {
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_docmill"))
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    for args in [&["--help"][..], &["convert", "--help"], &["convert", "-h"]] {
        let help = run(args);
        for flag in [
            "--index",
            ".index.json",
            "--strict-docling",
            "--page-markers",
        ] {
            assert!(help.contains(flag), "{args:?}: {flag}");
        }
    }
    assert!(run(&["eval", "--help"]).contains("docmill eval"));
    assert_eq!(
        run(&["--version"]).trim(),
        concat!("docmill ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn export_and_replay() {
    let dir = std::env::temp_dir().join(format!("docmill-exports-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    // Markdown, as Docling does not fetch HTML images.
    let source = dir.join("source.one.md");
    fs::write(
        &source,
        "# Test_A\n\n![](data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==)\n",
    )
    .unwrap();
    let convert = |file: &str, opts: &[&str]| {
        let status = Command::new(env!("CARGO_BIN_EXE_docmill"))
            .current_dir(&dir)
            .args(["convert", file, "-o", "out"])
            .args(opts)
            .status()
            .unwrap();
        assert!(status.success())
    };
    convert(
        "source.one.md",
        &["--to", "json", "--image-export-mode", "embedded"],
    );
    convert(
        "out/source.one.json",
        &[
            "--from",
            "docling-json",
            "--to",
            "md",
            "--image-export-mode",
            "referenced",
        ],
    );
    let path = dir.join("out/source.one.md");
    let first = fs::read_to_string(&path).unwrap();
    let asset = dir.join("out").join(
        first
            .split_once("![Image](")
            .unwrap()
            .1
            .trim_end_matches(')'),
    );
    let bytes = fs::read(&asset).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
    fs::remove_file(&asset).unwrap();
    convert("source.one.md", &["--image-export-mode", "referenced"]);
    assert_eq!(fs::read(&asset).unwrap(), bytes);
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    convert("source.one.md", &["--to", "text"]);
    assert_eq!(
        fs::read_to_string(dir.join("out/source.one.txt")).unwrap(),
        "Test_A"
    );
    convert("source.one.md", &["--image-export-mode", "placeholder"]);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# Test\\_A\n\n<!-- image -->"
    );
    fs::remove_dir_all(dir).unwrap()
}

#[test]
fn write_an_index_beside_each_markdown_mode() {
    let dir = std::env::temp_dir().join(format!("docmill-index-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("a.b.html");
    fs::write(&source,r#"<h1>A_B</h1><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="><table><caption>Data</caption><tr><th>One<th>Two<tr><td>3<td>4</table>"#).unwrap();
    for images in ["referenced", "placeholder", "embedded"] {
        for markers in [true, false] {
            for compact in [true, false] {
                let mut c = Command::new(env!("CARGO_BIN_EXE_docmill"));
                c.current_dir(&dir)
                    .args([
                        "convert",
                        "a.b.html",
                        "--index",
                        "--image-export-mode",
                        images,
                        "-o",
                    ])
                    .arg(dir.join("out"));
                if markers {
                    c.arg("--page-markers");
                }
                if compact {
                    c.arg("--compact-tables");
                }
                assert!(c.status().unwrap().success());
                let md = fs::read_to_string(dir.join("out/a.b.md")).unwrap();
                let index: docmill::AgentIndex =
                    serde_json::from_slice(&fs::read(dir.join("out/a.b.index.json")).unwrap())
                        .unwrap();
                assert_eq!(index.counts.lines, md.lines().count());
                assert_eq!(index.headings[0].line, 1);
                assert_eq!(index.figures[0].first_line, 3);
                let table = &index.tables[0];
                assert_eq!(table.caption.as_deref(), Some("Data"));
                assert_eq!(table.header, ["One", "Two"]);
                assert_eq!(
                    md.lines()
                        .nth(table.last_line - 1)
                        .unwrap()
                        .replace(' ', ""),
                    "|3|4|"
                );
            }
        }
    }
    let result = Command::new(env!("CARGO_BIN_EXE_docmill"))
        .current_dir(&dir)
        .args([
            "convert", "a.b.html", "--index", "--to", "json", "-o", "other",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn replay_indexes_source_bytes_and_strict_mode_omits_only_label_children() {
    use serde_json::{Value, json};
    let dir = std::env::temp_dir().join(format!("docmill-replay-index-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let graph = json!({
        "schema_name":"DoclingDocument",
        "body":{"self_ref":"#/body","label":"unspecified","children":[{"$ref":"#/pictures/0"},{"$ref":"#/texts/2"}]},
        "pictures":[{"self_ref":"#/pictures/0","label":"picture","prov":[{"page_no":1}],
            "meta":{"docmill__label_rows":[1]},"captions":[{"$ref":"#/texts/0"}],
            "children":[{"$ref":"#/texts/0"},{"$ref":"#/texts/1"}]}],
        "texts":[
            {"self_ref":"#/texts/0","label":"caption","text":"Pins","parent":{"$ref":"#/pictures/0"}},
            {"self_ref":"#/texts/1","label":"text","text":"A6","parent":{"$ref":"#/pictures/0"}},
            {"self_ref":"#/texts/2","label":"text","text":"After","parent":{"$ref":"#/body"},"prov":[{"page_no":2}]}
        ]
    });
    let bytes = serde_json::to_vec(&graph).unwrap();
    fs::write(dir.join("source.json"), &bytes).unwrap();
    let run = |flags: &[&str]| {
        let status = Command::new(env!("CARGO_BIN_EXE_docmill"))
            .current_dir(&dir)
            .args([
                "convert",
                "source.json",
                "--from",
                "docling-json",
                "--image-export-mode",
                "placeholder",
                "-o",
                "out",
            ])
            .args(flags)
            .status()
            .unwrap();
        assert!(status.success());
    };
    run(&["--index", "--page-markers"]);
    let index: docmill::AgentIndex =
        serde_json::from_slice(&fs::read(dir.join("out/source.index.json")).unwrap()).unwrap();
    assert_eq!(
        index.source,
        docmill::IndexSource::new("source.json", &bytes)
    );
    let f = &index.figures[0];
    assert_eq!((f.first_line, f.last_line), (5, 7));
    assert_eq!(f.labels, ["A6"]);
    run(&["--index", "--strict-docling"]);
    assert_eq!(
        fs::read_to_string(dir.join("out/source.md")).unwrap(),
        "Pins\n\n<!-- image -->\n\nAfter"
    );
    run(&["--to", "json", "--strict-docling"]);
    let d: Value = serde_json::from_slice(&fs::read(dir.join("out/source.json")).unwrap()).unwrap();
    assert_eq!(d["pictures"][0]["children"], d["pictures"][0]["captions"]);
    assert_eq!(d["texts"].as_array().unwrap().len(), 2);
    assert_eq!(d["body"]["children"][1]["$ref"], "#/texts/1");
    assert_eq!(d["texts"][1]["text"], "After");
    assert_eq!(d["texts"][1]["self_ref"], "#/texts/1");
    fs::remove_dir_all(dir).unwrap();
}
