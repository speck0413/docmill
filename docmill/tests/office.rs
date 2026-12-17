use docmill::parse;
use std::io::{Cursor, Write};
fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, s) in parts {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(s.as_bytes()).unwrap()
    }
    w.finish().unwrap().into_inner()
}
#[test]
fn word() {
    let bytes = package(&[(
        "word/document.xml",
        "<document><body><p><pStyle val='Heading1'/><r><t>Intro</t></r></p><p><numPr><ilvl val='1'/><numId val='3'/></numPr><r><b/><t>Bold</t></r></p><tbl><tr><tc><p><r><t>A_B</t></r></p></tc></tr></tbl></body></document>",
    )]);
    let m = parse("docx", &bytes).unwrap().to_markdown();
    assert!(m.starts_with("## Intro\n\n- **Bold**\n\n| A_B"), "{m}")
}
#[test]
fn slides() {
    let b = package(&[
        (
            "ppt/presentation.xml",
            "<presentation xmlns:r='rel'><sldId id='5' r:id='x'/></presentation>",
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            "<R><Relationship Id='x' Target='slides/slide7.xml'/></R>",
        ),
        (
            "ppt/slides/slide7.xml",
            "<sld><sp><ph type='title'/><p><r><t>One</t></r></p></sp><sp><ph/><p><r><t>Two</t></r></p></sp></sld>",
        ),
    ]);
    assert_eq!(parse("pptx", &b).unwrap().to_markdown(), "# One\n\n- Two")
}
#[test]
fn speaker_notes_are_opt_in_and_scoped_to_the_slide() {
    let b = package(&[
        (
            "ppt/presentation.xml",
            "<presentation xmlns:r='rel'><sldId r:id='s'/></presentation>",
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            "<R><Relationship Id='s' Target='slides/slide2.xml'/></R>",
        ),
        (
            "ppt/slides/slide2.xml",
            "<sld><sp><ph type='title'/><p><r><t>Intro</t></r></p></sp></sld>",
        ),
        (
            "ppt/slides/_rels/slide2.xml.rels",
            "<R><Relationship Id='n' Type='urn:rels/notesSlide' Target='../notesSlides/slideA.xml'/></R>",
        ),
        (
            "ppt/notesSlides/slideA.xml",
            r#"<notes>
        <sp><ph type="hdr"/><p><t>omit</t></p></sp><sp><ph type="body"/><p><r><t>Emphasize</t></r><r><t> this</t></r></p><p><t>Conclude</t></p></sp>
        <sp><ph type="sldNum"/><p><t>42</t></p></sp></notes>"#,
        ),
    ]);
    assert_eq!(parse("pptx", &b).unwrap().to_markdown(), "# Intro");
    let d = docmill::parse_with_options(
        "pptx",
        &b,
        docmill::Options {
            speaker_notes: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        d.to_markdown(),
        "# Intro\n\n## Speaker notes\n\nEmphasize this\n\nConclude"
    );
    let g = d.model(docmill::ImageMode::Placeholder);
    assert_eq!(g.0["texts"][2]["prov"][0]["page_no"], 1);
}
