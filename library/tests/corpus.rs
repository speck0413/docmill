//! Set DOCMILL_BENCH=1 in a release run for isolated query measurements.
#[path = "../../docmill/tests/support/mod.rs"]
mod originals;
mod support;
use docmill_library::{
    AddOptions,
    Kind::{self, Figure, Table, Text},
    Library, Read, SearchOptions,
};
use std::{
    env, fs,
    hint::black_box,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const ADS: &str = "ads1115.pdf";
const TMP: &str = "tmp102.pdf";
const TPS: &str = "tps22916.pdf";
const RP2: &str = "rp2040-datasheet.pdf";
const RP3: &str = "rp2350-datasheet.pdf";

// Query, original, one-based PDF page, structure, facts in ONE answer row.
// Factual identifiers and values only. No extracted documents are fixtures.
type Question = (
    &'static str,
    &'static str,
    usize,
    Kind,
    &'static [&'static str],
);
const QUESTIONS: &[Question] = &[
    (
        "ALERT/RDY open-drain comparator",
        ADS,
        3,
        Table,
        &["ALERT/RDY", "2", "Digital output"],
    ),
    (
        "RUG ALERT/RDY AIN3",
        ADS,
        3,
        Figure,
        &["2 · ALERT/RDY", "8 · VDD"],
    ),
    (
        "COMP_QUE[1:0] disable",
        ADS,
        26,
        Table,
        &["COMP_QUE[1:0]", "11b"],
    ),
    (
        "PGA 6.144 V",
        ADS,
        26,
        Table,
        &["PGA[2:0]", "010b", "6.144V"],
    ),
    ("I²C 1001000b", ADS, 20, Table, &["GND", "1001000b"]),
    ("150 uA continuous conversion", ADS, 1, Text, &["150μA"]),
    ("0.35 uA shutdown", TMP, 1, Text, &["0.35μA"]),
    ("5 kohm pullup resistors", TMP, 1, Figure, &["5kΩ"]),
    ("ADD0 address select", TMP, 3, Table, &["4", "ADD0", "GND"]),
    ("RθJA 240.2 °C/W", TMP, 4, Table, &["RθJA", "240.2"]),
    (
        "SCL operating frequency 2.85MHz",
        TMP,
        6,
        Table,
        &["f(SCL)", "2.85", "MHz"],
    ),
    ("325 mohm RON", TPS, 1, Text, &["325 mΩ"]),
    (
        "TPS22916CNL",
        TPS,
        1,
        Table,
        &["TPS22916CNL", "Slow", "Active Low"],
    ),
    ("RPD 750kΩ disabled", TPS, 5, Table, &["RPD", "750", "kΩ"]),
    ("tON 115us 5V", TPS, 6, Table, &["tON", "5 V", "115"]),
    (
        "IO_BANK0_BASE RP2040",
        RP2,
        26,
        Table,
        &["IO_BANK0_BASE", "0x40014000"],
    ),
    (
        "SNIFF_EN checksum RP2040",
        RP2,
        114,
        Table,
        &["23", "SNIFF_EN"],
    ),
    (
        "RING_SIZE address wrap 32768",
        RP2,
        115,
        Table,
        &["9:6", "RING_SIZE", "32768"],
    ),
    (
        "PULL_THRESH autopull OSR",
        RP2,
        363,
        Table,
        &["29:25", "PULL_THRESH"],
    ),
    (
        "GPIO29_CTRL overrides",
        RP2,
        239,
        Table,
        &["0x0ec", "GPIO29_CTRL"],
    ),
    ("GPIO47_ADC7 QFN-80", RP3, 17, Figure, &["58 · GPIO47_ADC7"]),
    ("GPIO26_ADC0 QFN-60", RP3, 16, Figure, &["40 · GPIO26_ADC0"]),
    (
        "OTP_DATA_RAW_GUARDED_BASE",
        RP3,
        31,
        Table,
        &["OTP_DATA_RAW_GUARDED_BASE", "0x4013c000"],
    ),
    (
        "QMI_DIRECT_TX FIFO",
        RP3,
        324,
        Table,
        &["0x004", "QMI_DIRECT_TX"],
    ),
    ("VREG_VIN 4.7uF", RP3, 402, Text, &["4.7μF", "VREG_VIN"]),
];

// Fixed after choosing BM25 parameters on the original 25. Includes more
// packaging rows, split value/unit columns and identifiers shared by books.
const ADDITIONAL: &[Question] = &[
    ("tBUF 160 ns", ADS, 6, Table, &["tBUF", "600", "160", "ns"]),
    ("1001011b I2C address", ADS, 20, Table, &["SCL", "1001011b"]),
    ("ADS1115 ADDR 10kohm", ADS, 32, Figure, &["ADDR", "10 kΩ"]),
    (
        "ADS1115IDGSR DGS packaging",
        ADS,
        42,
        Table,
        &["ADS1115IDGSR", "2500", "BOGI"],
    ),
    (
        "CR1 CR0 conversion modes",
        TMP,
        5,
        Table,
        &["CR1", "CR0", "0.25"],
    ),
    (
        "serial bus inactive 4.8 uA",
        TMP,
        5,
        Table,
        &["IQ", "4.8", "7.5"],
    ),
    (
        "t(SUDAT) setup time",
        TMP,
        6,
        Table,
        &["t(SUDAT)", "100", "25"],
    ),
    ("127.9375 temperature", TMP, 9, Table, &["127.9375", "7FF"]),
    ("6500us tON", TPS, 1, Text, &["6500 µs", "0.3"]),
    ("VOUT A1 switch output", TPS, 3, Table, &["A1", "VOUT"]),
    ("VRCB 25 mV", TPS, 5, Table, &["VRCB", "25", "mV"]),
    (
        "TPS22916BYFPR YFP reel",
        TPS,
        22,
        Table,
        &["TPS22916BYFPR", "180.0", "8.4"],
    ),
    (
        "XIP_CTRL_BASE",
        RP2,
        25,
        Table,
        &["XIP_CTRL_BASE", "0x14000000"],
    ),
    (
        "INTERP1_POP_LANE1",
        RP2,
        43,
        Table,
        &["0x0d8", "INTERP1_POP_LANE1"],
    ),
    (
        "FC0_REF_KHZ reference clock",
        RP2,
        191,
        Table,
        &["0x080", "FC0_REF_KHZ"],
    ),
    (
        "CLKDIV_RESTART initial phase",
        RP2,
        357,
        Table,
        &["11:8", "CLKDIV_RESTART"],
    ),
    (
        "ARCHSEL_STATUS sampled",
        RP3,
        311,
        Text,
        &["ARCHSEL_STATUS", "sampled"],
    ),
    (
        "CLK_REF_SELECTED RP2350",
        RP3,
        483,
        Table,
        &["0x038", "CLK_REF_SELECTED"],
    ),
    ("DREQ_HSTX", RP3, 1017, Table, &["52", "DREQ_HSTX"]),
    (
        "TRNG_SW_RESET RNG",
        RP3,
        1127,
        Table,
        &["0x140", "TRNG_SW_RESET"],
    ),
];

fn quality(lib: &Library, questions: &[Question]) -> usize {
    let opts = SearchOptions {
        limit: 5,
        ..Default::default()
    };
    let mut found = 0;
    let mut first = 0;
    let mut pages = 0;
    for &(query, name, page, kind, answers) in questions {
        let hits = lib.search(query, &opts).unwrap();
        assert!(hits.len() <= 5);
        assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
        if hits.iter().any(|h| h.name == name && h.page == page) {
            pages += 1;
        }
        let rank = hits.iter().position(|h| {
            h.name == name
                && h.page == page
                && h.kind == kind
                && lib
                    .read(h.doc_id, Read::Chunk(h.chunk_id), 16384)
                    .unwrap()
                    .text
                    .replace("\\_", "_")
                    .lines()
                    .any(|line| answers.iter().all(|a| line.contains(a)))
        });
        if let Some(r) = rank {
            found += 1;
            first += usize::from(r == 0);
            eprintln!("{query:?} rank {}", r + 1);
        } else {
            eprintln!("MISS {query:?} expected {name} p{page} {kind:?}: {hits:#?}");
        }
    }
    eprintln!(
        "{} queries, correct page@5 {pages}, answer@5 {found}, answer@1 {first}",
        questions.len()
    );
    found
}

fn peak_rss() -> String {
    fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .unwrap_or("VmHWM unavailable")
        .to_owned()
}
fn report(label: &str, times: &mut [Duration]) {
    times.sort_unstable();
    let at = |k: usize| times[(k * times.len()).div_ceil(100) - 1];
    eprintln!(
        "{label} n={} p50={:?} p95={:?}",
        times.len(),
        at(50),
        at(95)
    );
}

fn measure(path: &Path) {
    let lib = Library::open(path).unwrap();
    let opts = SearchOptions {
        limit: 5,
        ..Default::default()
    };
    eprintln!("search process after open {}", peak_rss());
    let mut search = Vec::new();
    let mut read = Vec::new();
    let mut common = Vec::new();
    for round in 0..40 {
        for n in 0..QUESTIONS.len() {
            let q = QUESTIONS[(n + round) % QUESTIONS.len()].0;
            let now = Instant::now();
            let hits = black_box(lib.search(q, &opts).unwrap());
            search.push(now.elapsed());
            let h = &hits[0];
            let now = Instant::now();
            black_box(lib.read(h.doc_id, Read::Chunk(h.chunk_id), 4096).unwrap());
            read.push(now.elapsed());
        }
        let now = Instant::now();
        black_box(lib.search("the", &opts).unwrap());
        common.push(now.elapsed());
    }
    report("top 5", &mut search);
    report("common term", &mut common);
    report("chunk read", &mut read);
    eprintln!("after searches and reads {}", peak_rss());
}

#[test]
fn corpus() {
    if let Some(path) = env::var_os("DOCMILL_MEASURE_EXISTING") {
        measure(Path::new(&path));
        return;
    }
    let files = originals::corpus();
    if files.is_empty() {
        eprintln!("skipping library corpus checks (no REFERENCE/corpus)");
        return;
    }
    let temp = support::Temp::new();
    let path = env::var_os("DOCMILL_KEEP_BENCH")
        .map(Into::into)
        .unwrap_or_else(|| temp.file());
    let lib = Library::create(&path).unwrap();
    let mut bytes = 0;
    let mut chunks = 0;
    let now = Instant::now();
    for file in &files {
        let doc = lib.add_path(file, &AddOptions::default()).unwrap();
        bytes += doc.size;
        chunks += doc.chunks;
    }
    eprintln!(
        "added {} originals ({bytes} bytes) in {:?}, {chunks} chunks, file {} bytes, {}",
        files.len(),
        now.elapsed(),
        fs::metadata(&path).unwrap().len(),
        peak_rss()
    );
    assert_eq!(files.len(), 32);
    let lib = Library::open(&path).unwrap();
    let docs = lib.list().unwrap();
    assert_eq!(docs.len(), files.len());
    for (doc, source) in docs.iter().zip(&files) {
        assert_eq!(lib.raw(doc.id).unwrap(), fs::read(source).unwrap());
        let index = lib.index(doc.id).unwrap();
        let md = lib.markdown(doc.id).unwrap();
        assert_eq!(doc.sha256, index.source.sha256);
        assert_eq!(index.counts.lines, md.lines().count());
        assert_eq!(doc.pages, index.counts.pages);
        let lines: Vec<_> = md.lines().collect();
        check_chunks(&lib, doc, &index, &lines);
        for (page, range) in &index.pages {
            let got = lib.read(doc.id, Read::Page(*page), 4096).unwrap();
            let expected = range
                .map(|r| lines[r.first_line - 1..r.last_line].join("\n"))
                .unwrap_or_default();
            assert_eq!(got.text, &expected[..expected.floor_char_boundary(4096)]);
            assert_eq!(got.truncated, expected.len() > 4096);
        }
        for f in &index.figures {
            let got = lib.read(doc.id, Read::Figure(&f.id), 16384).unwrap();
            assert_eq!((got.first_line, got.last_line), (f.first_line, f.last_line));
            assert!(got.text.contains("<!-- image -->"));
        }
        for t in &index.tables {
            let got = lib.read(doc.id, Read::Table(&t.id), 1024).unwrap();
            assert_eq!((got.first_line, got.last_line), (t.first_line, t.last_line));
            assert!(got.text.starts_with('|'));
        }
    }
    if env::var_os("DOCMILL_BENCH").is_some() {
        assert!(
            Command::new(env::current_exe().unwrap())
                .env("DOCMILL_MEASURE_EXISTING", &path)
                .args(["--exact", "corpus", "--nocapture"])
                .status()
                .unwrap()
                .success()
        );
    }
    let main = quality(&lib, QUESTIONS);
    let extra = quality(&lib, ADDITIONAL);
    assert!(
        (main + extra) * 10 >= (QUESTIONS.len() + ADDITIONAL.len()) * 9,
        "answer recall below 90%"
    );
}

fn check_chunks(
    lib: &Library,
    doc: &docmill_library::DocumentInfo,
    index: &docmill::AgentIndex,
    lines: &[&str],
) {
    let mut headings = index.headings.iter().peekable();
    let mut path = [None; 6];
    let mut seen_tables = std::collections::HashSet::new();
    let mut seen_figures = std::collections::HashSet::new();
    for id in 1..=doc.chunks as u32 {
        let h = lib.resolve_hit(doc.id, id, 0.0, "").unwrap();
        let p = lib.read(doc.id, Read::Chunk(id), usize::MAX).unwrap();
        assert_eq!(
            (p.first_line, p.last_line, p.page),
            (h.first_line, h.last_line, h.page)
        );
        assert!(!p.truncated);
        let page = index.pages[&p.page].unwrap();
        assert!(
            p.first_line >= page.first_line && p.last_line <= page.last_line,
            "{doc:?} {h:?}"
        );
        while let Some(heading) = headings.next_if(|v| v.line <= p.first_line) {
            path[heading.level - 1..].fill(None);
            path[heading.level - 1] = Some(&heading.text);
        }
        let expected: Vec<_> = path.into_iter().flatten().map(String::as_str).collect();
        assert_eq!(h.heading_path, expected, "{doc:?} {h:?}");
        let body = lines[p.first_line - 1..p.last_line].join("\n");
        match h.kind {
            Text => {
                assert!(h.item_id.is_none());
                assert!(body.contains(&p.text), "{doc:?} {h:?}");
            }
            Table => {
                let item = h.item_id.as_deref().unwrap();
                let table = index.tables.iter().find(|t| t.id == item).unwrap();
                let header = lines[table.first_line - 1..=table.first_line].join("\n");
                assert!(p.text.contains(&header) && p.text.ends_with(&body), "{h:?}");
                assert!(table.first_line <= p.first_line && p.last_line <= table.last_line);
                seen_tables.insert(table.id.as_str());
            }
            Figure => {
                let item = h.item_id.as_deref().unwrap();
                let f = index.figures.iter().find(|f| f.id == item).unwrap();
                assert!(p.text.ends_with(&body), "{h:?}");
                if let Some(caption) = &f.caption {
                    assert!(p.text.starts_with(caption), "{h:?}");
                }
                assert_eq!(
                    (p.first_line, p.last_line, p.page),
                    (f.first_line, f.last_line, f.page)
                );
                assert!(seen_figures.insert(f.id.as_str()));
            }
        }
    }
    assert_eq!(seen_tables.len(), index.tables.len());
    assert_eq!(seen_figures.len(), index.figures.len());
}
