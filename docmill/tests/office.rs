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
const W: &str = "xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'";
fn word_package(body: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let document = format!("<w:document {W}><w:body>{body}</w:body></w:document>");
    let mut rels = String::from(
        "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'>",
    );
    for (i, (name, _)) in extra.iter().enumerate() {
        let kind = name.trim_start_matches("word/").trim_end_matches(".xml");
        rels += &format!(
            "<Relationship Id='rId{i}' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}' Target='{}'/>",
            &name[5..]
        );
    }
    rels += "</Relationships>";
    let mut parts = vec![
        (
            "_rels/.rels",
            "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='r1' Type='http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument' Target='word/document.xml'/></Relationships>",
        ),
        ("word/document.xml", document.as_str()),
        ("word/_rels/document.xml.rels", rels.as_str()),
    ];
    parts.extend_from_slice(extra);
    package(&parts)
}
#[test]
fn word() {
    let styles = format!(
        "<w:styles {W}><w:style w:type='paragraph' w:default='1' w:styleId='Normal'><w:name w:val='Normal'/></w:style><w:style w:type='paragraph' w:styleId='Heading1'><w:name w:val='heading 1'/><w:pPr><w:outlineLvl w:val='0'/></w:pPr></w:style></w:styles>"
    );
    let numbering = format!(
        "<w:numbering {W}><w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'><w:numFmt w:val='bullet'/><w:lvlText w:val='o'/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId='1'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='lowerRoman'/><w:lvlText w:val='%1)'/></w:lvl></w:abstractNum><w:num w:numId='3'><w:abstractNumId w:val='0'/></w:num><w:num w:numId='4'><w:abstractNumId w:val='1'/></w:num></w:numbering>"
    );
    let body = "<w:p><w:pPr><w:pStyle w:val='Heading1'/></w:pPr><w:r><w:t>Intro</w:t></w:r></w:p>\
        <w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='3'/></w:numPr></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r></w:p>\
        <w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='4'/></w:numPr></w:pPr><w:r><w:t>First</w:t></w:r></w:p>\
        <w:p><w:pPr><w:numPr><w:ilvl w:val='0'/><w:numId w:val='4'/></w:numPr></w:pPr><w:r><w:t>Second</w:t></w:r></w:p>\
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A_B</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc></w:tr>\
        <w:tr><w:tc><w:tcPr><w:gridSpan w:val='2'/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    let bytes = word_package(
        body,
        &[
            ("word/styles.xml", styles.as_str()),
            ("word/numbering.xml", numbering.as_str()),
        ],
    );
    let m = parse("docx", &bytes).unwrap().to_markdown();
    assert_eq!(
        m,
        "## Intro\n\n- **Bold**\n\n- i) First\n- ii) Second\n\n| A_B   | C    |\n|-------|------|\n| wide  | wide |"
    )
}
#[test]
fn word_hides_vanished_text_and_reads_equations() {
    let body = "<w:p><w:r><w:t xml:space='preserve'>Shown </w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>hidden</w:t></w:r></w:p>\
        <w:p><m:oMath xmlns:m='http://schemas.openxmlformats.org/officeDocument/2006/math'><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f></m:oMath></w:p>";
    let m = parse("docx", &word_package(body, &[]))
        .unwrap()
        .to_markdown();
    assert_eq!(m, "Shown\n\n$$\\frac{a}{b}$$")
}
#[test]
fn word_skips_shapes_it_cannot_draw() {
    // Docling without LibreOffice adds nothing for a shape; docmill follows it.
    let body = "<w:p><w:r><w:drawing><wp:anchor xmlns:wp='http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing'><a:graphic xmlns:a='http://schemas.openxmlformats.org/drawingml/2006/main'><a:graphicData><wps:wsp xmlns:wps='http://schemas.microsoft.com/office/word/2010/wordprocessingShape'/></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r><w:r><w:t>After</w:t></w:r></w:p>";
    let d = parse("docx", &word_package(body, &[])).unwrap();
    assert_eq!(d.to_markdown(), "After");
    assert!(!d.to_json().contains("\"picture\""));
}
