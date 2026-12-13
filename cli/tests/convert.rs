use std::{fs, process::Command};
#[test]
fn export_and_replay() {
    let dir = std::env::temp_dir().join(format!("docmill-exports-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("source.one.html");
    fs::write(&source,r#"<h1>Test_A</h1><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==">"#).unwrap();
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
        "source.one.html",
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
    convert("source.one.html", &["--image-export-mode", "referenced"]);
    assert_eq!(fs::read(&asset).unwrap(), bytes);
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    convert("source.one.html", &["--to", "text"]);
    assert_eq!(
        fs::read_to_string(dir.join("out/source.one.txt")).unwrap(),
        "Test_A"
    );
    convert("source.one.html", &["--image-export-mode", "placeholder"]);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# Test\\_A\n\n<!-- image -->"
    );
    fs::remove_dir_all(dir).unwrap()
}
