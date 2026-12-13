mod support;
use docmill_library::{AddOptions, Error, Kind, Library, Read, SearchOptions, Source};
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
