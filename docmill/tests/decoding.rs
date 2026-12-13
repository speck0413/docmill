//! Synthetic font programs. No installed fonts, filesystem fixtures or OCR.
use docmill::{ImageMode, parse};
use lopdf::{Document, Object, Stream, dictionary};

fn cid(
    encoding: &str,
    ordering: &str,
    local: &str,
    parent: Option<&str>,
    pages: &[&str],
) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let info = dictionary! {
        "Registry"=>Object::string_literal("Adobe"),
        "Ordering"=>Object::string_literal(ordering),
        "Supplement"=>0,
    };
    let descendant = doc.add_object(dictionary! {
        "Type"=>"Font", "Subtype"=>"CIDFontType2", "BaseFont"=>"Subset",
        "DW"=>500, "W"=>vec![42.into(),43.into(),750.into()], "CIDSystemInfo"=>info
    });
    let mut font = dictionary! {
        "Type"=>"Font", "Subtype"=>"Type0", "BaseFont"=>"Subset",
        "DescendantFonts"=>vec![descendant.into()],
    };
    let encoded: Object = if encoding.contains("begincmap") {
        doc.add_object(Stream::new(dictionary! {}, encoding.as_bytes().to_vec()))
            .into()
    } else {
        encoding.into()
    };
    font.set("Encoding", encoded);
    if !local.is_empty() {
        let mut dict = dictionary! {};
        if let Some(base) = parent {
            dict.set(
                "UseCMap",
                doc.add_object(Stream::new(dictionary! {}, base.as_bytes().to_vec())),
            );
        }
        let stream = Stream::new(dict, format!("begincmap\n{local}\nendcmap\n").into_bytes());
        font.set("ToUnicode", doc.add_object(stream));
    }
    let mut kids = vec![];
    for cmd in pages {
        let data = doc.add_object(Stream::new(dictionary! {}, cmd.as_bytes().to_vec()));
        kids.push(
            doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages_id,"Contents"=>data})
                .into(),
        );
    }
    doc.objects.insert(
        pages_id,
        dictionary! {
            "Type"=>"Pages", "Count"=>kids.len() as i64, "Kids"=>kids,
            "MediaBox"=>vec![0.into(),0.into(),500.into(),600.into()],
            "Resources"=>dictionary!{"Font"=>dictionary!{"X"=>font}}
        }
        .into(),
    );
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages_id});
    doc.trailer.set("Root", root);
    doc.compress();
    let mut buf = vec![];
    doc.save_to(&mut buf).unwrap();
    buf
}

#[test]
fn identity_uses_character_codes_even_with_bad_to_unicode_codespaces() {
    for cs in ["<0000><00ff>", "<00><ff>", "<0000><ffff>"] {
        let cmap = format!(
            "/UnavailableBase usecmap
          1 begincodespacerange {cs} endcodespacerange
          2 beginbfrange <1a80><1a82>[<8f93><5165><03a9>] <1a83><1a85><0030> endbfrange
          3 beginbfchar <1a86><D840DC00> <1a87><004900320043> <1a88><ac00> endbfchar"
        );
        let b = cid(
            "Identity-H",
            "Identity",
            &cmap,
            None,
            &["BT /X 12 Tf 42 320 Td <1a801a811a821a831a841a851a861a871a88> Tj ET"],
        );
        let d = parse("pdf", &b).unwrap();
        assert_eq!(d.pages[0].cells[0].text, "输入Ω012𠀀I2C가");
        assert!(!d.to_json().contains(char::REPLACEMENT_CHARACTER));
    }
}

#[test]
fn indirect_base_and_variable_width_cid_codes() {
    let base = "begincmap 2 beginbfchar <40><4e2d> <8101><65e5> endbfchar endcmap";
    let local = "2 beginbfchar <8101><6587> <8102><03bb> endbfchar";
    let enc = "begincmap
        2 begincodespacerange <20><7f> <8100><81ff> endcodespacerange
        1 begincidchar <40> 1 endcidchar
        1 begincidrange <8101><8102> 42 endcidrange endcmap";
    let b = cid(
        enc,
        "Identity",
        local,
        Some(base),
        &["BT /X 12 Tf 40 300 Td <4081018102> Tj ET"],
    );
    let d = parse("pdf", &b).unwrap();
    let c = &d.pages[0].cells[0];
    assert_eq!(c.text, "中文λ");
    // Font widths are indexed by CID. ToUnicode is indexed by the original code.
    assert!((c.bbox[2] - 64.).abs() < 0.01, "{c:?}");
}

#[test]
fn known_cid_collection_without_to_unicode() {
    let b = cid(
        "GBK-EUC-H",
        "GB1",
        "",
        None,
        &["BT /X 12 Tf 80 240 Td <41d6d0cec442> Tj ET"],
    );
    let d = parse("pdf", &b).unwrap();
    assert_eq!(d.pages[0].cells[0].text, "A中文B");
}

#[test]
fn missing_cmap_does_not_silently_lose_a_page() {
    let b = cid(
        "Identity-H",
        "Identity",
        "1 beginbfchar <0041><0041> endbfchar",
        None,
        &[
            "BT /X 12 Tf 40 300 Td <0041004100410041004100410041004100410041> Tj ET",
            "BT /X 12 Tf 40 300 Td <36993698369736963695369436933692> Tj ET",
        ],
    );
    let e = parse("pdf", &b).unwrap_err().to_string();
    assert!(e.contains("page 2") && e.contains("glyph"), "{e}");
}

#[test]
fn unreadable_glyphs_are_counted_even_if_not_the_majority() {
    let b = cid(
        "Identity-H",
        "Identity",
        "1 beginbfrange <0030><0039><0030> endbfrange",
        None,
        &["BT /X 12 Tf 44 221 Td <0031003200330010003400350036> Tj ET"],
    );
    let d = parse("pdf", &b).unwrap();
    assert!(
        d.warnings
            .iter()
            .any(|w| w.contains("page 1") && w.contains("glyph"))
    );
    assert!(!d.to_markdown().contains("123456"));
    assert!(!d.to_json().contains(char::REPLACEMENT_CHARACTER));
}

#[test]
fn scan_signal_has_page_provenance_and_is_visible_in_markdown() {
    let b = cid(
        "Identity-H",
        "Identity",
        "",
        None,
        &["", "20 50 150 100 re S"],
    );
    let d = parse("pdf", &b).unwrap();
    assert!(d.pages.iter().all(|p| p.no_text));
    assert_eq!(d.to_markdown().matches("no text layer").count(), 2);
    let graph = d.model(ImageMode::Placeholder).0;
    let pages = graph["texts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["meta"]["docmill__no_text_layer"] == true)
        .map(|t| t["prov"][0]["page_no"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(pages, [1, 2]);
    // Callers and log scrapers key on this wording; keep it stable per page.
    for n in [1, 2] {
        let want = format!("page {n}: no extractable text");
        assert!(
            d.warnings.iter().any(|w| w.starts_with(&want)),
            "{:?}",
            d.warnings
        );
    }
}

#[test]
fn no_replacement_in_successful_text_formats() {
    for ext in ["html", "md", "csv"] {
        assert!(parse(ext, "A�B".as_bytes()).is_err(), "{ext}");
    }
    assert!(parse("html", b"<p>&#xFFFD;</p>").is_err());
}
