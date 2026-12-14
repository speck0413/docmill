//! Pages without a text layer, OCR, and program listings. Every input is
//! generated here; no scanned datasheet is committed.
use docmill::{ImageMode, OcrMode, Options, parse, parse_with_options, render_page};
use lopdf::{Document, Object, Stream, dictionary};

/// One page per content stream, with Helvetica as /F and Courier as /M.
fn text_pdf(contents: &[&str], width: i64, height: i64) -> Vec<u8> {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let mut kids = vec![];
    for s in contents {
        let stream = d.add_object(Stream::new(dictionary! {}, s.as_bytes().to_vec()));
        kids.push(Object::Reference(d.add_object(
            dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream},
        )));
    }
    d.objects.insert(pages, dictionary! {"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"MediaBox"=>vec![0.into(),0.into(),width.into(),height.into()],"Resources"=>dictionary!{"Font"=>dictionary!{"F"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"},"M"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Courier"}}}}.into());
    let root = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    d.trailer.set("Root", root);
    let mut v = vec![];
    d.save_to(&mut v).unwrap();
    v
}

/// Wrap a greyscale bitmap as the only content of a page, as a scanner
/// does.
fn image_pdf(img: &image::GrayImage, width: f32, height: f32) -> Vec<u8> {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let mut picture = Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>img.width() as i64,"Height"=>img.height() as i64,"ColorSpace"=>"DeviceGray","BitsPerComponent"=>8},
        img.as_raw().clone(),
    );
    picture.compress().unwrap();
    let picture = d.add_object(picture);
    let content = format!("q {width} 0 0 {height} 0 0 cm /Im Do Q");
    let stream = d.add_object(Stream::new(dictionary! {}, content.into_bytes()));
    let page = d.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream,"MediaBox"=>vec![0.into(),0.into(),width.into(),height.into()],"Resources"=>dictionary!{"XObject"=>dictionary!{"Im"=>picture}}});
    d.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Count"=>1,"Kids"=>vec![page.into()]}.into(),
    );
    let root = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    d.trailer.set("Root", root);
    let mut v = vec![];
    d.save_to(&mut v).unwrap();
    v
}

/// A page of printed text, rasterized and stored as an image-only page.
fn scanned() -> Vec<u8> {
    let page = text_pdf(
        &[
            "BT /F 16 Tf 40 220 Td (Voltage regulator datasheet) Tj 0 -30 Td (Maximum input voltage 36 V) Tj 0 -30 Td (Quiescent current 25 uA) Tj ET",
        ],
        400,
        260,
    );
    let img = image::DynamicImage::from(render_page(&page, 1, 3.).unwrap()).to_luma8();
    image_pdf(&img, 400., 260.)
}

fn options(ocr: OcrMode) -> Options {
    Options {
        ocr,
        ..Default::default()
    }
}

#[test]
fn image_only_page_is_flagged_when_ocr_is_off() {
    let d = parse_with_options("pdf", &scanned(), options(OcrMode::Off)).unwrap();
    assert!(d.pages[0].no_text && !d.pages[0].ocr);
    assert!(
        d.warnings
            .iter()
            .any(|w| w.starts_with("page 1: no extractable text")),
        "{:?}",
        d.warnings
    );
    let graph = d.model(ImageMode::Placeholder).0;
    assert_eq!(graph["pages"]["1"]["docmill__text_layer"], "none");
    assert!(d.to_markdown().contains("[Page 1 has no text layer]"));
}

#[test]
fn ocr_mode_parses() {
    assert_eq!("auto".parse::<OcrMode>(), Ok(OcrMode::Auto));
    assert_eq!("off".parse::<OcrMode>(), Ok(OcrMode::Off));
    assert_eq!("force".parse::<OcrMode>(), Ok(OcrMode::Force));
    assert!("always".parse::<OcrMode>().is_err());
}

#[test]
fn scanned_page_is_read_by_ocr() {
    let d = parse("pdf", &scanned()).unwrap();
    // Builds without models report that OCR was skipped, once.
    if let Some(w) = d.warnings.iter().find(|w| w.starts_with("OCR skipped")) {
        assert!(d.pages[0].no_text);
        assert_eq!(
            d.warnings
                .iter()
                .filter(|w| w.starts_with("OCR skipped"))
                .count(),
            1
        );
        eprintln!("skipping OCR checks: {w}");
        return;
    }
    assert!(d.pages[0].ocr && !d.pages[0].no_text);
    let md = d.to_markdown();
    for phrase in ["Voltage regulator datasheet", "Maximum input voltage 36 V"] {
        assert!(md.contains(phrase), "{md}");
    }
    let graph = d.model(ImageMode::Placeholder).0;
    assert_eq!(graph["pages"]["1"]["docmill__text_layer"], "ocr");
    assert!(
        d.warnings
            .iter()
            .any(|w| w == "page 1: no usable text layer, text recognized by OCR")
    );
}

/// A scanned drawing sheet with a few labels stays a picture; its words go
/// with it instead of replacing it.
#[test]
fn scanned_drawing_stays_a_picture() {
    let page = text_pdf(
        &[
            "4 w 60 60 1080 780 re S 2 w 200 300 m 500 300 l 500 600 l S 700 200 200 300 re S 700 60 440 160 re S BT /F 20 Tf 720 180 Td (Drawing title: Pump housing) Tj 0 -30 Td (Scale 1:2  Sheet 1 of 1) Tj 0 -30 Td (Material aluminium 6061) Tj ET",
        ],
        1200,
        900,
    );
    let img = image::DynamicImage::from(render_page(&page, 1, 2.).unwrap()).to_luma8();
    let d = parse("pdf", &image_pdf(&img, 1200., 900.)).unwrap();
    if d.warnings.iter().any(|w| w.starts_with("OCR skipped")) {
        return;
    }
    let graph = d.model(ImageMode::Placeholder).0;
    assert_eq!(graph["pictures"].as_array().unwrap().len(), 1, "{graph}");
    let md = d.to_markdown();
    assert!(md.contains("Pump housing"), "{md}");
}

#[test]
fn good_text_layer_is_kept() {
    let page = text_pdf(
        &["BT /F 12 Tf 40 200 Td (Native text stays native) Tj ET"],
        400,
        260,
    );
    let d = parse("pdf", &page).unwrap();
    assert!(!d.pages[0].ocr);
    assert!(d.pages[0].cells.iter().all(|c| c.font == "Helvetica"));
    assert!(d.to_markdown().contains("Native text stays native"));
}

#[test]
fn numbered_listing_in_a_frame_is_code_not_a_table() {
    let mut s = String::from(
        "10 60 380 150 re S 10 60 m 40 60 l 40 210 l S BT /M 8 Tf 44 200 Td (Examples: blink/blink.c) Tj ET",
    );
    let lines = [
        "int main() {",
        "    gpio_init(LED);",
        "    while (true) {",
        "        gpio_put(LED, 1);",
        "    }",
        "}",
    ];
    for (i, line) in lines.iter().enumerate() {
        let y = 186 - i as i64 * 12;
        s += &format!(
            " BT /M 8 Tf 14 {y} Td ({}) Tj ET BT /M 8 Tf 44 {y} Td ({line}) Tj ET",
            i + 7
        );
    }
    s += " BT /F 10 Tf 10 40 Td (The loop toggles the LED.) Tj ET";
    let d = parse("pdf", &text_pdf(&[&s], 400, 260)).unwrap();
    let md = d.to_markdown();
    assert!(!md.contains('|'), "{md}");
    assert!(
        md.contains("```\nExamples: blink/blink.c\n7 int main() {\n8     gpio_init(LED);\n9     while (true) {\n10         gpio_put(LED, 1);\n11     }\n12 }\n```"),
        "{md}"
    );
    let graph = d.model(ImageMode::Placeholder).0;
    let code = graph["texts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["label"] == "code")
        .expect("code item");
    assert_eq!(code["code_language"], "unknown");
    assert!(
        code["text"]
            .as_str()
            .unwrap()
            .contains("\n8     gpio_init(LED);\n")
    );
    assert!(graph["tables"].as_array().unwrap().is_empty());
}
