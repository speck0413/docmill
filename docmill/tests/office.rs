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
fn sheet() {
    let b = package(&[
        (
            "xl/workbook.xml",
            "<workbook><sheet name='Sales' id='x'/></workbook>",
        ),
        (
            "xl/_rels/workbook.xml.rels",
            "<R><Relationship Id='x' Target='/xl/worksheets/s.xml'/></R>",
        ),
        ("xl/sharedStrings.xml", "<sst><si><t>Title</t></si></sst>"),
        (
            "xl/worksheets/s.xml",
            "<worksheet><row><c r='B1' t='s'><v>0</v></c><c r='C1' t='inlineStr'><is><t>Q</t></is></c></row><row><c r='B2'><v>3</v></c></row></worksheet>",
        ),
    ]);
    let d = parse("xlsx", &b).unwrap();
    assert_eq!(d.pages[0].name, "Sales");
    assert!(d.to_markdown().contains("Title"))
}
#[test]
fn general_numbers() {
    let b = package(&[
        (
            "xl/workbook.xml",
            "<workbook><sheet name='A' id='x'/></workbook>",
        ),
        (
            "xl/_rels/workbook.xml.rels",
            "<R><Relationship Id='x' Target='a.xml'/></R>",
        ),
        (
            "xl/a.xml",
            "<worksheet><row><c r='A1'><v>2.300000000000001</v></c><c r='B1'><v>2.3456789012345</v></c></row></worksheet>",
        ),
    ]);
    let m = parse("xlsx", &b).unwrap().to_markdown();
    assert!(m.contains("2.3 ") && m.contains("2.3456789012345"), "{m}")
}

#[test]
fn sheet_progress_and_limits() {
    use docmill::{Error, Limit, Options, convert_bytes};
    use std::sync::{Arc, Mutex};
    let source = package(&[
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="r"><sheets><sheet r:id="a" name="One"/><sheet r:id="b" name="Two"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<R><Relationship Id="a" Target="s1.xml"/><Relationship Id="b" Target="s2.xml"/></R>"#,
        ),
        ("xl/s1.xml", "<worksheet><sheetData/></worksheet>"),
        ("xl/s2.xml", "<worksheet><sheetData/></worksheet>"),
    ]);
    let log = Arc::new(Mutex::new(vec![]));
    let sink = log.clone();
    let mut options = Options {
        max_pages: Some(1),
        progress: Some(Arc::new(move |done, total| {
            sink.lock().unwrap().push((done, total))
        })),
        ..Default::default()
    };
    assert!(matches!(
        convert_bytes(&source, "data.xlsx", &options),
        Err(Error::TooLarge {
            limit: Limit::Pages,
            ..
        })
    ));
    assert!(log.lock().unwrap().is_empty());
    options.max_pages = Some(2);
    let doc = convert_bytes(&source, "data.xlsx", &options).unwrap();
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(&*log.lock().unwrap(), &[(1, 2), (2, 2)]);
}

#[test]
fn merged_title_is_not_a_header_path() {
    let b = package(&[
        (
            "xl/workbook.xml",
            "<workbook><sheet name='Panel' id='x'/></workbook>",
        ),
        (
            "xl/_rels/workbook.xml.rels",
            "<R><Relationship Id='x' Target='s1.xml'/></R>",
        ),
        (
            "xl/s1.xml",
            r#"<worksheet>
       <row><c r="B4" t="inlineStr"><is><t>Range</t></is></c></row>
       <row><c r="B5" t="inlineStr"><is><t>Input</t></is></c><c r="C5" t="inlineStr"><is><t>Output</t></is></c></row>
       <row><c r="B6"><v>1.5</v></c><c r="C6"><v>6</v></c></row>
       <row><c r="B7" t="inlineStr"><is><t>Common</t></is></c></row>
       <mergeCells><mergeCell ref="B4:C4"/><mergeCell ref="B7:C7"/></mergeCells></worksheet>"#,
        ),
    ]);
    let d = parse("xlsx", &b).unwrap();
    let s = d.to_markdown();
    assert!(
        s.starts_with("Range\n\n| Input") && s.matches("Range").count() == 1,
        "{s}"
    );
    let g = d.model(docmill::ImageMode::Placeholder);
    assert_eq!(g.0["tables"][0]["data"]["num_rows"], 3);
    assert_eq!(g.0["tables"][0]["data"]["table_cells"][1]["text"], "Output");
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
