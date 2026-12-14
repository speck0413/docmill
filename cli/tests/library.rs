use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn lib_commands_support_agents_and_json() {
    let dir = std::env::temp_dir().join(format!("docmill-library-cli-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |args: &[&str], ok: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_docmill"))
            .current_dir(&dir)
            .args(["lib", "topic.dml"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?} {output:?}");
        output
    };
    let json = |args: &[&str]| {
        let out = run(args, true);
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let csv = b"Pin,Limit\nPORT_A,35uA";
    fs::write(dir.join("pins.csv"), csv).unwrap();
    assert!(
        String::from_utf8(run(&["--help"], true).stdout)
            .unwrap()
            .contains("--json")
    );
    assert!(run(&["list"], false).stdout.is_empty());
    assert!(!dir.join("topic.dml").exists());
    let added = json(&["add", "pins.csv", "--name", "IO data", "--json"]);
    assert_eq!(added["id"], 1);
    assert_eq!(added["name"], "IO data");
    assert_eq!(added["size"], csv.len());
    assert_eq!(json(&["list", "--json"])[0], added);
    let hits = json(&[
        "search", "35 µA", "--doc", "1", "--kind", "table", "--pages", "1-1", "--limit", "1",
        "--json",
    ]);
    let hit = &hits[0];
    assert_eq!(hit["doc_id"], 1);
    assert_eq!(hit["page"], 1);
    assert_eq!(hit["kind"], "table");
    assert_eq!(hit["item_id"], "#/tables/0");
    let chunk = hit["chunk_id"].to_string();
    for sel in [
        ["--chunk", &chunk],
        ["--page", "1"],
        ["--lines", "1-3"],
        ["--table", "#/tables/0"],
    ] {
        let passage = json(&["read", "1", sel[0], sel[1], "--json"]);
        assert!(passage["text"].as_str().unwrap().contains("PORT_A"));
        assert_eq!(passage["truncated"], false);
    }
    let short = json(&["read", "1", "--page", "1", "--max-bytes", "8", "--json"]);
    assert_eq!(short["truncated"], true);
    assert!(short["text"].as_str().unwrap().len() <= 8);
    let raw = json(&["raw", "1", "--json"]);
    use base64::Engine;
    assert_eq!(
        raw["base64"],
        base64::engine::general_purpose::STANDARD.encode(csv)
    );
    let wrote = json(&["raw", "1", "-o", "out.csv", "--json"]);
    assert_eq!(wrote["path"], "out.csv");
    assert_eq!(fs::read(dir.join("out.csv")).unwrap(), csv);
    assert_eq!(run(&["raw", "1"], true).stdout, csv);
    let plain = String::from_utf8(run(&["search", "PORT_A"], true).stdout).unwrap();
    assert!(
        plain.starts_with("p1 ") && plain.contains("PORT_A"),
        "{plain}"
    );
    assert!(
        String::from_utf8(run(&["read", "1", "--page", "1"], true).stdout)
            .unwrap()
            .starts_with("p1 ")
    );
    fs::write(
        dir.join("too-wide.csv"),
        format!("field\n{}\n", "w".repeat(70_000)),
    )
    .unwrap();
    // The converter may reject this width. Even an intercepted unwind
    // must leave a single machine-readable result on the appropriate stream.
    let wide = Command::new(env!("CARGO_BIN_EXE_docmill"))
        .current_dir(&dir)
        .args(["lib", "wide.dml", "add", "too-wide.csv", "--json"])
        .output()
        .unwrap();
    if wide.status.success() {
        assert_eq!(
            serde_json::from_slice::<Value>(&wide.stdout).unwrap()["id"],
            1
        );
        assert!(wide.stderr.is_empty());
    } else {
        assert!(wide.stdout.is_empty());
        assert!(serde_json::from_slice::<Value>(&wide.stderr).unwrap()["error"].is_string());
    }
    for args in [
        &["read", "1", "--lines", "2-1", "--json"][..],
        &["read", "1", "--figure", "0", "--json"],
        &["read", "1", "--page", "1", "--chunk", "1", "--json"],
        &["raw", "1", "-o", "topic.dml", "--json"],
        &["search", "a", "--kind", "bogus", "--json"],
        &["rm", "1", "--unknown", "--json"],
        &["rm", "9", "--json"],
    ] {
        let out = run(args, false);
        assert!(out.stdout.is_empty());
        assert!(serde_json::from_slice::<Value>(&out.stderr).unwrap()["error"].is_string());
    }
    assert_eq!(json(&["rm", "1", "--json"])["removed"], 1);
    assert_eq!(json(&["list", "--json"]), serde_json::json!([]));
    let referenced = json(&["add", "pins.csv", "--by-reference", "--json"]);
    assert!(referenced["reference"].is_string());
    assert_eq!(referenced["id"], 2);
    fs::remove_file(dir.join("pins.csv")).unwrap();
    run(&["raw", "2", "--json"], false);
    run(&["read", "2", "--table", "0"], true);
    run(&["rm", "2"], true);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn lib_add_appends_and_import_and_converted_adds_skip_conversion() {
    let dir = std::env::temp_dir().join(format!("docmill-library-import-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |args: &[&str], ok: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_docmill"))
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?} {output:?}");
        output
    };
    let json = |args: &[&str]| serde_json::from_slice::<Value>(&run(args, true).stdout).unwrap();
    let first = b"Pin,Limit\nPORT_A,35uA\n";
    let second = b"Name,Value\nVALUE_9,3mA\n";
    fs::write(dir.join("a.csv"), first).unwrap();
    fs::write(dir.join("b.csv"), second).unwrap();
    json(&["lib", "t.dml", "add", "a.csv", "--json"]);
    let before = fs::read(dir.join("t.dml")).unwrap();
    json(&["lib", "t.dml", "add", "b.csv", "--json"]);
    // The second add appended. The first document's bytes did not move.
    assert_eq!(
        &fs::read(dir.join("t.dml")).unwrap()[..before.len()],
        before
    );
    run(
        &[
            "convert",
            "b.csv",
            "--index",
            "--image-export-mode",
            "placeholder",
            "--page-markers",
            "--compact-tables",
            "-o",
            "out",
        ],
        true,
    );
    let bare = json(&[
        "lib",
        "t.dml",
        "add",
        "out/b.md",
        "--index",
        "out/b.index.json",
        "--json",
    ]);
    assert_eq!(bare["id"], 3);
    assert_eq!(bare["name"], "b.csv");
    assert_eq!(bare["has_original"], false);
    assert_eq!(bare["size"], 0);
    let refused = run(&["lib", "t.dml", "raw", "3", "--json"], false);
    let error = serde_json::from_slice::<Value>(&refused.stderr).unwrap();
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("without its original")
    );
    let plain = String::from_utf8(run(&["lib", "t.dml", "list"], true).stdout).unwrap();
    assert!(plain.contains("[no original]"), "{plain}");
    let full = json(&[
        "lib",
        "t.dml",
        "add",
        "out/b.md",
        "--index",
        "out/b.index.json",
        "--original",
        "b.csv",
        "--name",
        "again.csv",
        "--json",
    ]);
    assert_eq!(full["has_original"], true);
    assert_eq!(run(&["lib", "t.dml", "raw", "4"], true).stdout, second);
    run(
        &[
            "lib",
            "t.dml",
            "add",
            "out/b.md",
            "--index",
            "out/b.index.json",
            "--original",
            "a.csv",
        ],
        false,
    );
    run(
        &["lib", "t.dml", "add", "a.csv", "--original", "a.csv"],
        false,
    );

    let imported = json(&["lib", "u.dml", "import", "t.dml", "--json"]);
    let listed = json(&["lib", "t.dml", "list", "--json"]);
    assert_eq!(imported, listed);
    assert_eq!(run(&["lib", "u.dml", "raw", "1"], true).stdout, first);
    assert_eq!(run(&["lib", "u.dml", "raw", "2"], true).stdout, second);
    run(&["lib", "u.dml", "raw", "3"], false);
    for id in ["1", "2", "3", "4"] {
        assert_eq!(
            run(&["lib", "t.dml", "read", id, "--page", "1"], true).stdout,
            run(&["lib", "u.dml", "read", id, "--page", "1"], true).stdout
        );
    }
    let again = json(&["lib", "u.dml", "import", "t.dml", "--json"]);
    assert_eq!(again[0]["id"], 5);
    run(&["lib", "u.dml", "import", "u.dml"], false);
    run(&["lib", "u.dml", "import", "missing.dml"], false);
    fs::remove_dir_all(dir).unwrap();
}
