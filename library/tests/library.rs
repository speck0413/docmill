mod support;
use docmill_library::{AddOptions, Converted, Error, Kind, Library, Read, SearchOptions, Source};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use support::Temp;

const SHEET: &str = "<h1>Device</h1><h2>Electrical</h2>\
    <p>Standby current 35µA on IO_EN. Use I²C.</p>\
    <table><caption>Ports</caption><tr><th>Name<th>Limit\
    <tr><td>ALERT/RDY<td>15 kΩ<tr><td>DATA_3<td>87mV</table>\
    <h2>Other</h2><p>Test pad J7</p>";
const RAW: &[u8] = b"Pin,Voltage\r\nGPIO_2,33mV\r\n";

#[cfg(unix)]
#[test]
fn new_collections_and_extractions_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    let doc = lib.add_bytes(RAW, "pins.csv", &Default::default()).unwrap();
    let output = lib.materialize(doc.id, temp.0.join("export.csv")).unwrap();
    for path in [temp.file(), output] {
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{path:?} has mode {mode:o}");
    }
}

#[test]
fn cache_preserves_original_and_exact_agent_export() {
    let temp = Temp::new();
    let path = temp.0.join("original.csv");
    fs::write(&path, RAW).unwrap();
    let lib = Library::create(temp.file()).unwrap();
    assert!(lib.list().unwrap().is_empty());
    assert!(Library::create(temp.file()).is_err());
    let info = lib
        .add(Source::Path(&path), "Rev A", &AddOptions::default())
        .unwrap();
    assert_eq!(info.id, 1);
    assert_eq!(info.name, "Rev A");
    assert_eq!(info.media_type, "text/csv");
    assert_eq!(info.size, RAW.len() as u64);
    assert_eq!(info.docmill_version, env!("CARGO_PKG_VERSION"));
    assert!(info.reference.is_none());
    fs::remove_file(path).unwrap();
    drop(lib);
    let lib = Library::open(temp.file()).unwrap();
    assert_eq!(lib.list().unwrap(), std::slice::from_ref(&info));
    let opts = docmill::Options {
        compact_tables: true,
        page_markers: true,
        ..Default::default()
    };
    let (md, index) = docmill::convert_bytes(RAW, "original.csv", &opts)
        .unwrap()
        .markdown_with_index();
    assert_eq!(info.sha256, index.source.sha256);
    assert_eq!(lib.markdown(1).unwrap(), md);
    assert_eq!(lib.index(1).unwrap(), index);
    assert_eq!(lib.raw(1).unwrap(), RAW);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
    let dest = temp.0.join("copy.csv");
    assert_eq!(lib.materialize(1, &dest).unwrap(), dest);
    assert_eq!(fs::read(&dest).unwrap(), RAW);
    assert!(lib.materialize(1, &dest).is_err());
    assert!(lib.materialize(1, temp.file()).is_err());
    assert_eq!(lib.raw(1).unwrap(), RAW);
    lib.remove(1).unwrap();
    assert!(lib.raw(1).is_err());
    assert!(
        lib.search("GPIO_2", &SearchOptions::default())
            .unwrap()
            .is_empty()
    );
    assert!(lib.list().unwrap().is_empty());
    assert!(lib.remove(1).is_err());
    let added = lib
        .add_bytes(RAW, "other.csv", &AddOptions::default())
        .unwrap();
    assert_eq!(added.id, 2);
    assert_eq!(lib.list().unwrap(), [added]);
}

#[test]
fn references_are_opt_in_and_rechecked() {
    let temp = Temp::new();
    let path = temp.0.join("source.csv");
    fs::write(&path, RAW).unwrap();
    let lib = Library::create(temp.file()).unwrap();
    let opts = AddOptions {
        by_reference: true,
        ..Default::default()
    };
    assert!(lib.add_bytes(RAW, "bad.csv", &opts).is_err());
    let doc = lib.add_path(&path, &opts).unwrap();
    assert_eq!(
        doc.reference.as_deref(),
        Some(path.canonicalize().unwrap().as_path())
    );
    assert_eq!(lib.raw(doc.id).unwrap(), RAW);
    let mut altered = RAW.to_vec();
    altered[1] ^= 1;
    for wrong in [altered.as_slice(), b"changed"] {
        fs::write(&path, wrong).unwrap();
        assert!(matches!(lib.raw(doc.id), Err(Error::SourceChanged)));
        let out = temp.0.join("out");
        assert!(matches!(
            lib.materialize(doc.id, &out),
            Err(Error::SourceChanged)
        ));
        assert!(!out.exists());
    }
    fs::remove_file(path).unwrap();
    assert!(lib.raw(doc.id).is_err());
    assert!(lib.markdown(doc.id).unwrap().contains("33mV"));
    assert_eq!(
        lib.search("33 mV", &SearchOptions::default()).unwrap()[0].doc_id,
        doc.id
    );
    lib.remove(doc.id).unwrap();
}

#[test]
fn failures_and_progress_cancellation_are_atomic() {
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    let initial = fs::read(temp.file()).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let opts = AddOptions {
        cancel: Some(cancel.clone()),
        progress: Some(Arc::new(move |done, total| {
            assert_eq!((done, total), (1, 1));
            flag.store(true, Ordering::Release);
        })),
        ..Default::default()
    };
    assert!(matches!(
        lib.add_bytes(RAW, "a.csv", &opts),
        Err(Error::Cancelled)
    ));
    assert!(cancel.load(Ordering::Acquire));
    assert!(matches!(
        lib.add_path(temp.0.join("missing.csv"), &opts),
        Err(Error::Cancelled)
    ));
    let limits = AddOptions {
        max_bytes: Some(RAW.len() - 1),
        ..Default::default()
    };
    assert!(lib.add_bytes(RAW, "a.csv", &limits).is_err());
    assert!(lib.add_bytes(RAW, "a.xyz", &AddOptions::default()).is_err());
    assert!(
        lib.add_bytes(b"junk", "bad.pdf", &AddOptions::default())
            .is_err()
    );
    assert!(lib.list().unwrap().is_empty());
    assert_eq!(fs::read(temp.file()).unwrap(), initial);
}

#[test]
fn reads_are_one_based_and_cap_the_utf8_payload() {
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    let id = lib
        .add_bytes(SHEET.as_bytes(), "a.html", &AddOptions::default())
        .unwrap()
        .id;
    let md = lib.markdown(id).unwrap();
    let page = lib.read(id, Read::Page(1), md.len()).unwrap();
    assert_eq!(page.text, md);
    assert!(!page.truncated);
    let lines: Vec<_> = md.lines().collect();
    let part = lib.read(id, Read::Lines(2, 5), 4096).unwrap();
    assert_eq!(part.text, lines[1..5].join("\n"));
    let table = &lib.index(id).unwrap().tables[0];
    let grid = lib.read(id, Read::Table(&table.id), 4096).unwrap();
    assert_eq!(
        grid.text,
        lines[table.first_line - 1..table.last_line].join("\n")
    );
    assert_eq!(grid, lib.read(id, Read::Table("0"), 4096).unwrap());
    for cap in 0..=md.len() + 1 {
        let short = lib.read(id, Read::Page(1), cap).unwrap();
        assert_eq!(short.text, &md[..md.floor_char_boundary(cap)]);
        assert_eq!(short.truncated, cap < md.len());
    }
    for bad in [
        Read::Page(0),
        Read::Page(2),
        Read::Lines(1, usize::MAX),
        Read::Lines(2, 1),
        Read::Lines(0, 2),
        Read::Table("#/pictures/0"),
        Read::Figure("0"),
        Read::Chunk(0),
    ] {
        assert!(lib.read(id, bad, 128).is_err(), "{bad:?}");
    }
    assert!(lib.read(123, Read::Page(1), 100).is_err());
    let blank = lib
        .add_bytes(b"", "empty.md", &AddOptions::default())
        .unwrap();
    assert_eq!(lib.read(blank.id, Read::Page(1), 4).unwrap().text, "");
    assert_eq!(lib.markdown(blank.id).unwrap(), "");
}

#[test]
fn engineering_queries_heading_path_and_filters_survive_reopening() {
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    lib.add_bytes(SHEET.as_bytes(), "Front.html", &AddOptions::default())
        .unwrap();
    lib.add_bytes(
        "Header\n35 uA".as_bytes(),
        "rear.csv",
        &AddOptions::default(),
    )
    .unwrap();
    let lib = Library::open(temp.file()).unwrap();
    let opts = SearchOptions {
        doc: Some(1),
        pages: Some(1..=1),
        kind: Some(Kind::Text),
        ..Default::default()
    };
    for query in [
        "35 uA", "35µA", "35 μA", "35", "uA", "I2C", "i²c", "I₂C", "io_en",
    ] {
        let hits = lib.search(query, &opts).unwrap();
        let hit = &hits[0];
        assert!(hit.snippet.contains("35µA"), "{query} {hit:?}");
        assert_eq!(hit.heading_path, ["Device", "Electrical"]);
        assert_eq!(hit.page, 1);
        assert_eq!(hit.doc_id, 1);
        assert_eq!(hit.name, "Front.html");
        assert!(hit.score.is_finite() && hit.score > 0.0);
        let chunk = lib
            .read(hit.doc_id, Read::Chunk(hit.chunk_id), 2048)
            .unwrap();
        assert!(chunk.text.contains("35µA"));
        assert_eq!(
            (hit.first_line, hit.last_line),
            (chunk.first_line, chunk.last_line)
        );
    }
    assert_eq!(
        lib.search("J7", &opts).unwrap()[0].heading_path,
        ["Device", "Other"]
    );
    assert!(lib.search("15kohm", &opts).unwrap().is_empty());
    assert!(
        lib.search(
            "35ua",
            &SearchOptions {
                pages: Some(2..=4),
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
    for query in ["15kohm", "15 kΩ", "15 kΩ", "ALERT/RDY", "data_3", "87 mv"] {
        let hits = lib.search(query, &SearchOptions::default()).unwrap();
        let h = &hits[0];
        assert_eq!(h.kind, Kind::Table);
        assert_eq!(h.item_id.as_deref(), Some("#/tables/0"));
        assert_eq!(h.heading_path, ["Device", "Electrical"]);
    }
    let default = SearchOptions::default();
    let both = lib.search("35 uA", &default).unwrap();
    assert_eq!(both.len(), 2);
    assert_eq!(both, lib.search("35µA", &default).unwrap());
    assert_eq!(
        lib.search(
            "35 uA",
            &SearchOptions {
                kind: Some(Kind::Table),
                ..Default::default()
            }
        )
        .unwrap()[0]
            .doc_id,
        2
    );
    assert!(lib.search("???", &default).unwrap().is_empty());
    assert!(
        lib.search(
            "io_en",
            &SearchOptions {
                limit: 0,
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        lib.search(
            "io_en",
            &SearchOptions {
                pages: Some(0..=3),
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn later_table_chunks_repeat_the_header_and_snippet_finds_the_row() {
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    let mut csv = "Signal,Voltage,Notes\n".to_string();
    for i in 0..1600 {
        csv.push_str(&format!("IO_BANK_{i},{}mV,Active low with pullup\n", i + 1));
    }
    let doc = lib
        .add_bytes(csv.as_bytes(), "signals.csv", &AddOptions::default())
        .unwrap();
    let md = lib.markdown(doc.id).unwrap();
    assert!(md.len() > 65536);
    let lines: Vec<_> = md.lines().collect();
    let hits = lib
        .search("IO_BANK_1523", &SearchOptions::default())
        .unwrap();
    let h = &hits[0];
    assert!(h.first_line > 2);
    assert!(h.snippet.contains("IO_BANK_1523"), "{h:?}");
    let text = lib.read(doc.id, Read::Chunk(h.chunk_id), 4096).unwrap();
    assert!(!text.truncated);
    assert!(text.text.starts_with(&lines[..2].join("\n")));
    assert!(text.text.contains("| IO_BANK_1523 | 1524mV |"));
    assert!(
        text.text
            .ends_with(&lines[h.first_line - 1..h.last_line].join("\n"))
    );
    let r = lib.read(doc.id, Read::Lines(800, 1602), md.len()).unwrap();
    assert_eq!(r.text, lines[799..].join("\n"));
    assert!(
        lib.read(doc.id, Read::Chunk(h.chunk_id), 30)
            .unwrap()
            .truncated
    );
}

#[test]
fn long_unicode_line_crosses_blocks_without_affecting_other_reads() {
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    let html = format!(
        "<p>{} END_SENSOR_75</p><p>after</p>",
        "測定 ".repeat(40_000)
    );
    let doc = lib
        .add_bytes(html.as_bytes(), "wide.html", &AddOptions::default())
        .unwrap();
    let md = lib.markdown(doc.id).unwrap();
    assert_eq!(
        lib.read(doc.id, Read::Lines(3, 3), 5).unwrap().text,
        "after"
    );
    assert_eq!(
        lib.read(doc.id, Read::Lines(1, 1), 65537).unwrap().text,
        &md[..md.floor_char_boundary(65537)]
    );
    let h = &lib
        .search("END_SENSOR_75", &SearchOptions::default())
        .unwrap()[0];
    assert!(h.snippet.contains("END_SENSOR_75"), "{h:?}");
    assert!(h.snippet.len() <= 320);
}

#[test]
fn snippets_target_the_matching_row_even_in_a_very_wide_table() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let data = format!(
        "Signal,Notes\nP1,neighbour\nP2,WAKE_EN active low\nP3,neighbour\nP4,{} final PIN_X872 33µA",
        "測定 ".repeat(10_000)
    );
    lib.add_bytes(data.as_bytes(), "wide.csv", &Default::default())
        .unwrap();
    let opts = SearchOptions::default();
    let result = lib.search("WAKE_EN", &opts).unwrap();
    let snippet = &result[0].snippet;
    assert!(
        snippet.contains("WAKE_EN") && !snippet.contains("neighbour"),
        "{snippet}"
    );
    let tail = lib.search("PIN_X872", &opts).unwrap();
    let snippet = &tail[0].snippet;
    assert!(
        snippet.len() <= 320 && snippet.contains("PIN_X872"),
        "{snippet}"
    );
}

#[test]
fn global_bm25_statistics_are_live_and_filters_do_not_change_scores() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    for words in ["alpha alpha", "alpha beta gamma", "other"] {
        lib.add_bytes(words.as_bytes(), "words.md", &Default::default())
            .unwrap();
    }
    let opts = SearchOptions::default();
    let hits = lib.search("alpha", &opts).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].doc_id, 1);
    assert!((hits[0].score - 1.6f64.ln() * 2. * 1.6 / 2.6).abs() < 1e-9);
    let second = lib
        .search(
            "alpha",
            &SearchOptions {
                doc: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(second, hits[1..]);
    lib.remove(1).unwrap();
    let got = lib.search("alpha", &opts).unwrap();
    assert_eq!(got.len(), 1);
    let expected = 2f64.ln() * 1.6 / (1. + 0.6 * (0.8 + 0.2 * 3. / 2.));
    assert!((got[0].score - expected).abs() < 1e-9);
    assert!(lib.search(&"X".repeat(4097), &opts).is_err());
    assert!(
        lib.search(
            "alpha",
            &SearchOptions {
                limit: usize::MAX,
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn external_ranker_resolves_the_same_citations() {
    use docmill_library::{Hit, Result, Retriever};
    struct Fixed;
    impl Retriever for Fixed {
        fn search(&self, lib: &Library, query: &str, _: &SearchOptions) -> Result<Vec<Hit>> {
            Ok(vec![lib.resolve_hit(1, 1, 0.75, query)?])
        }
    }
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    lib.add_bytes(RAW, "source.csv", &Default::default())
        .unwrap();
    let opts = SearchOptions::default();
    let mut expected = lib.search("GPIO_2", &opts).unwrap();
    expected[0].score = 0.75;
    assert_eq!(Fixed.search(&lib, "GPIO_2", &opts).unwrap(), expected);
    assert!(lib.resolve_hit(1, 1, f64::NAN, "").is_err());
    assert!(lib.resolve_hit(1, 2, 1.0, "").is_err());
}

fn three_pages() -> Vec<u8> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut pdf = Document::with_version("1.5");
    let pages = pdf.new_object_id();
    let font =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let mut kids = vec![];
    for program in [
        "BT /F 14 Tf 30 300 Td (Serial interface overview) Tj ET",
        "",
        "70 240 230 100 re S 75 245 m 292 332 l S BT /F 12 Tf 100 282 Td (SYNC7) Tj 0 -68 Td (Figure 1. Feedback signals) Tj ET",
    ] {
        let contents = pdf.add_object(Stream::new(dictionary! {}, program.as_bytes().to_vec()));
        let page =
            pdf.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>contents});
        kids.push(Object::Reference(page));
    }
    let size: Vec<Object> = vec![0.into(), 0.into(), 400.into(), 500.into()];
    pdf.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>3,"MediaBox"=>size,
        "Resources"=>dictionary!{"Font"=>dictionary!{"F"=>font}}}
        .into(),
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn figure_captions_and_labels_are_searchable_with_empty_pages_preserved() {
    use std::sync::Mutex;
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let bytes = three_pages();
    let calls = Arc::new(Mutex::new(vec![]));
    let out = calls.clone();
    let mut opts = AddOptions {
        max_pages: Some(2),
        ..Default::default()
    };
    assert!(lib.add_bytes(&bytes, "circuit.pdf", &opts).is_err());
    opts.max_pages = Some(3);
    opts.progress = Some(Arc::new(move |n, total| {
        out.lock().unwrap().push((n, total))
    }));
    let d = lib.add_bytes(&bytes, "circuit.pdf", &opts).unwrap();
    let mut seen = calls.lock().unwrap().clone();
    seen.dedup();
    assert_eq!(seen, [(1, 3), (2, 3), (3, 3)]);
    assert_eq!(d.pages, 3);
    // A page without text is kept and says so instead of reading as empty.
    assert_eq!(
        lib.read(d.id, Read::Page(2), 64).unwrap().text,
        "<!-- page: 2 -->\n\n[Page 2 has no text layer]"
    );
    assert!(
        lib.read(d.id, Read::Page(3), 512)
            .unwrap()
            .text
            .starts_with("<!-- page: 3 -->")
    );
    let filter = SearchOptions {
        pages: Some(3..=3),
        kind: Some(Kind::Figure),
        ..Default::default()
    };
    for q in ["SYNC7", "feedback"] {
        let hits = lib.search(q, &filter).unwrap();
        assert_eq!(hits.len(), 1, "{}", lib.markdown(d.id).unwrap());
        let hit = &hits[0];
        assert_eq!(hit.page, 3);
        assert_eq!(hit.item_id.as_deref(), Some("#/pictures/0"));
        let passage = lib.read(d.id, Read::Chunk(hit.chunk_id), 1024).unwrap();
        assert!(
            passage.text.contains("Feedback signals") && passage.text.contains("SYNC7"),
            "{passage:?}"
        );
        let figure = lib.read(d.id, Read::Figure("0"), 1024).unwrap();
        assert!(figure.text.contains("SYNC7"));
        assert!(!hit.snippet.contains("<!-- image -->"));
    }
    assert!(
        lib.search(
            "SYNC7",
            &SearchOptions {
                pages: Some(1..=2),
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn conversion_export_failure_does_not_unwind_into_a_host() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let original = format!("Field\n{}\n", "W".repeat(70_000));
    // Some converter versions cannot render a cell with this formatting
    // width. An error must leave no partial add. A successful export must
    // retain the entire cell and its original bytes.
    match lib.add_bytes(original.as_bytes(), "too-wide.csv", &Default::default()) {
        Ok(info) => {
            assert_eq!(lib.raw(info.id).unwrap(), original.as_bytes());
            assert!(lib.markdown(info.id).unwrap().contains(&"W".repeat(70_000)));
        }
        Err(Error::Conversion(_)) => assert!(lib.list().unwrap().is_empty()),
        Err(e) => panic!("unexpected failure: {e}"),
    }
}

#[test]
fn sole_measurements_require_both_number_and_unit() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    for text in [
        "35µA", "35 μA", "35 uA", "0.35uA", "35mA", "2.2MΩ", "2.2mΩ", "35 mV",
    ] {
        lib.add_bytes(text.as_bytes(), "sample.md", &Default::default())
            .unwrap();
    }
    let opts = SearchOptions {
        limit: 20,
        ..Default::default()
    };
    let docs = |q: &str| {
        let mut ids = lib
            .search(q, &opts)
            .unwrap()
            .into_iter()
            .map(|h| h.doc_id)
            .collect::<Vec<_>>();
        ids.sort();
        ids
    };
    for q in ["35µA", "35 uA", "35μA"] {
        assert_eq!(docs(q), [1, 2, 3], "{q}")
    }
    assert_eq!(docs("35"), [1, 2, 3, 5, 8]);
    assert_eq!(docs("ua"), [1, 2, 3, 4]);
    assert_eq!(docs("2.2 mohm"), [7]);
    assert_eq!(docs("2.2 Mohm"), [6]);
    assert_eq!(docs("2.2 megaohms"), [6]);
    assert_eq!(docs("2.2 mΩ"), [7]);
    assert!(docs("35kΩ").is_empty());
}

#[test]
fn part_suffixes_and_signed_pins_are_whole_terms() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    for s in ["PZ451-Q2.A V+", "PZ451-Q2.B V-", "PZ451-E2.B VREF"] {
        lib.add_bytes(s.as_bytes(), "part.md", &Default::default())
            .unwrap();
    }
    for (q, id) in [
        ("PZ451-Q2.A", 1),
        ("pz451-q2.b", 2),
        ("PZ451-E2.B", 3),
        ("V+", 1),
        ("v-", 2),
    ] {
        let hits = lib.search(q, &Default::default()).unwrap();
        assert_eq!(hits.len(), 1, "{q}: {hits:?}");
        assert_eq!(hits[0].doc_id, id);
    }
}

#[test]
fn differential_and_active_low_pin_queries_preserve_the_marker() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let pins = [
        "AIN0+", "AIN0-", "+IN", "-IN", "/RESET", "!RESET", "~RESET", "BUS7#", "RESET", "BUS7",
    ];
    for pin in pins {
        let input = format!("Signal\n{pin}\n");
        lib.add_bytes(input.as_bytes(), "pins.csv", &Default::default())
            .unwrap();
    }
    for (query, expected) in [
        ("ain0+", 1),
        ("AIN0−", 2),
        ("+IN", 3),
        ("−in", 4),
        ("/RESET", 5),
        ("!reset", 6),
        ("~RESET", 7),
        ("bus7#", 8),
    ] {
        let hits = lib.search(query, &Default::default()).unwrap();
        assert_eq!(hits.len(), 1, "{query}: {hits:?}");
        assert_eq!(hits[0].doc_id, expected, "{query}");
    }
}

#[test]
fn splitting_a_paragraph_keeps_measurement_and_unit_together() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let input = format!("{}35 µA {}", "x ".repeat(598), "z ".repeat(50));
    lib.add_bytes(input.as_bytes(), "long.md", &Default::default())
        .unwrap();
    let h = lib.search("35ua", &Default::default()).unwrap();
    assert_eq!(h.len(), 1);
    let chunk = lib.read(1, Read::Chunk(h[0].chunk_id), 2048).unwrap();
    assert!(chunk.text.contains("35 µA"));
}

fn converted(bytes: &[u8], name: &str) -> (String, docmill::AgentIndex) {
    docmill::convert_bytes(bytes, name, &Library::conversion_options())
        .unwrap()
        .markdown_with_index()
}

// Everything a reader can observe, except the collection-local ID.
fn snapshot(lib: &Library, id: u32) -> String {
    let info = lib.info(id).unwrap();
    let mut out = format!(
        "{}\n{}\n",
        lib.markdown(id).unwrap(),
        lib.index(id).unwrap().json()
    );
    let index = lib.index(id).unwrap();
    let mut reads = vec![];
    for page in 1..=info.pages {
        reads.push(lib.read(id, Read::Page(page), usize::MAX).unwrap());
    }
    for t in &index.tables {
        reads.push(lib.read(id, Read::Table(&t.id), usize::MAX).unwrap());
    }
    for f in &index.figures {
        reads.push(lib.read(id, Read::Figure(&f.id), usize::MAX).unwrap());
    }
    for c in 1..=info.chunks as u32 {
        reads.push(lib.read(id, Read::Chunk(c), usize::MAX).unwrap());
    }
    for r in reads {
        out += &format!("p{} L{}-{} {}\n", r.page, r.first_line, r.last_line, r.text);
    }
    out
}

#[test]
fn import_copies_conversions_and_originals_byte_for_byte() {
    let temp = Temp::new();
    let source_path = temp.0.join("source.csv");
    fs::write(&source_path, RAW).unwrap();
    let from = Library::create(temp.0.join("from.dml")).unwrap();
    let opts = AddOptions::default();
    let pdf = three_pages();
    from.add_bytes(b"dropped", "gone.md", &opts).unwrap();
    from.add_bytes(&pdf, "circuit.pdf", &opts).unwrap();
    from.add_bytes(SHEET.as_bytes(), "sheet.html", &opts)
        .unwrap();
    let reference = AddOptions {
        by_reference: true,
        ..Default::default()
    };
    from.add_path(&source_path, &reference).unwrap();
    let (md, index) = converted(RAW, "pins.csv");
    let bare = Converted {
        name: "pins.csv",
        markdown: &md,
        index: &index,
        original: None,
    };
    from.add_converted(bare, &opts).unwrap();
    from.remove(1).unwrap();

    let to = Library::create(temp.file()).unwrap();
    to.add_bytes(b"already here", "first.md", &opts).unwrap();
    let before = fs::read(temp.file()).unwrap();
    let imported = to.import(&from, &opts).unwrap();
    assert_eq!(&fs::read(temp.file()).unwrap()[..before.len()], before);
    assert_eq!(
        imported.iter().map(|d| d.id).collect::<Vec<_>>(),
        [2, 3, 4, 5]
    );
    let sources = from.list().unwrap();
    assert_eq!(sources.len(), 4);
    for (old, new) in sources.iter().zip(&imported) {
        assert_eq!(DocumentInfoNoId::from(old), DocumentInfoNoId::from(new));
        assert_eq!(to.info(new.id).unwrap(), *new);
        assert_eq!(snapshot(&from, old.id), snapshot(&to, new.id));
        match from.raw(old.id) {
            Ok(bytes) => assert_eq!(to.raw(new.id).unwrap(), bytes),
            Err(Error::NoOriginal(_)) => {
                assert!(matches!(to.raw(new.id), Err(Error::NoOriginal(id)) if id == new.id))
            }
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(to.raw(2).unwrap(), pdf);
    assert!(to.info(4).unwrap().reference.is_some());
    assert!(!to.info(5).unwrap().has_original);
    let figure = to.read(2, Read::Figure("0"), 1024).unwrap();
    assert!(figure.text.contains("SYNC7"));
    let hits = to.search("SYNC7", &SearchOptions::default()).unwrap();
    assert_eq!(hits[0].doc_id, 2);
    assert_eq!(to.import_document(&from, 2, &opts).unwrap().id, 6);
    assert_eq!(snapshot(&from, 2), snapshot(&to, 6));
    assert!(matches!(
        to.import_document(&from, 1, &opts),
        Err(Error::NotFound(1))
    ));
    assert!(matches!(to.import(&to, &opts), Err(Error::Invalid(_))));
    let cancel = AddOptions {
        cancel: Some(Arc::new(AtomicBool::new(true))),
        ..Default::default()
    };
    let size = fs::metadata(temp.file()).unwrap().len();
    assert!(matches!(to.import(&from, &cancel), Err(Error::Cancelled)));
    assert_eq!(to.list().unwrap().len(), 6);
    assert_eq!(fs::metadata(temp.file()).unwrap().len(), size);
}

#[derive(Debug, PartialEq)]
struct DocumentInfoNoId(docmill_library::DocumentInfo);
impl From<&docmill_library::DocumentInfo> for DocumentInfoNoId {
    fn from(info: &docmill_library::DocumentInfo) -> Self {
        let mut info = info.clone();
        info.id = 0;
        Self(info)
    }
}

#[test]
fn a_conversion_without_its_original_says_so_and_raw_refuses() {
    let temp = Temp::new();
    let lib = Library::create(temp.file()).unwrap();
    let opts = AddOptions::default();
    let (md, index) = converted(RAW, "pins.csv");
    let mut doc = Converted {
        name: "pins.csv",
        markdown: &md,
        index: &index,
        original: None,
    };
    let bare = lib.add_converted(doc, &opts).unwrap();
    assert!(!bare.has_original);
    assert_eq!(bare.size, 0);
    assert_eq!(bare.sha256, index.source.sha256);
    assert_eq!(bare.media_type, "text/csv");
    assert_eq!(lib.markdown(bare.id).unwrap(), md);
    assert_eq!(lib.index(bare.id).unwrap(), index);
    assert!(matches!(lib.raw(bare.id), Err(Error::NoOriginal(1))));
    let out = temp.0.join("out.csv");
    assert!(matches!(
        lib.materialize(bare.id, &out),
        Err(Error::NoOriginal(1))
    ));
    assert!(!out.exists());
    assert_eq!(
        lib.search("33 mV", &SearchOptions::default()).unwrap()[0].doc_id,
        bare.id
    );
    // The same conversion with its original is a normal, extractable document,
    // equal to one converted here.
    doc.original = Some(RAW);
    let full = lib.add_converted(doc, &opts).unwrap();
    let added = lib.add_bytes(RAW, "pins.csv", &opts).unwrap();
    assert!(full.has_original);
    assert_eq!(lib.raw(full.id).unwrap(), RAW);
    assert_eq!(
        DocumentInfoNoId::from(&full),
        DocumentInfoNoId::from(&added)
    );
    assert_eq!(snapshot(&lib, full.id), snapshot(&lib, added.id));
    // Caller data is checked before anything is written.
    let size = fs::metadata(temp.file()).unwrap().len();
    doc.original = Some(b"other bytes");
    assert!(matches!(
        lib.add_converted(doc, &opts),
        Err(Error::Invalid(_))
    ));
    doc.original = None;
    doc.markdown = "Pin\n";
    assert!(matches!(
        lib.add_converted(doc, &opts),
        Err(Error::Invalid(_))
    ));
    doc.markdown = &md;
    let mut broken = index.clone();
    broken.tables[0].last_line = 99;
    doc.index = &broken;
    assert!(matches!(
        lib.add_converted(doc, &opts),
        Err(Error::Invalid(_))
    ));
    doc.index = &index;
    doc.name = "pins";
    assert!(matches!(
        lib.add_converted(doc, &opts),
        Err(Error::Invalid(_))
    ));
    assert_eq!(fs::metadata(temp.file()).unwrap().len(), size);
    assert_eq!(lib.list().unwrap().len(), 3);
}

// A collection written by docmill 0.3.0: two embedded CSV and Markdown files.
const V1: &[u8] = include_bytes!("fixtures/v1.dml");

#[test]
fn version_1_files_stay_readable_and_upgrade_only_when_needed() {
    let temp = Temp::new();
    fs::write(temp.file(), V1).unwrap();
    let lib = Library::open(temp.file()).unwrap();
    let docs = lib.list().unwrap();
    assert_eq!(docs.len(), 2);
    assert!(
        docs.iter()
            .all(|d| d.has_original && d.docmill_version == "0.3.0")
    );
    assert_eq!(
        lib.raw(1).unwrap(),
        b"Pin,Idle current\nSENSE_EN,35uA\nPORT_B,12mA\n"
    );
    assert_eq!(
        lib.search("35 uA", &SearchOptions::default()).unwrap()[0].doc_id,
        1
    );
    let opts = AddOptions::default();
    lib.add_bytes(RAW, "pins.csv", &opts).unwrap();
    let version = || fs::read(temp.file()).unwrap()[12];
    assert_eq!(version(), 1);
    let copy = Library::create(temp.0.join("copy.dml")).unwrap();
    assert_eq!(copy.import(&lib, &opts).unwrap().len(), 3);
    assert_eq!(snapshot(&lib, 2), snapshot(&copy, 2));
    let (md, index) = converted(RAW, "pins.csv");
    let bare = Converted {
        name: "pins.csv",
        markdown: &md,
        index: &index,
        original: None,
    };
    lib.add_converted(bare, &opts).unwrap();
    assert_eq!(version(), 2);
    assert_eq!(&fs::read(temp.file()).unwrap()[13..16], [0, 0, 0]);
    let reopened = Library::open(temp.file()).unwrap();
    assert_eq!(reopened.list().unwrap().len(), 4);
    assert!(matches!(reopened.raw(4), Err(Error::NoOriginal(4))));
    let mut future = V1.to_vec();
    future[12] = 3;
    fs::write(temp.file(), future).unwrap();
    assert!(matches!(Library::open(temp.file()), Err(Error::Version(3))));
}
