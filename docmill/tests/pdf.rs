use docmill::{Block, parse};
use lopdf::{Document, Object, Stream, dictionary};
fn pdf(contents: &[&str]) -> Vec<u8> {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let cmap=d.add_object(Stream::new(dictionary!{},b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <ffff>\nendcodespacerange\n2 beginbfchar\n<0001> <03A9>\n<0004> <2212>\nendbfchar\n1 beginbfrange\n<0002> <0003> <0041>\nendbfrange\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n".to_vec()));
    let cid=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"Custom","Encoding"=>"Identity-H","ToUnicode"=>cmap,"DescendantFonts"=>vec![dictionary!{"W"=>vec![1.into(),3.into(),500.into()]}.into()]});
    let font=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold","Encoding"=>"WinAnsiEncoding"});
    let image=d.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Image","Width"=>1,"Height"=>1,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},vec![255,0,0]));
    let form=d.add_object(Stream::new(dictionary!{"Subtype"=>"Form","Matrix"=>vec![1.into(),0.into(),0.into(),1.into(),5.into(),10.into()]},b"BT /F 10 Tf 10 10 Td (Nested) Tj ET".to_vec()));
    let mut kids = vec![];
    for s in contents {
        let stream = d.add_object(Stream::new(dictionary! {}, s.as_bytes().to_vec()));
        kids.push(Object::Reference(d.add_object(
            dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream},
        )));
    }
    d.objects.insert(pages,dictionary!{"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"MediaBox"=>vec![0.into(),0.into(),400.into(),500.into()],"Resources"=>dictionary!{"Font"=>dictionary!{"F"=>font,"D"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>dictionary!{"Type"=>"Encoding","BaseEncoding"=>"WinAnsiEncoding","Differences"=>vec![65.into(),"Euro".into()]}},"M"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Courier"},"C"=>cid},"XObject"=>dictionary!{"Im"=>image,"Form"=>form}}}.into());
    let root = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    d.trailer.set("Root", root);
    let mut v = vec![];
    d.save_to(&mut v).unwrap();
    v
}
#[test]
fn text_state_and_images() {
    let d=parse("pdf",&pdf(&["q 2 0 0 2 20 10 cm BT /C 10 Tf 5 200 Td <000100020003> Tj ET Q BT /F 12 Tf 10 300 Td [(cost) -300 (\\200)] TJ ET /Form Do","q 100 0 0 100 0 0 cm /Im Do Q"])).unwrap();
    let c = &d.pages[0].cells[0];
    assert_eq!(c.text, "ΩAB");
    assert_eq!(c.size, 20.);
    assert_eq!(c.bbox[0], 30.);
    assert_eq!(c.bbox[2], 60.);
    assert!((c.bbox[3] - 90.).abs() < 5.);
    assert!(
        d.pages[0]
            .cells
            .iter()
            .any(|x| x.text == "Nested" && x.bbox[0] == 15.)
    );
    let m = d.to_markdown();
    assert!(
        m.contains("cost €") && !m.contains("<!-- page:") && d.pages[1].number == Some(2),
        "{m}"
    );
    assert!(d.pages[1].no_text && !d.warnings.is_empty());
    assert_eq!(d.assets.len(), 1);
}
#[test]
fn ruled_and_aligned() {
    let d=parse("pdf",&pdf(&["10 400 200 40 re 110 400 m 110 440 l 10 420 m 210 420 l S BT /F 10 Tf 20 425 Td (Name) Tj 100 0 Td (Age) Tj -100 -20 Td (Lee) Tj 100 0 Td (20) Tj ET",
 "BT /F 20 Tf 10 470 Td (Title) Tj /F 10 Tf 0 -40 Td (A) Tj 100 0 Td (B) Tj -100 -15 Td (x) Tj 100 0 Td (y) Tj -100 -15 Td (a) Tj 100 0 Td (b) Tj ET"])).unwrap();
    for p in &d.pages {
        assert!(
            p.blocks
                .iter()
                .any(|b| matches!(b,Block::Table(r) if r[0].len()==2)),
            "{:?}",
            p.blocks
        )
    }
    assert!(d.to_markdown().contains("## Title"))
}
#[test]
fn short_vertical_rules_and_partial_row() {
    let d=parse("pdf",&pdf(&["10 400 200 60 re 110 400 m 110 420 l 110 420 m 110 440 l 110 440 m 110 460 l 10 440 m 210 440 l 110 420 m 210 420 l S BT /F 10 Tf 20 445 Td (Name) Tj 100 0 Td (Qty) Tj -100 -30 Td (Bee) Tj 100 10 Td (20) Tj 0 -20 Td (30) Tj ET"])).unwrap();
    assert!(
        matches!(&d.pages[0].blocks[0],Block::Table(r) if r.len()==3&&r[1][1]=="20"&&r[2][1]=="30"&&r[1][0]=="Bee"&&r[2][0]=="Bee"),
        "{:?}",
        d.pages[0].blocks
    );
}
#[test]
fn running_heads_and_unique_titles() {
    let d = parse(
        "pdf",
        &pdf(&[
            "BT /F 9 Tf 10 490 Td (Book) Tj /F 16 Tf 0 -15 Td (North) Tj ET",
            "BT /F 9 Tf 10 490 Td (Book) Tj /F 16 Tf 0 -15 Td (East) Tj ET",
            "BT /F 9 Tf 10 490 Td (Book) Tj /F 16 Tf 0 -15 Td (West) Tj ET",
        ]),
    )
    .unwrap();
    let m = d.to_markdown();
    assert!(
        m.contains("North") && m.contains("West") && !m.contains("Book"),
        "{m}"
    )
}
#[test]
fn top_body_line_with_kerned_words_stays_in_body() {
    // Each word is its own run, so common words recur at the height of the
    // first body line on every page. Only the repeated head is furniture.
    let lines = [
        ["North", "river"],
        ["East", "valley"],
        ["West", "hills"],
        ["South", "coast"],
    ];
    let pages: Vec<_> = lines
        .iter()
        .map(|[a, b]| {
            format!(
                "BT /F 9 Tf 10 490 Td (Book) Tj ET BT /D 10 Tf 10 465 Td [({a}) -300 (of) -300 (the) -300 ({b})] TJ ET"
            )
        })
        .collect();
    let d = parse(
        "pdf",
        &pdf(&pages.iter().map(String::as_str).collect::<Vec<_>>()),
    )
    .unwrap();
    let m = d.to_markdown();
    for [a, b] in lines {
        assert!(m.contains(&format!("{a} of the {b}")), "{m}");
    }
    assert!(!m.contains("Book"), "{m}");
}
#[test]
fn annotations_and_palette() {
    let mut doc =
        Document::load_mem(&pdf(&["BT /F 10 Tf 10 300 Td (Visit) Tj ET /Im Do"])).unwrap();
    let id = doc.get_pages()[&1];
    let action = dictionary! {"S"=>"URI","URI"=>Object::string_literal("https://example.org/a_b")};
    let link=doc.add_object(dictionary!{"Subtype"=>"Link","Rect"=>vec![9.into(),297.into(),41.into(),311.into()],"A"=>action});
    doc.get_object_mut(id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Annots", vec![Object::Reference(link)]);
    for o in doc.objects.values_mut() {
        if let Ok(st) = o.as_stream_mut()
            && st.dict.has(b"ColorSpace")
        {
            st.dict.set(
                "ColorSpace",
                vec![
                    "Indexed".into(),
                    "DeviceRGB".into(),
                    1.into(),
                    Object::string_literal(vec![0, 0, 0, 0, 200, 0]),
                ],
            );
            st.set_content(vec![1]);
        }
    }
    let mut data = vec![];
    doc.save_to(&mut data).unwrap();
    let d = parse("pdf", &data).unwrap();
    assert!(d.to_markdown().contains("[Visit](https://example.org/a_b)"));
    assert_eq!(
        image::load_from_memory(&d.assets[0].png)
            .unwrap()
            .to_rgb8()
            .as_raw(),
        &[0, 200, 0]
    );
}
#[test]
fn columns_are_read_down_before_across() {
    let bytes = pdf(&[
        "BT /F 9 Tf 10 425 Td (Left first sentence in the book) Tj 200 0 Td (Right first sentence in the book) Tj -200 -14 Td (Left second sentence is longer) Tj 200 0 Td (Right second sentence is longer) Tj -200 -14 Td (Left third sentence wraps here) Tj 200 0 Td (Right third sentence wraps here) Tj ET",
    ]);
    let m = parse("pdf", &bytes).unwrap().to_markdown();
    assert!(
        m.find("Left third").unwrap() < m.find("Right first").unwrap(),
        "{m}"
    )
}
#[test]
fn monospaced_listing() {
    let d=parse("pdf",&pdf(&["BT /M 10 Tf 10 420 Td (let n = 1;) Tj 0 -12 Td (let x = n;) Tj 0 -12 Td (return x;) Tj ET"])).unwrap();
    assert!(
        d.to_markdown()
            .contains("```\nlet n = 1;\nlet x = n;\nreturn x;\n```")
    )
}
#[test]
fn inline_bitmap_and_differences() {
    let b = pdf(&["BI /W 1 /H 1 /CS /RGB /BPC 8 ID abc EI BT /D 10 Tf 10 410 Td (A) Tj ET"]);
    let d = parse("pdf", &b).unwrap();
    assert_eq!(d.assets.len(), 1);
    assert_eq!(d.pages[0].cells[0].text, "€");
}
#[test]
fn rotated_crop() {
    let mut doc = Document::load_mem(&pdf(&["BT /F 10 Tf 50 200 Td (Label) Tj ET"])).unwrap();
    let id = doc.get_pages()[&1];
    let p = doc.get_object_mut(id).unwrap().as_dict_mut().unwrap();
    p.set("Rotate", 90);
    p.set(
        "CropBox",
        vec![20.into(), 100.into(), 380.into(), 420.into()],
    );
    let mut b = vec![];
    doc.save_to(&mut b).unwrap();
    let d = parse("pdf", &b).unwrap();
    let p = &d.pages[0];
    assert_eq!((p.width, p.height), (320., 360.));
    assert_eq!(
        docmill::render_page(&b, 1, 1.).unwrap().dimensions(),
        (320, 360)
    );
    assert_eq!(p.cells[0].bbox[1], 30.);
}

#[test]
fn vector_crop_matches_page_and_owns_labels() {
    let bytes = pdf(&[
        "1 0 0 rg 50 250 180 90 re f 0 g 55 255 m 220 330 l S BT /F 12 Tf 85 280 Td (Axis) Tj 0 -55 Td (Figure 1. Results) Tj 0 -45 Td (Body) Tj ET",
    ]);
    let page = docmill::render_page(&bytes, 1, 2.).unwrap();
    assert_eq!(page.dimensions(), (800, 1000));
    assert_eq!(page.get_pixel(120, 360).0, [255, 0, 0]);
    let d = parse("pdf", &bytes).unwrap();
    let m = d.to_markdown();
    assert_eq!(d.assets.len(), 1, "{m}");
    assert!(
        m.contains("Axis")
            && m.find("Axis") > m.find("<!-- image -->")
            && d.pages[0].cells.iter().any(|c| c.text == "Axis")
            && m.contains("Body")
    );
    assert!(m.find("Figure 1. Results").unwrap() < m.find("<!-- image -->").unwrap());
    let crop = image::load_from_memory(&d.assets[0].png).unwrap().to_rgb8();
    assert!((350..410).contains(&crop.width()));
    assert!(crop.pixels().any(|p| p.0 == [255, 0, 0]));
}

#[test]
fn render_rejects_invalid_requests() {
    let b = pdf(&[""]);
    for (n, s) in [(0, 1.), (2, 1.), (1, f32::NAN), (1, -1.), (1, 500.)] {
        assert!(docmill::render_page(&b, n, s).is_err());
    }
}
#[test]
fn mixed_figure_uses_one_asset() {
    let b = pdf(&[
        "BT /F 10 Tf 60 420 Td (Figure 4.) Tj 0 -13 Td (Annotations) Tj ET 60 250 m 240 250 l 240 400 l 60 400 l h S q 80 0 0 60 100 310 cm /Im Do Q 80 270 m 180 340 l S BT /F 10 Tf 80 280 Td (Point A) Tj 0 -100 Td (Afterwards) Tj ET",
    ]);
    let d = parse("pdf", &b).unwrap();
    let m = d.to_markdown();
    assert_eq!(d.assets.len(), 1, "{m}");
    assert_eq!(m.matches("<!-- image -->").count(), 1);
    assert!(m.contains("Afterwards") && m.contains("Annotations"));
    let crop = image::load_from_memory(&d.assets[0].png).unwrap().to_rgb8();
    assert!(crop.width() > 300 && crop.height() > 260);
    assert!(crop.pixels().any(|p| p.0 == [255, 0, 0]));
    assert!(crop.pixels().any(|p| p.0 == [0, 0, 0]));
}
#[test]
fn uncaptioned_vector_plot_is_separate_from_prose() {
    let b = pdf(&[
        "60 250 m 60 380 l S 60 250 m 270 250 l S 70 270 m 90 280 l 110 310 l 130 290 l 150 330 l 170 310 l 190 350 l 210 340 l 230 360 l 250 330 l S BT /F 9 Tf 130 234 Td (Time) Tj 0 -42 Td (Following text) Tj ET",
    ]);
    let d = parse("pdf", &b).unwrap();
    let m = d.to_markdown();
    assert_eq!(d.assets.len(), 1, "{m}");
    assert!(m.contains("Following text"));
    let crop = image::load_from_memory(&d.assets[0].png).unwrap();
    assert!(
        crop.width() >= 420 && crop.height() >= 290,
        "{} x {} {m}",
        crop.width(),
        crop.height()
    );
}

#[cfg(not(feature = "full"))]
#[test]
fn multirow_panel_keeps_subcaptions_in_one_crop() {
    let mut content = String::new();
    for (i, (x, y)) in [(20, 320), (220, 320), (20, 180), (220, 180)]
        .into_iter()
        .enumerate()
    {
        content += &format!(
            "{x} {y} 145 100 re S BT /F 9 Tf {x} {} Td (Figure {}. Measurement) Tj ET ",
            y - 14,
            i + 1
        );
    }
    let doc = parse("pdf", &pdf(&[&content])).unwrap();
    assert_eq!(doc.assets.len(), 1);
    assert!(doc.to_markdown().contains("Figure 4. Measurement"));
}

// Two boxed plots with evenly spaced tick values share one figure title.
// Each plot becomes its own picture; a ruled grid full of numbers stays text.
#[cfg(not(feature = "full"))]
#[test]
fn plots_under_one_title_are_separate_pictures() {
    let mut content = String::new();
    for x in [30, 220] {
        content += &format!("{x} 300 150 100 re S ");
        for y in [325, 350, 375] {
            content += &format!("{x} {y} m {} {y} l S ", x + 150);
        }
        content += &format!(
            "{x} 300 m {} 340 l {} 360 l {} 395 l S BT /D 8 Tf ",
            x + 50,
            x + 100,
            x + 150
        );
        for (i, v) in ["0", "5", "10", "15"].iter().enumerate() {
            content += &format!("1 0 0 1 {} 288 Tm ({v}) Tj ", x - 2 + 50 * i as i32);
        }
        for (i, v) in ["0", "1", "2"].iter().enumerate() {
            content += &format!("1 0 0 1 {} {} Tm ({v}) Tj ", x - 12, 297 + 50 * i);
        }
        content += "ET ";
    }
    content += "BT /D 9 Tf 1 0 0 1 120 262 Tm (Figure 1. Gain and phase) Tj ET ";
    // A ruled grid of values: numbers sit both inside and under the rules.
    content += "30 120 340 90 re S 30 150 m 370 150 l S 30 180 m 370 180 l S BT /D 8 Tf ";
    for row in 0..4 {
        for col in 0..5 {
            content += &format!(
                "1 0 0 1 {} {} Tm ({}) Tj ",
                40 + 70 * col,
                190 - 30 * row,
                10 * row + col
            );
        }
    }
    content += "ET";
    let d = parse("pdf", &pdf(&[&content])).unwrap();
    let m = d.to_markdown();
    assert_eq!(d.assets.len(), 2, "{m}");
    assert!(m.contains("Figure 1. Gain and phase"), "{m}");
    assert!(m.contains("34"), "{m}");
}

#[test]
fn adjacent_registers_preserve_centered_columns_and_pages() {
    let page = "BT /F 9 Tf 25 430 Td (Bit) Tj 100 0 Td (Mode) Tj 100 0 Td (Rate) Tj -200 -14 Td (10) Tj 94 0 Td (Active) Tj 106 0 Td (Fast) Tj -200 -14 Td (11) Tj 100 0 Td (Idle) Tj 100 0 Td (Slow) Tj ET";
    let d = parse("pdf", &pdf(&[page, page])).unwrap();
    for (i, p) in d.pages.iter().enumerate() {
        assert_eq!(p.number, Some(i + 1));
        assert!(
            p.blocks
                .iter()
                .any(|b| matches!(b,Block::Table(g) if g.len()==3 && g[1]==["10","Active","Fast"]))
        );
    }
}

#[test]
fn tables_with_same_width_and_intervening_text() {
    let bytes = pdf(&[
        "10 400 200 40 re 110 400 m 110 440 l 10 420 m 210 420 l S 10 320 200 40 re 110 320 m 110 360 l 10 340 m 210 340 l S BT /F 10 Tf 20 425 Td (A) Tj 100 0 Td (B) Tj -100 -20 Td (First) Tj 100 0 Td (-8) Tj -100 -22 Td (Between) Tj 0 -38 Td (C) Tj 100 0 Td (D) Tj -100 -20 Td (Second) Tj 100 0 Td (+2) Tj ET",
    ]);
    let doc = parse("pdf", &bytes).unwrap();
    let m = doc.to_markdown();
    assert!(
        m.find("First").unwrap() < m.find("Between").unwrap()
            && m.find("Between").unwrap() < m.find("Second").unwrap(),
        "{m}"
    );
    assert_eq!(
        doc.pages[0]
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Table(_)))
            .count(),
        2,
        "{m}"
    );
}

#[test]
fn script_spacing_and_page_provenance() {
    let bytes = pdf(&["BT /F 10 Tf 20 400 Td (I) Tj /F 7 Tf 3 Ts (2) Tj /F 10 Tf 0 Ts (C) Tj ET"]);
    let d = parse("pdf", &bytes).unwrap();
    let model = d.model(docmill::ImageMode::Placeholder);
    assert!(d.to_markdown().contains("I2C"));
    let prov = &model.0["texts"][0]["prov"][0];
    assert_eq!(prov["page_no"], 1);
    assert_eq!(prov["bbox"]["l"], 20.0);
    let spaced = docmill::parse_with_options(
        "pdf",
        &bytes,
        docmill::Options {
            docling_spacing: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        spaced.to_markdown().contains("I 2 C"),
        "{}",
        spaced.to_markdown()
    );
}

#[test]
fn unicode_minus_is_distinct_from_hyphen() {
    let b = pdf(&[r"BT /C 10 Tf 20 400 Td <0004> Tj /F 10 Tf (40 \260C) Tj ET"]);
    let d = parse("pdf", &b).unwrap();
    assert!(d.to_markdown().contains("−40 °C"), "{}", d.to_markdown());
    assert!(d.to_text().contains("−40 °C"));
}

#[test]
fn strict_removes_picture_text_but_keeps_the_caption() {
    let bytes = pdf(&[
        "50 250 180 90 re S 55 255 m 220 330 l S BT /F 12 Tf 85 280 Td (A) Tj /F 7 Tf -3 Ts (6) Tj /F 12 Tf 0 Ts 0 -55 Td (Figure 1. Signals) Tj ET",
    ]);
    let doc = docmill::parse("pdf", &bytes).unwrap();
    let model = doc.model(docmill::ImageMode::Placeholder);
    let pic = &model.0["pictures"][0];
    assert_eq!(pic["children"].as_array().unwrap().len(), 2);
    assert!(doc.to_markdown().contains("<!-- image -->\n\n> A6"));
    assert!(doc.to_text().contains("A6"));
    let strict = docmill::parse_with_options(
        "pdf",
        &bytes,
        docmill::Options {
            strict_docling: true,
            ..Default::default()
        },
    )
    .unwrap();
    let graph = strict.model(docmill::ImageMode::Placeholder);
    let p = &graph.0["pictures"][0];
    assert_eq!(p["children"], p["captions"]);
    assert_eq!(strict.to_markdown(), "Figure 1. Signals\n\n<!-- image -->");
    assert!(strict.pages[0].cells.iter().any(|c| c.text == "6"));
}

#[test]
fn embedding_page_progress_limits_and_cancellation() {
    use docmill::{Error, Limit, Options, convert_bytes};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    let data = pdf(&[
        "BT /F 10 Tf 20 200 Td (First) Tj ET",
        "",
        "BT /F 10 Tf 20 200 Td (Third) Tj ET",
    ]);
    let calls = Arc::new(Mutex::new(vec![]));
    let sink = calls.clone();
    let mut opts = Options {
        max_pages: Some(2),
        page_markers: true,
        progress: Some(Arc::new(move |done, total| {
            sink.lock().unwrap().push((done, total))
        })),
        ..Default::default()
    };
    assert!(matches!(
        convert_bytes(&data, "some.pdf", &opts),
        Err(Error::TooLarge {
            limit: Limit::Pages,
            maximum: 2,
            actual: 3
        })
    ));
    assert!(calls.lock().unwrap().is_empty());
    opts.max_pages = Some(3);
    let doc = convert_bytes(&data, "some.pdf", &opts).unwrap();
    // Reading and layout share the count; a value may repeat as one hands
    // over to the other.
    let mut seen = calls.lock().unwrap().clone();
    seen.dedup();
    assert_eq!(seen, [(1, 3), (2, 3), (3, 3)]);
    assert!(doc.to_markdown().contains("<!-- page: 3 -->"));
    calls.lock().unwrap().clear();
    let flag = Arc::new(AtomicBool::new(false));
    opts.cancel = Some(flag.clone());
    let sink = calls.clone();
    opts.progress = Some(Arc::new(move |done, total| {
        sink.lock().unwrap().push((done, total));
        flag.store(true, Ordering::Release);
    }));
    assert!(matches!(
        convert_bytes(&data, "some.pdf", &opts),
        Err(Error::Cancelled)
    ));
    assert_eq!(&*calls.lock().unwrap(), &[(1, 3)]);
}

#[test]
fn progress_rises_through_reading_and_layout() {
    use docmill::{Options, convert_bytes};
    use std::sync::{Arc, Mutex};
    let page = "BT /F 10 Tf 20 200 Td (Some text) Tj ET";
    let data = pdf(&[page; 12]);
    let calls = Arc::new(Mutex::new(vec![]));
    let sink = calls.clone();
    let opts = Options {
        progress: Some(Arc::new(move |done, total| {
            sink.lock().unwrap().push((done, total))
        })),
        ..Default::default()
    };
    convert_bytes(&data, "some.pdf", &opts).unwrap();
    let calls = calls.lock().unwrap();
    assert!(calls.iter().all(|&(_, total)| total == 12), "{calls:?}");
    assert!(calls.windows(2).all(|w| w[0].0 <= w[1].0), "{calls:?}");
    assert_eq!(calls.last(), Some(&(12, 12)));
    // Reading reports before layout does: the reading share of twelve
    // pages is 6, and layout adds only above it.
    let reading = calls.iter().filter(|c| c.0 > 0 && c.0 <= 6).count();
    assert!(reading >= 2, "{calls:?}");
    assert!(calls.iter().filter(|c| c.0 > 0 && c.0 < 12).count() >= 8);
}

#[test]
fn reject_encrypted_pdf_unless_the_user_password_is_empty() {
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    let bytes = pdf(&["BT /F 10 Tf 20 200 Td (Example) Tj ET"]);
    for user_password in ["secret", ""] {
        let mut d = Document::load_mem(&bytes).unwrap();
        let id = Object::string_literal(b"0123456789ABCDEF".to_vec());
        d.trailer.set("ID", vec![id.clone(), id]);
        let version = EncryptionVersion::V1 {
            document: &d,
            owner_password: "other",
            user_password,
            permissions: Permissions::PRINTABLE,
        };
        d.encrypt(&EncryptionState::try_from(version).unwrap())
            .unwrap();
        let mut out = vec![];
        d.save_to(&mut out).unwrap();
        let result = docmill::convert_bytes(&out, "encrypted.pdf", &Default::default());
        if user_password.is_empty() {
            // Permission-only encryption: readers open it without a prompt.
            assert!(result.unwrap().to_markdown().contains("Example"));
            continue;
        }
        assert!(
            result
                .as_ref()
                .unwrap_err()
                .to_string()
                .contains("password")
        );
        assert!(
            matches!(result, Err(docmill::Error::EncryptedPdf)),
            "{result:?}"
        );
    }
}

#[test]
fn continued_tables_keep_only_their_printed_rows() {
    // A table continued across a page break without a printed header must
    // not gain the preceding page's header: the row count is what the page
    // shows, as in Docling.
    let start = "20 15 350 60 re 125 15 m 125 75 l 20 55 m 370 55 l 20 35 m 370 35 l S BT /F 10 Tf 25 60 Td (Device) Tj 107 0 Td (Setting) Tj /D 10 Tf -107 -20 Td (Red) Tj 107 0 Td (Slow) Tj -107 -20 Td (Blue) Tj 107 0 Td (Fast) Tj ET";
    let rest = "20 410 350 40 re 125 410 m 125 450 l 20 430 m 370 430 l S BT /D 10 Tf 25 437 Td (Green) Tj 107 0 Td (Low) Tj /D 10 Tf -107 -20 Td (Brown) Tj 107 0 Td (High) Tj ET";
    for page in [
        rest.to_string(),
        rest.replacen("/D", "/F", 1),
        rest.replace("125", "105"),
    ] {
        let doc = parse("pdf", &pdf(&[start, &page])).unwrap();
        let g = doc.pages[1]
            .blocks
            .iter()
            .find_map(|b| {
                if let Block::Table(g) = b {
                    Some(g)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(g[0][0], "Green", "{g:?}");
        assert_eq!(g.len(), 2, "{g:?}");
    }
}

// A part name set larger than the caption sits inside the schematic,
// with wires on both sides. Only a heading with no linework beside it
// bounds the drawing above its caption.
#[cfg(not(feature = "full"))]
#[test]
fn large_part_label_stays_inside_its_schematic() {
    let b = pdf(&[
        "BT /F 14 Tf 20 470 Td (6 Peripheral Schematic) Tj ET 230 410 20 15 re S 240 360 m 240 410 l S 240 425 m 240 440 l S BT /D 7 Tf 255 415 Td (R1) Tj ET 60 300 120 100 re S 30 350 m 60 350 l S 180 350 m 300 350 l S 240 350 m 240 360 l S BT /F 14 Tf 105 345 Td (U1) Tj ET 100 260 m 100 300 l S 90 260 m 110 260 l S 30 350 m 30 270 l S BT /F 9 Tf 100 235 Td (Figure 6-1. Peripheral Schematic) Tj /F 10 Tf -80 -35 Td (- The pull-up resistor keeps the enable pin high at power-up on all modules.) Tj ET",
    ]);
    let d = parse("pdf", &b).unwrap();
    let p = &d.pages[0];
    let rects = p
        .blocks
        .iter()
        .zip(&p.bounds)
        .filter(|(b, _)| matches!(b, Block::Picture(_)))
        .map(|(_, r)| *r)
        .collect::<Vec<_>>();
    assert_eq!(rects.len(), 1, "{:?}", p.blocks);
    let [_, top, _, bottom] = rects[0];
    assert!(top < 62. && bottom > 238. && bottom < 265., "{rects:?}");
}

// Several captioned drawings in one picture, and matrix codes. The
// layout model of the full build decides these pages itself.
#[cfg(not(feature = "full"))]
mod captioned_drawings {
    use super::*;

    fn pictures(d: &docmill::Document) -> Vec<[f32; 4]> {
        let p = &d.pages[0];
        p.blocks
            .iter()
            .zip(&p.bounds)
            .filter(|(b, _)| matches!(b, Block::Picture(_)))
            .map(|(_, r)| *r)
            .collect()
    }

    /// A small timing diagram: two signal rows with edges and dashed markers.
    fn waveform(x: i32, y: i32) -> String {
        let mut s = String::new();
        for (k, name) in ["EN", "OUT"].iter().enumerate() {
            let b = y + 60 - 35 * k as i32;
            s += &format!(
                "{x} {b} m {} {b} l {} {} l {} {} l {} {b} l {} {b} l S BT /D 6 Tf {} {} Td ({name}) Tj ET ",
                x + 40,
                x + 40 + 6 * k as i32,
                b + 14,
                x + 100,
                b + 14,
                x + 100 + 8 * k as i32,
                x + 150,
                x - 2,
                b + 4
            );
        }
        for dx in [40, 100] {
            s += &format!(
                "[2 2] 0 d {} {} m {} {} l S [] 0 d ",
                x + dx,
                y,
                x + dx,
                y + 80
            );
        }
        s
    }

    // Two drawings side by side, each over its own caption set in capitals,
    // are two pictures, each tight around its own drawing.
    #[test]
    fn side_by_side_drawings_keep_their_own_captions() {
        let content = format!(
            "BT /F 10 Tf 20 470 Td (The output follows the enable input after a short delay.) Tj ET {}{}BT /D 8 Tf 40 280 Td (FIGURE 1-1: Enable Timing) Tj 170 0 Td (FIGURE 1-2: Disable Timing) Tj ET BT /F 10 Tf 20 240 Td (Both delays are measured from the midpoint of the input edge.) Tj ET",
            waveform(30, 300),
            waveform(215, 300)
        );
        let d = parse("pdf", &pdf(&[&content])).unwrap();
        let rects = pictures(&d);
        assert_eq!(rects.len(), 2, "{rects:?}");
        assert!(rects.iter().any(|r| r[0] > 15. && r[2] < 195.), "{rects:?}");
        assert!(
            rects.iter().any(|r| r[0] > 200. && r[2] < 380.),
            "{rects:?}"
        );
        assert!(
            rects.iter().all(|r| r[1] > 110. && r[3] < 210.),
            "{rects:?}"
        );
    }

    // Captions set as titles above their drawings belong to the drawing
    // below them, not to the one above.
    #[test]
    fn titles_above_stacked_drawings_own_the_drawing_below() {
        let content = format!(
            "BT /F 10 Tf 20 480 Td (Switching characteristics are shown below.) Tj ET BT /D 8 Tf 20 447 Td (Figure 5 - Turn-on Timing) Tj ET {}BT /D 8 Tf 20 337 Td (Figure 6 - Turn-off Timing) Tj ET {}BT /F 10 Tf 20 200 Td (Both delays are measured from the midpoint of the input edge.) Tj ET",
            waveform(100, 360),
            waveform(100, 250)
        );
        let d = parse("pdf", &pdf(&[&content])).unwrap();
        let rects = pictures(&d);
        assert_eq!(rects.len(), 2, "{rects:?}");
        // Top-left origin: the first drawing spans 60..140, the second 170..250.
        assert!(rects.iter().any(|r| r[1] > 50. && r[3] < 150.), "{rects:?}");
        assert!(
            rects.iter().any(|r| r[1] > 160. && r[3] < 260.),
            "{rects:?}"
        );
    }

    /// A page whose resources hold one image, `Q`, of the given samples.
    fn pdf_with_image(
        content: &str,
        width: i64,
        height: i64,
        mask: bool,
        data: Vec<u8>,
    ) -> Vec<u8> {
        let mut d = Document::with_version("1.5");
        let pages = d.new_object_id();
        let font = d.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
        let mut info =
            dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>width,"Height"=>height};
        if mask {
            info.set("ImageMask", true);
            info.set("BitsPerComponent", 1);
        } else {
            info.set("ColorSpace", "DeviceGray");
            info.set("BitsPerComponent", 8);
        }
        let image = d.add_object(Stream::new(info, data));
        let stream = d.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
        let page = d.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream});
        d.objects.insert(pages, dictionary!{"Type"=>"Pages","Count"=>1,"Kids"=>vec![Object::Reference(page)],"MediaBox"=>vec![0.into(),0.into(),400.into(),500.into()],"Resources"=>dictionary!{"Font"=>dictionary!{"F"=>font},"XObject"=>dictionary!{"Q"=>image}}}.into());
        let root = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        d.trailer.set("Root", root);
        let mut v = vec![];
        d.save_to(&mut v).unwrap();
        v
    }

    /// A deterministic 25 by 25 module pattern with three finder squares.
    fn modules() -> Vec<Vec<bool>> {
        let mut seed = 7u32;
        let mut grid = vec![vec![false; 25]; 25];
        for row in grid.iter_mut() {
            for v in row.iter_mut() {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                *v = seed >> 16 & 1 == 1;
            }
        }
        for (x, y) in [(0, 0), (18, 0), (0, 18)] {
            for i in 0..7 {
                for j in 0..7 {
                    grid[y + i][x + j] = i == 0
                        || i == 6
                        || j == 0
                        || j == 6
                        || (2..=4).contains(&i) && (2..=4).contains(&j);
                }
            }
        }
        grid
    }

    const BODY: &str = "BT /F 10 Tf 20 300 Td (Low-dropout regulator with enable input and soft start.) Tj 0 -14 Td (The output stays within one percent over load and temperature.) Tj ET";

    // A QR code drawn as small filled squares on one pitch is a picture.
    #[test]
    fn vector_matrix_code_is_a_picture() {
        let mut content = String::from("0 g ");
        for (i, row) in modules().iter().enumerate() {
            for (j, &dark) in row.iter().enumerate() {
                if dark {
                    content += &format!(
                        "{} {} 2.4 2.4 re ",
                        300. + 2.4 * j as f32,
                        480. - 2.4 * (i + 1) as f32
                    );
                }
            }
        }
        content += "f ";
        content += BODY;
        let d = parse("pdf", &pdf(&[&content])).unwrap();
        let rects = pictures(&d);
        assert_eq!(rects.len(), 1, "{rects:?}");
        let [l, t, r, b] = rects[0];
        assert!(
            (l - 300.).abs() < 1.
                && (t - 20.).abs() < 1.
                && (r - 360.).abs() < 1.
                && (b - 80.).abs() < 1.,
            "{rects:?}"
        );
    }

    // A QR code painted as a stencil mask in a page corner is a picture, not
    // an ornament.
    #[test]
    fn stencil_matrix_code_is_a_picture() {
        let grid = modules();
        let size = 25 * 4;
        let stride = (size as usize).div_ceil(8);
        let mut data = vec![0xffu8; stride * size as usize];
        for y in 0..size as usize {
            for x in 0..size as usize {
                if grid[y / 4][x / 4] {
                    data[y * stride + x / 8] &= !(0x80 >> (x % 8));
                }
            }
        }
        let content = format!("q 60 0 0 60 320 420 cm /Q Do Q {BODY}");
        let d = parse("pdf", &pdf_with_image(&content, size, size, true, data)).unwrap();
        let rects = pictures(&d);
        assert_eq!(rects.len(), 1, "{rects:?}");
        assert!(
            (rects[0][0] - 320.).abs() < 1. && (rects[0][1] - 20.).abs() < 1.,
            "{rects:?}"
        );
    }

    // One image can hold two drawings, each captioned under its half: each
    // caption gets its own part, cut along the blank gutter.
    #[test]
    fn one_image_with_two_captioned_drawings_is_cut() {
        let (w, h) = (360usize, 100usize);
        let mut data = vec![255u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let left = (10..160).contains(&x);
                let right = (200..350).contains(&x);
                let edge = y % 25 == 5 || x % 30 == 15;
                if (left || right) && (10..90).contains(&y) && edge {
                    data[y * w + x] = 0;
                }
            }
        }
        let content = String::from(
            "q 360 0 0 100 20 300 cm /Q Do Q BT /F 8 Tf 40 288 Td (Figure 3. Inverting Amplifier) Tj 190 0 Td (Figure 4. Buffer) Tj ET BT /F 10 Tf 20 250 Td (Both circuits use the same supply.) Tj ET",
        );
        let d = parse(
            "pdf",
            &pdf_with_image(&content, w as i64, h as i64, false, data),
        )
        .unwrap();
        let rects = pictures(&d);
        assert_eq!(rects.len(), 2, "{rects:?}");
        assert!(
            rects.iter().any(|r| r[0] >= 29. && r[2] <= 181.),
            "{rects:?}"
        );
        assert!(
            rects.iter().any(|r| r[0] >= 219. && r[2] <= 371.),
            "{rects:?}"
        );
    }
}
