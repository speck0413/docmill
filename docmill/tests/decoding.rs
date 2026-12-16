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
    // U+FFFD that only a character reference introduces is refused.
    assert!(parse("html", b"<p>&#xFFFD;</p>").is_err());
    // U+FFFD written in a valid UTF-8 source is the document's own text.
    for ext in ["html", "md", "csv"] {
        let d = parse(ext, "A�B".as_bytes()).unwrap_or_else(|e| panic!("{ext}: {e}"));
        let md = d.markdown(ImageMode::Placeholder);
        assert!(md.contains("A�B"), "{ext}: {md}");
    }
}

#[test]
fn predefined_cjk_cmaps_and_collections_decode() {
    // Character codes through predefined encoding CMaps to CIDs, then CIDs
    // through the collection's UCS2 map, with no ToUnicode in the file.
    let cases: &[(&str, &str, &str, &str)] = &[
        ("Identity-H", "GB1", "<002211cf0ed3>", "A中文"),
        ("UniGB-UCS2-H", "GB1", "<4e2d6587>", "中文"),
        ("UniGB-UTF16-H", "GB1", "<4e2d6587>", "中文"),
        ("GB-EUC-H", "GB1", "<d6d0cec4>", "中文"),
        ("GBK-EUC-H", "GB1", "<41d6d0>", "A中"),
        ("UniJIS-UCS2-H", "Japan1", "<65e5672c>", "日本"),
        ("UniJIS-UTF16-H", "Japan1", "<30423044d842df9f>", "あい𠮟"),
        ("90ms-RKSJ-H", "Japan1", "<4193fa967b>", "A日本"),
        ("UniKS-UCS2-H", "Korea1", "<ac00>", "가"),
        ("KSCms-UHC-H", "Korea1", "<b0a1>", "가"),
        ("UniCNS-UCS2-H", "CNS1", "<4e2d>", "中"),
        ("B5pc-H", "CNS1", "<a4a4>", "中"),
    ];
    for (enc, ord, hex, want) in cases {
        let b = cid(
            enc,
            ord,
            "",
            None,
            &[&format!("BT /X 12 Tf 80 240 Td {hex} Tj ET")],
        );
        let d = parse("pdf", &b).unwrap_or_else(|e| panic!("{enc}: {e}"));
        let t = d.pages[0]
            .cells
            .iter()
            .map(|c| c.text.as_str())
            .collect::<String>();
        assert_eq!(&t, want, "{enc}");
        assert!(d.warnings.is_empty(), "{enc}: {:?}", d.warnings);
    }
}

#[test]
fn to_unicode_ranges_with_surrogates_and_mixed_code_lengths() {
    // One- and two-byte codes in the same string, ranges whose destination
    // is a surrogate pair (the low unit increments) and multi-character
    // ligature destinations.
    let enc = "begincmap
        2 begincodespacerange <00><7f> <8000><ffff> endcodespacerange
        1 begincidrange <00><7f> 0 endcidrange
        1 begincidrange <8000><ffff> 128 endcidrange endcmap";
    let local = "2 begincodespacerange <00><7f> <8000><ffff> endcodespacerange
        2 beginbfrange <41><43><0041> <9001><9003><D840DC00> endbfrange
        2 beginbfchar <9100><00660069> <9101><4E2D> endbfchar";
    let b = cid(
        enc,
        "Identity",
        local,
        None,
        &["BT /X 12 Tf 40 300 Td <41900142900391009101> Tj ET"],
    );
    let d = parse("pdf", &b).unwrap();
    assert_eq!(d.pages[0].cells[0].text, "A𠀀B𠀂fi中");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
}

#[test]
fn unknown_encoding_cmap_never_guesses_characters() {
    // Without the named encoding the codes are not CIDs. The collection
    // must not turn them into plausible but wrong characters.
    let b = cid(
        "UniJIS-UTF32-H",
        "Japan1",
        "",
        None,
        &["BT /X 12 Tf 80 240 Td <00020b9f00020b9f> Tj ET"],
    );
    let e = parse("pdf", &b).unwrap_err().to_string();
    assert!(e.contains("page 1") && e.contains("glyph"), "{e}");
}

#[test]
fn notdef_filler_is_not_text_and_not_a_decoding_failure() {
    let b = cid(
        "Identity-H",
        "Identity",
        "1 beginbfrange <0030><0039><0030> endbfrange 1 beginbfchar <0000><fffd> endbfchar",
        None,
        &["BT /X 12 Tf 44 221 Td <0031000000320000> Tj ET"],
    );
    let d = parse("pdf", &b).unwrap();
    assert_eq!(d.pages[0].cells[0].text, "12");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
}
