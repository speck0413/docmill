//! PowerPoint, read the way Docling's PowerPoint backend reads it.
use docmill::{ImageMode, parse, parse_with_options};
use std::io::{Cursor, Write};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart""#;
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A presentation with one slide holding `shapes`, plus `extra` parts.
fn deck(shapes: &str, slide_rels: &str, extra: &[(&str, String)]) -> Vec<u8> {
    let mut parts = vec![
        (
            "_rels/.rels".to_owned(),
            format!(
                r#"<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{RT}/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#
            ),
        ),
        (
            "ppt/presentation.xml".to_owned(),
            format!(
                r#"<p:presentation {NS}><p:sldIdLst><p:sldId id="256" r:id="rId7"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#
            ),
        ),
        (
            "ppt/_rels/presentation.xml.rels".to_owned(),
            format!(
                r#"<Relationships xmlns="{RELS}"><Relationship Id="rId7" Type="{RT}/slide" Target="slides/slide1.xml"/></Relationships>"#
            ),
        ),
        (
            "ppt/slides/slide1.xml".to_owned(),
            format!(r#"<p:sld {NS}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>"#),
        ),
        (
            "ppt/slides/_rels/slide1.xml.rels".to_owned(),
            format!(r#"<Relationships xmlns="{RELS}">{slide_rels}</Relationships>"#),
        ),
    ];
    parts.extend(extra.iter().map(|(n, s)| ((*n).to_owned(), s.clone())));
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, s) in &parts {
        w.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(s.as_bytes()).unwrap()
    }
    w.finish().unwrap().into_inner()
}

fn shape(id: u32, y: i64, ph: &str, body: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s{id}"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="{y}"/><a:ext cx="100" cy="100"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/>{body}</p:txBody></p:sp>"#
    )
}

#[test]
fn titles_lists_and_reading_order() {
    let shapes = [
        // Stored first, drawn below the title: read after it.
        shape(
            3,
            2000000,
            "",
            r#"<a:p><a:pPr><a:buChar char="•"/></a:pPr><a:r><a:t>Bullet</a:t></a:r></a:p><a:p><a:pPr lvl="1"><a:buAutoNum type="alphaLcParenR"/></a:pPr><a:r><a:t>Nested</a:t></a:r></a:p><a:p><a:r><a:t>Plain</a:t></a:r><a:br/><a:r><a:t>line</a:t></a:r></a:p>"#,
        ),
        shape(
            2,
            100,
            r#"<p:ph type="title"/>"#,
            r#"<a:p><a:r><a:t>One</a:t></a:r></a:p>"#,
        ),
        shape(
            4,
            6000000,
            r#"<p:ph type="sldNum" idx="12"/>"#,
            r#"<a:p><a:fld id="x" type="slidenum"><a:t>7</a:t></a:fld></a:p>"#,
        ),
    ]
    .concat();
    let d = parse("pptx", &deck(&shapes, "", &[])).unwrap();
    let g = d.model(ImageMode::Placeholder);
    let texts = g.0["texts"].as_array().unwrap();
    let got: Vec<(&str, &str)> = texts
        .iter()
        .map(|t| (t["label"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        got,
        [
            ("title", "One"),
            ("list_item", "Bullet"),
            ("list_item", "Nested"),
            ("paragraph", "Plain line"),
            ("paragraph", "7"),
        ]
    );
    assert_eq!(texts[2]["marker"], "a)");
    assert_eq!(texts[2]["enumerated"], true);
    // The nested list hangs under the item before it.
    assert_eq!(g.0["groups"][2]["parent"]["$ref"], "#/texts/1");
    // Slide numbers are furniture, like page footers.
    assert_eq!(texts[4]["content_layer"], "furniture");
    assert_eq!(g.0["groups"][0]["name"], "slide-0");
    assert_eq!(g.0["pages"]["1"]["size"]["width"], 9144000.0);
}

#[test]
fn speaker_notes_are_in_the_notes_layer_unless_asked_for() {
    let notes = format!(
        r#"<p:notes {NS}><p:cSld><p:spTree>{}{}</p:spTree></p:cSld></p:notes>"#,
        shape(
            2,
            0,
            r#"<p:ph type="hdr"/>"#,
            "<a:p><a:r><a:t>omit</a:t></a:r></a:p>"
        ),
        shape(
            3,
            0,
            r#"<p:ph type="body" idx="1"/>"#,
            "<a:p><a:r><a:t>Emphasize</a:t></a:r><a:r><a:t> this</a:t></a:r></a:p><a:p><a:r><a:t>Conclude</a:t></a:r></a:p>"
        ),
    );
    let b = deck(
        &shape(
            2,
            0,
            r#"<p:ph type="title"/>"#,
            "<a:p><a:r><a:t>Intro</a:t></a:r></a:p>",
        ),
        &format!(
            r#"<Relationship Id="n" Type="{RT}/notesSlide" Target="../notesSlides/notesA.xml"/>"#
        ),
        &[("ppt/notesSlides/notesA.xml", notes)],
    );
    let d = parse("pptx", &b).unwrap();
    assert_eq!(d.to_markdown(), "# Intro");
    let g = d.model(ImageMode::Placeholder);
    assert_eq!(g.0["texts"][1]["content_layer"], "notes");
    assert_eq!(g.0["texts"][1]["text"], "Emphasize this\nConclude");
    let d = parse_with_options(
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
}

#[test]
fn charts_are_pictures_with_their_data() {
    let frame = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="c1"/></a:graphicData></a:graphic></p:graphicFrame>"#;
    let chart = format!(
        r#"<c:chartSpace {NS}><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Ducks</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>Count</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>2019</c:v></c:pt><c:pt idx="1"><c:v>2020</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>120</c:v></c:pt><c:pt idx="1"><c:v>0.5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/></c:barChart><c:catAx><c:axId val="1"/></c:catAx></c:plotArea></c:chart></c:chartSpace>"#
    );
    let b = deck(
        frame,
        &format!(r#"<Relationship Id="c1" Type="{RT}/chart" Target="../charts/chart1.xml"/>"#),
        &[("ppt/charts/chart1.xml", chart)],
    );
    let g = parse("pptx", &b).unwrap().model(ImageMode::Placeholder);
    let pic = &g.0["pictures"][0];
    assert_eq!(g.0["texts"][0]["label"], "caption");
    assert_eq!(pic["captions"][0]["$ref"], "#/texts/0");
    assert_eq!(
        pic["meta"]["classification"]["predictions"][0]["class_name"],
        "bar_chart"
    );
    let cells: Vec<&str> = pic["meta"]["tabular_chart"]["chart_data"]["table_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["text"].as_str().unwrap())
        .collect();
    assert_eq!(cells, ["", "Count", "2019", "120", "2020", "0.5"]);
}

#[test]
fn hidden_shapes_and_slides_leave_the_body() {
    let hidden = shape(2, 0, "", "<a:p><a:r><a:t>Secret</a:t></a:r></a:p>")
        .replace(r#"name="s2"/>"#, r#"name="s2" hidden="1"/>"#);
    let shown = shape(3, 500000, "", "<a:p><a:r><a:t>Shown</a:t></a:r></a:p>");
    let d = parse("pptx", &deck(&(hidden + &shown), "", &[])).unwrap();
    assert_eq!(d.to_markdown(), "Shown");
    let g = d.model(ImageMode::Placeholder);
    assert_eq!(g.0["texts"][0]["content_layer"], "invisible");
}
