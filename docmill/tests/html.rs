//! Inline formatting, byte decoding and optional, read-only compatibility checks.
use docmill::{ImageMode, convert, parse};
use std::{env, fs, path::PathBuf};

#[test]
fn charset_and_bom_precedence() {
    let examples: &[(&[u8],&str)]=&[
      (b"<meta charset=ISO-8859-1><p>R\xe9sistance 8 \xb5ohm", "Résistance 8 µohm"),
      (b"<META content='text/html; Charset = windows-1251' HTTP-EQUIV=Content-Type><p>\xf2\xee\xea","ток"),
      // Docling folds curly quotes to straight ones in HTML.
      (b"<!-- <meta charset=utf-8> --><p>\x93Input\x94 \x80","\"Input\" €"),
      (b"\xef\xbb\xbf<meta charset=windows-1252><p>\xe2\x82\xac","€"),
      (b"<meta charset='utf-8'><p>\xc3\xa9", "é"),
      (b"<meta charset='bogus'><p>\x80", "€"),
      (b"<meta charset=windows-1252><p>\xc3\xa9", "Ã©"),
    ];
    for &(html, want) in examples {
        assert_eq!(parse("html", html).unwrap().to_markdown(), want);
    }
    let utf16 = [0xfeffu16]
        .into_iter()
        .chain("<p>電圧</p>".encode_utf16())
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<u8>>();
    assert_eq!(parse("htm", &utf16).unwrap().to_markdown(), "電圧");
    assert!(parse("html", b"<meta charset=utf-8><p>\xff").is_err());
    assert!(parse("md", b"text\xff").is_err());
}

#[test]
fn integration_store_exact_when_available() {
    // Both trees are optional and only located through the environment.
    let suffix = "docs/php/manual/v8.4";
    let (Some(originals), Some(refs)) = (
        env::var_os("DOCMILL_ORIGINALS").map(|p| PathBuf::from(p).join(suffix)),
        env::var_os("DOCMILL_FINDINGS")
            .map(|p| PathBuf::from(p).join("stores/docling/md").join(suffix)),
    ) else {
        return;
    };
    if !refs.is_dir() || !originals.is_dir() {
        return;
    }
    let mut errors = vec![];
    let mut count = 0;
    for path in fs::read_dir(refs)
        .unwrap()
        .map(|r| r.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
    {
        let source = originals
            .join(path.file_name().unwrap())
            .with_extension("html");
        if !source.is_file() {
            continue;
        }
        // In the supplied integration store, an image with no fetchable source
        // is filled with an empty block. The exporter still emits its placeholder.
        let received = convert(&source)
            .unwrap()
            .markdown(ImageMode::Placeholder)
            .replace("<!-- image -->", "");
        let expected = fs::read_to_string(&path).unwrap();
        count += 1;
        if received != expected {
            errors.push(source.file_name().unwrap().to_owned())
        }
    }
    assert!(
        errors.is_empty(),
        "{} differ in {count}: {errors:?}",
        errors.len()
    );
}

#[test]
fn whitespace_boundaries_and_definition_styles() {
    let d = parse(
        "html",
        br#"<h1>API</h1><p><span><i>open</i>
       <i>stream</i></span> <code>arg</code>
       <a href="t">type</a></p>
       <dl><dt><em>value</em></dt><dd>Stored</dd>
       <dt><code>a_b</code> (<a href="i">integer</a>)</dt><dd>Constant</dd></dl>
       <ul><li><code><a href="k">key_id</a></code></li></ul>
       <img src="missing" alt="Sample output">"#,
    )
    .unwrap();
    let s = d.to_markdown();
    assert!(s.contains("*open* *stream* `arg` [type](t)"), "{s}");
    assert!(s.contains("- ***value***\n    - Stored"), "{s}");
    assert!(s.contains("**`a_b`** **(**[**integer**](i)**)**"), "{s}");
    assert!(s.contains("[key\\_id](k)"), "{s}");
    assert!(s.ends_with("Sample output\n\n<!-- image -->"), "{s}");
}

#[test]
fn description_content_keeps_its_list_owner() {
    let s = parse(
        "html",
        br#"<dl><dt>Channels</dt>
        <dd>Modes<table><tr><th>Name</th><th>Tag</th></tr><tr><td>A</td><td>B</td></tr></table></dd>
        <dt>Options</dt><dd><ul><li>one</li><li>two</li></ul></dd></dl>"#,
    )
    .unwrap()
    .to_markdown();
    assert!(
        s.contains("- **Channels**\n    - Modes\n\n      | Name"),
        "{s}"
    );
    assert!(
        s.ends_with("- **Options**\n    -   - one\n        - two"),
        "{s}"
    );
}

#[test]
fn cell_lists_and_listings_stay_in_the_cell() {
    // PHP manual pages put lists and code listings in table cells.
    let s = parse(
        "html",
        br#"<table><tr><th>Key</th><th>Meaning</th></tr>
        <tr><td>p_sign_posn</td><td><ul><li>0 - Parentheses</li><li>1 - Sign first</li></ul></td></tr>
        <tr><td>-c</td><td>Path, e.g.:<pre>$ php -c /etc/
$ php -c x.ini</pre>Else defaults.</td></tr></table>"#,
    )
    .unwrap()
    .to_markdown();
    assert!(s.contains("| - 0 - Parentheses - 1 - Sign first "), "{s}");
    assert!(
        s.contains("| Path, e.g.:  ``` $ php -c /etc/ $ php -c x.ini ```  Else defaults. |"),
        "{s}"
    );
}

#[test]
fn follows_docling_html_parser_tree() {
    // Docling parses with Python's html.parser: a `<p>` holds a `<div>`, a
    // `<?php` line is a processing instruction, content before the first
    // heading is furniture, and an item's text runs into its listing.
    let s = parse(
        "html",
        br#"<html><head><title>T</title></head><body><p>Intro <q>said</q> it&nbsp;&mdash;ok</p><h2>Sec</h2><p>a<div>b</div>c</p><pre class="php">
<?php echo 1;
</pre><ul><li>one<pre>x = 1</pre></li></ul></body></html>"#,
    )
    .unwrap()
    .to_markdown();
    assert_eq!(s, "## Sec\n\na\n\nb\n\nc\n\n```php\nonex = 1\n```");
}
