use docmill::{Document, parse};
fn read(kind: &str, s: &str) -> Document {
    parse(kind, s.as_bytes()).unwrap()
}
#[test]
fn csv_preserves_digits_and_quotes() {
    let md = read("csv", "sep=;\r\nA;B\r\n0001;\"x;y|z\"\r\n").to_markdown();
    assert!(md.contains("0001") && md.contains("x;y&#124;z") && md.contains("|----"));
}
#[test]
fn html_semantics() {
    let d = read(
        "html",
        "<nav>skip</nav><h1>A_B &amp; C</h1><p hidden>X</p><p><a href='x_y'><strong>Go</strong></a> <code>i_j</code></p><ul><li>outer<ul><li>inner</li></ul></li></ul><table><caption>Data</caption><tr><th rowspan=2>Id<th colspan=2>Groups<tr><th>A<th>B<tr><td>1<td>2<td>3</table>",
    );
    let m = d.to_markdown();
    assert!(
        m.starts_with(
            "# A\\_B &amp; C\n\n[**Go**](x_y) `i_j`\n\n- outer\n    - inner\n\nData\n\n|   Id"
        ),
        "{m}"
    );
    assert!(m.contains("Groups - B") && !m.contains("Id - Id"));
}
#[test]
fn markdown_structure() {
    let m = read(
        "md",
        "Intro\n\n## Top\n\n2. step\n\n```rust\nx_y\n```\n\n|a|b|\n|---|---|\n|1|2|",
    )
    .to_markdown();
    assert!(
        m.starts_with("Intro\n\n## Top\n\n2. step\n\n```rust\nx_y\n```\n\n|   a"),
        "{m}"
    );
}
#[test]
fn asset() {
    let d = read(
        "html",
        "<figure><img src='data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=='><figcaption>Tiny</figcaption></figure>",
    );
    // Docling does not fetch HTML images, data URIs included.
    assert!(d.assets.is_empty());
    assert!(d.to_markdown().starts_with("Tiny\n\n<!-- image -->"));
}
#[test]
fn nested_style_and_definition_link() {
    let m=read("html","<p><b><strong>Hey</strong></b></p><dl><dt><code><a href='a_b'>x_y</a></code></dt><dd>test</dd></dl>").to_markdown();
    assert_eq!(m, "**Hey**\n\n- [**x\\_y**](a_b)\n    - test")
}
#[test]
fn local_image_output() {
    let dir = std::env::temp_dir().join(format!("docmill-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbImage::new(3, 4).save(dir.join("a.png")).unwrap();
    let path = dir.join("Test A.md");
    std::fs::write(&path, "![alt](a.png)\n\n![alt](https://example.org/b.png)").unwrap();
    let doc = docmill::convert(&path).unwrap();
    let p = doc.write(dir.join("out")).unwrap();
    assert_eq!(doc.assets.len(), 1);
    assert_eq!(doc.warnings.len(), 1);
    let m = std::fs::read_to_string(&p).unwrap();
    assert!(m.contains("Test%20A_artifacts/image_000000_"));
    assert!(p.parent().unwrap().join(&doc.assets[0].path).exists());
    std::fs::remove_dir_all(dir).unwrap()
}

#[test]
fn markdown_heading_runs_and_code_indent() {
    let d = read(
        "md",
        "# One **two** and [three](a_b)\n\n```python\n    x = 1\n```",
    );
    assert_eq!(
        d.to_markdown(),
        "# One **two** and [three](a_b)\n\n```python\n    x = 1\n```"
    );
    assert_eq!(d.to_text(), "One two and three\n\n    x = 1");
}
#[test]
fn blank_numeric_columns_and_ragged_csv() {
    let d = read("csv", "ID,Nom,Max\n0001,,3.003\n0002\n");
    assert_eq!(
        d.to_markdown(),
        "|   ID | Nom   |   Max |\n|------|-------|-------|\n| 0001 |       | 3.003 |\n| 0002 |       |       |"
    );
    let d = read("csv", "");
    assert_eq!(d.to_markdown(), "");
    assert_eq!(
        d.model(docmill::ImageMode::Placeholder).0["tables"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}
#[test]
fn furniture_retained_in_json() {
    let doc = read("html", "<p>Banner</p><h1>Article</h1><p>Here</p>");
    assert_eq!(doc.to_markdown(), "# Article\n\nHere");
    let m = doc.model(docmill::ImageMode::Placeholder);
    assert_eq!(m.0["texts"][0]["content_layer"], "furniture");
    assert_eq!(m.0["texts"][0]["text"], "Banner");
}

#[test]
fn compact_tables_preserve_values() {
    let d = read(
        "csv",
        "Identifier,Nominal,Notes\n00001234,-1.00000002,A|B\n00005678,,C",
    );
    let graph = d.model(docmill::ImageMode::Placeholder);
    let compact = graph.export_markdown(
        docmill::ImageMode::Placeholder,
        docmill::MarkdownOptions {
            compact_tables: true,
            page_markers: false,
        },
    );
    assert_eq!(
        compact,
        "| Identifier | Nominal | Notes |\n| - | - | - |\n| 00001234 | -1.00000002 | A&#124;B |\n| 00005678 |  | C |"
    );
    assert!(compact.len() < d.to_markdown().len());
}
