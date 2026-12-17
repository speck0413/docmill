//! Excel workbooks read the way Docling's Excel backend reads them.
use docmill::{ImageMode, parse};
use serde_json::Value;
use std::io::{Cursor, Write};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(parts: &[(&str, String)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, s) in parts {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(s.as_bytes()).unwrap()
    }
    w.finish().unwrap().into_inner()
}

/// A workbook with these sheets (name, state, sheetData and more), shared
/// strings, styles and any extra parts.
fn workbook(
    sheets: &[(&str, &str, &str)],
    shared: &[&str],
    styles: Option<&str>,
    extra: &[(&str, String)],
) -> Vec<u8> {
    let mut parts = vec![(
        "[Content_Types].xml",
        String::from(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/></Types>"#,
        ),
    )];
    let entries: String = sheets
        .iter()
        .enumerate()
        .map(|(i, (name, state, _))| {
            format!(
                r#"<sheet name="{name}" sheetId="{}" state="{state}" r:id="s{i}"/>"#,
                i + 1
            )
        })
        .collect();
    parts.push((
        "xl/workbook.xml",
        format!(
            r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets>{entries}</sheets></workbook>"#
        ),
    ));
    let rels: String = (0..sheets.len())
        .map(|i| {
            format!(
                r#"<Relationship Id="s{i}" Type="{REL}/worksheet" Target="worksheets/sheet{}.xml"/>"#,
                i + 1
            )
        })
        .collect();
    parts.push((
        "xl/_rels/workbook.xml.rels",
        format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#),
    ));
    let si: String = shared
        .iter()
        .map(|s| format!("<si><t>{s}</t></si>"))
        .collect();
    parts.push((
        "xl/sharedStrings.xml",
        format!(r#"<sst xmlns="{MAIN}">{si}</sst>"#),
    ));
    if let Some(s) = styles {
        parts.push((
            "xl/styles.xml",
            format!(r#"<styleSheet xmlns="{MAIN}">{s}</styleSheet>"#),
        ));
    }
    let names: Vec<String> = (1..=sheets.len())
        .map(|i| format!("xl/worksheets/sheet{i}.xml"))
        .collect();
    for (i, (_, _, body)) in sheets.iter().enumerate() {
        parts.push((
            names[i].as_str(),
            format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{REL}">{body}</worksheet>"#),
        ));
    }
    parts.extend(extra.iter().cloned());
    package(&parts)
}

fn graph(bytes: &[u8]) -> Value {
    parse("xlsx", bytes)
        .unwrap()
        .model(ImageMode::Placeholder)
        .0
}
fn texts(table: &Value) -> Vec<&str> {
    table.get("data").unwrap_or(table)["table_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["text"].as_str().unwrap())
        .collect()
}

#[test]
fn sheets_become_groups_and_pages() {
    let b = workbook(
        &[(
            "Sales",
            "visible",
            r#"<sheetData><row r="1"><c r="B1" t="s"><v>0</v></c><c r="C1" t="inlineStr"><is><t>Q</t></is></c></row><row r="2"><c r="B2"><v>3</v></c></row></sheetData>"#,
        )],
        &["Title"],
        None,
        &[],
    );
    let g = graph(&b);
    assert_eq!(g["groups"][0]["name"], "Sales");
    assert_eq!(g["groups"][0]["label"], "sheet");
    assert_eq!(texts(&g["tables"][0]), ["Title", "Q", "3", ""]);
    assert_eq!(g["tables"][0]["prov"][0]["bbox"]["l"], 1.0);
    assert_eq!(g["pages"]["1"]["size"]["width"], 3.0);
    assert_eq!(g["pages"]["1"]["size"]["height"], 2.0);
}

#[test]
fn numbers_print_as_python_and_formats_apply() {
    let styles = r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="&quot;$&quot;#,##0.00"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="10"/><xf numFmtId="14"/><xf numFmtId="164"/></cellXfs>"#;
    let b = workbook(
        &[(
            "A",
            "visible",
            r#"<sheetData><row r="1"><c r="A1"><v>2.300000000000001</v></c><c r="B1" s="1"><v>0.125</v></c><c r="C1" s="2"><v>45689</v></c><c r="D1" s="3"><v>1234.5</v></c><c r="E1" t="b"><v>1</v></c><c r="F1"><v>1E-5</v></c></row></sheetData>"#,
        )],
        &[],
        Some(styles),
        &[],
    );
    let g = graph(&b);
    assert_eq!(
        texts(&g["tables"][0]),
        [
            "2.300000000000001",
            "12.50%",
            "2025-02-01",
            "$1,234.50",
            "True",
            "1e-05"
        ]
    );
}

#[test]
fn page_limits_and_progress() {
    use docmill::{Error, Limit, Options, convert_bytes};
    use std::sync::{Arc, Mutex};
    let source = workbook(
        &[
            ("One", "visible", "<sheetData/>"),
            ("Two", "visible", "<sheetData/>"),
        ],
        &[],
        None,
        &[],
    );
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
    let g = doc.model(ImageMode::Placeholder).0;
    assert_eq!(g["pages"].as_object().unwrap().len(), 2);
    assert_eq!(&*log.lock().unwrap(), &[(1, 2), (2, 2)]);
}

#[test]
fn merged_section_label_becomes_text() {
    let b = workbook(
        &[(
            "Panel",
            "visible",
            r#"<sheetData>
       <row r="4"><c r="B4" t="inlineStr"><is><t>Range</t></is></c></row>
       <row r="5"><c r="B5" t="inlineStr"><is><t>Input</t></is></c><c r="C5" t="inlineStr"><is><t>Output</t></is></c></row>
       <row r="6"><c r="B6"><v>1.5</v></c><c r="C6"><v>6</v></c></row>
       <row r="7"><c r="B7" t="inlineStr"><is><t>Common</t></is></c></row></sheetData>
       <mergeCells><mergeCell ref="B4:C4"/><mergeCell ref="B7:C7"/></mergeCells>"#,
        )],
        &[],
        None,
        &[],
    );
    let g = graph(&b);
    assert_eq!(g["texts"][0]["text"], "Range");
    assert_eq!(g["texts"][0]["prov"][0]["bbox"]["t"], 3.0);
    let t = &g["tables"][0];
    assert_eq!(t["data"]["num_rows"], 3);
    assert_eq!(texts(t), ["Input", "Output", "1.5", "6", "Common"]);
    assert_eq!(t["data"]["table_cells"][4]["col_span"], 2);
}

#[test]
fn hidden_sheets_are_invisible_and_gaps_split_tables() {
    let b = workbook(
        &[(
            "Secret",
            "hidden",
            r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="3"><c r="A3"><v>2</v></c></row></sheetData>"#,
        )],
        &[],
        None,
        &[],
    );
    let g = graph(&b);
    assert_eq!(g["groups"][0]["content_layer"], "invisible");
    assert_eq!(g["tables"].as_array().unwrap().len(), 2);
    assert_eq!(g["tables"][1]["content_layer"], "invisible");
}

#[test]
fn charts_carry_their_kind_and_data() {
    let c = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    let sheet = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>x</t></is></c><c r="B1" t="inlineStr"><is><t>y</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>a</t></is></c><c r="B2"><v>5</v></c></row></sheetData><drawing r:id="d1"/>"#;
    let b = workbook(
        &[("S", "visible", sheet)],
        &[],
        None,
        &[
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                format!(
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="d1" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/drawings/drawing1.xml",
                format!(
                    r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="{c}" xmlns:r="{REL}"><xdr:twoCellAnchor><xdr:from><xdr:col>3</xdr:col><xdr:row>0</xdr:row></xdr:from><xdr:to><xdr:col>8</xdr:col><xdr:row>9</xdr:row></xdr:to><xdr:graphicFrame><a:graphic><a:graphicData><c:chart r:id="c1"/></a:graphicData></a:graphic></xdr:graphicFrame></xdr:twoCellAnchor></xdr:wsDr>"#
                ),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                format!(
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="c1" Type="{REL}/chart" Target="../charts/chart1.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/charts/chart1.xml",
                format!(
                    r#"<c:chartSpace xmlns:c="{c}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>S!$B$1</c:f></c:strRef></c:tx><c:cat><c:strRef><c:f>S!$A$2:$A$2</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>S!$B$2:$B$2</c:f></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/></c:catAx><c:valAx><c:axId val="2"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#
                ),
            ),
        ],
    );
    let g = graph(&b);
    let p = &g["pictures"][0];
    assert_eq!(
        p["meta"]["classification"]["predictions"][0]["class_name"],
        "bar_chart"
    );
    assert_eq!(
        texts(&p["meta"]["tabular_chart"]["chart_data"]),
        ["", "y", "a", "5"]
    );
    assert_eq!(p["prov"][0]["bbox"]["r"], 9.0);
    assert_eq!(g["texts"][0]["label"], "caption");
    assert_eq!(g["texts"][0]["text"], "Sales");
    assert_eq!(p["captions"][0]["$ref"], "#/texts/0");
}
