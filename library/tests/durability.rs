mod support;
use docmill_library::{AddOptions, Library, Read, SearchOptions};
use std::{fs, sync::Barrier, thread};
use support::Temp;

#[test]
fn every_truncated_prefix_recovers_the_last_complete_commit() {
    let tmp = Temp::new();
    let path = tmp.file();
    let lib = Library::create(&path).unwrap();
    let size = || fs::metadata(&path).unwrap().len() as usize;
    let mut commits = vec![size()];
    let opts = AddOptions::default();
    lib.add_bytes(b"alpha", "a.md", &opts).unwrap();
    commits.push(size());
    lib.add_bytes(b"bravo", "b.md", &opts).unwrap();
    commits.push(size());
    lib.remove(1).unwrap();
    commits.push(size());
    lib.add_bytes(b"charlie", "c.md", &opts).unwrap();
    commits.push(size());
    let states: &[&[u32]] = &[&[], &[1], &[1, 2], &[2], &[2, 3]];
    let copy = tmp.0.join("truncated");
    fs::copy(&path, &copy).unwrap();
    let writer = fs::OpenOptions::new().write(true).open(&copy).unwrap();
    for n in (commits[0]..=size()).rev() {
        writer.set_len(n as u64).unwrap();
        let recovered = Library::open(&copy).unwrap();
        let expected = states[commits.partition_point(|end| *end <= n) - 1];
        let got = recovered
            .list()
            .unwrap()
            .iter()
            .map(|d| d.id)
            .collect::<Vec<_>>();
        assert_eq!(got, expected, "cut {n} of {commits:?}");
        for id in got {
            assert_eq!(
                recovered.markdown(id).unwrap().as_bytes(),
                recovered.raw(id).unwrap()
            );
        }
    }
    eprintln!("tested all byte boundaries from header through {commits:?}");
    drop(writer);
    let mut prefix = fs::read(&path).unwrap();
    prefix.truncate(commits[2] + (commits[3] - commits[2]) / 2);
    fs::write(&copy, prefix).unwrap();
    let recovered = Library::open(&copy).unwrap();
    assert_eq!(recovered.add_bytes(b"delta", "d.md", &opts).unwrap().id, 3);
    assert_eq!(Library::open(&copy).unwrap().raw(3).unwrap(), b"delta");
    assert_eq!(recovered.list().unwrap().len(), 3);
}

#[test]
fn garbage_and_damaged_originals_do_not_look_like_valid_data() {
    let tmp = Temp::new();
    let path = tmp.file();
    for garbage in [&b""[..], b"unrecognized format", &[0u8; 512]] {
        fs::write(&path, garbage).unwrap();
        assert!(Library::open(&path).is_err());
        assert!(Library::create(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), garbage);
    }
    fs::remove_file(&path).unwrap();
    let lib = Library::create(&path).unwrap();
    let marker = b"zz_UNIQUE_RAW_BYTES_101";
    lib.add_bytes(marker, "original.md", &AddOptions::default())
        .unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let pos = bytes
        .windows(marker.len())
        .position(|x| x == marker)
        .unwrap();
    bytes[pos] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(lib.raw(1).is_err());
    let out = tmp.0.join("bad.md");
    assert!(lib.materialize(1, &out).is_err());
    assert!(!out.exists());
}

#[test]
fn identifiers_remain_stable_across_many_inserts_and_deletes() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    for i in 1..=75 {
        let doc = lib
            .add_bytes(
                format!("part CONTROL_{i}").as_bytes(),
                "duplicate.md",
                &AddOptions::default(),
            )
            .unwrap();
        assert_eq!(doc.id, i);
    }
    for i in (1..=75).filter(|i| *i == 32 || *i == 33 || *i % 3 == 0) {
        lib.remove(i).unwrap();
    }
    let reopened = Library::open(tmp.file()).unwrap();
    let expected: Vec<_> = (1..=75).filter(|i| *i != 32 && *i % 3 != 0).collect();
    assert_eq!(
        reopened
            .list()
            .unwrap()
            .iter()
            .map(|d| d.id)
            .collect::<Vec<_>>(),
        expected
    );
    for i in expected {
        assert_eq!(reopened.markdown(i).unwrap(), format!(r"part CONTROL\_{i}"));
    }
    let hits = reopened
        .search(
            "part",
            &SearchOptions {
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hits.len(), 5);
    assert_eq!(
        hits,
        lib.search(
            "part",
            &SearchOptions {
                limit: 5,
                ..Default::default()
            }
        )
        .unwrap()
    );
    assert_eq!(
        lib.add_bytes(b"fresh", "new.md", &AddOptions::default())
            .unwrap()
            .id,
        76
    );
    assert_eq!(reopened.info(76).unwrap().name, "new.md");
}

#[test]
fn a_writer_and_many_readers_only_observe_whole_documents() {
    let tmp = Temp::new();
    let path = tmp.file();
    let lib = Library::create(&path).unwrap();
    let start = Barrier::new(7);
    let content = |n| format!("# Test\n\nSENTINEL_{n} {}", "complete ".repeat(128));
    thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                let reader = Library::open(&path).unwrap();
                let mut previous = 0;
                start.wait();
                loop {
                    let docs = reader.list().unwrap();
                    assert!(docs.len() >= previous);
                    previous = docs.len();
                    if let Some(last) = docs.last() {
                        assert_eq!(last.id as usize, docs.len());
                        assert_eq!(reader.raw(last.id).unwrap(), content(last.id).as_bytes());
                        let term = format!("SENTINEL_{}", last.id);
                        let hits = reader.search(&term, &SearchOptions::default()).unwrap();
                        assert_eq!(hits[0].doc_id, last.id);
                        let data = reader
                            .read(last.id, Read::Chunk(hits[0].chunk_id), 4096)
                            .unwrap();
                        assert!(data.text.contains(&format!(r"SENTINEL\_{}", last.id)));
                        assert!(data.text.ends_with("complete"));
                    }
                    if previous == 20 {
                        break;
                    }
                    thread::yield_now();
                }
            });
        }
        start.wait();
        for i in 1..=20 {
            let added = lib
                .add_bytes(content(i).as_bytes(), "new.md", &AddOptions::default())
                .unwrap();
            assert_eq!(added.id, i);
        }
    });
}

// v1's link is written after its payload. A crash can leave a hole, a
// partially overwritten link, or a partially persisted commit marker.
#[test]
fn torn_link_footer_and_garbage_tail_are_recoverable() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let opts = AddOptions::default();
    lib.add_bytes(b"old", "first.md", &opts).unwrap();
    let start = fs::metadata(tmp.file()).unwrap().len() as usize;
    lib.add_bytes(b"DOCMILL-LIB\0\x01\0\0\0CMIT", "second.md", &opts)
        .unwrap();
    let complete = fs::read(tmp.file()).unwrap();
    let check = |bytes: &[u8]| {
        let copy = tmp.0.join("torn");
        fs::write(&copy, bytes).unwrap();
        let old = Library::open(&copy).unwrap();
        assert_eq!(old.list().unwrap().len(), 1);
        assert_eq!(old.raw(1).unwrap(), b"old");
        assert!(old.raw(2).is_err());
        let added = old.add_bytes(b"replacement", "ok.md", &opts).unwrap();
        assert_eq!(added.id, 2);
        assert_eq!(old.raw(2).unwrap(), b"replacement");
    };
    for cut in 0..=16 {
        let mut bytes = complete[..complete.len() - 16].to_vec();
        bytes[start + cut..start + 16].fill(0);
        check(&bytes);
    }
    for i in complete.len() - 16..complete.len() {
        let mut bytes = complete.clone();
        bytes[i] ^= 0x40;
        check(&bytes);
    }
    let mut bytes = complete[..start].to_vec();
    bytes.extend_from_slice(b"uncommitted trailing junk ending CMIT");
    check(&bytes);
}

#[test]
fn a_damaged_interior_link_must_not_silently_discard_later_commits() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let opts = AddOptions::default();
    for word in ["first", "second", "third"] {
        lib.add_bytes(word.as_bytes(), "data.md", &opts).unwrap();
    }
    let good = fs::read(tmp.file()).unwrap();
    for n in 16..32 {
        let mut bytes = good.clone();
        bytes[n] ^= 1; // damage each byte of the first link
        fs::write(tmp.file(), &bytes).unwrap();
        assert!(Library::open(tmp.file()).is_err());
        assert!(lib.add_bytes(b"new", "fourth.md", &opts).is_err());
        assert_eq!(fs::read(tmp.file()).unwrap(), bytes);
    }
}

#[test]
fn damaged_pages_postings_and_directory_are_detected_on_access() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    lib.add_bytes(b"calibration", "sample.md", &Default::default())
        .unwrap();
    let bytes = fs::read(tmp.file()).unwrap();
    let flip = |n: usize| {
        let mut damaged = bytes.clone();
        damaged[n] ^= 1;
        fs::write(tmp.file(), damaged).unwrap();
    };
    // Markdown starts immediately after the original. For a one-term index
    // the very first posting immediately precedes the only term entry.
    flip(16 + 16 + 11);
    assert!(lib.read(1, Read::Page(1), 40).is_err());
    let term = bytes
        .windows(12)
        .position(|w| w == b"\x0bcalibration")
        .unwrap();
    flip(term - 1);
    assert!(lib.search("calibration", &Default::default()).is_err());
    flip(bytes.len() - 16 - 260);
    assert!(lib.list().is_err());
    flip(12);
    assert!(Library::open(tmp.file()).is_err());
}

#[test]
#[ignore = "larger directory, 1057 durable commits and a high frequency term"]
fn large_directory_and_multi_block_postings() {
    let tmp = Temp::new();
    let lib = Library::create(tmp.file()).unwrap();
    let opts = AddOptions::default();
    for n in 1..=1056 {
        assert_eq!(
            lib.add_bytes(format!("sample key{n}").as_bytes(), "small.md", &opts)
                .unwrap()
                .id,
            n
        );
    }
    let mut table = "Name,Comment\n".to_owned();
    for n in 1..=32768 {
        table.push_str(&format!("K{n},frequent\n"));
    }
    let doc = lib.add_bytes(table.as_bytes(), "large.csv", &opts).unwrap();
    assert_eq!(doc.chunks, 4096);
    let live = Library::open(tmp.file()).unwrap();
    assert_eq!(live.list().unwrap().len(), 1057);
    for i in [1, 32, 33, 1024, 1025, 1056] {
        assert_eq!(live.raw(i).unwrap(), format!("sample key{i}").as_bytes());
        lib.remove(i).unwrap();
        assert!(live.info(i).is_err());
    }
    let hits = live
        .search(
            "frequent",
            &SearchOptions {
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hits.len(), 5);
    assert!(hits.iter().all(|h| h.doc_id == doc.id));
    let now = std::time::Instant::now();
    for _ in 0..200 {
        let text = live.read(1026, Read::Page(1), 256).unwrap();
        assert_eq!(text.text, "sample key1026");
    }
    eprintln!("200 1-K-document reads {:?}", now.elapsed());
}

// Each prefix of a file being appended to, by add, add_converted or import,
// opens with the last complete document and accepts the next append.
#[test]
fn a_cut_append_or_import_keeps_the_old_documents() {
    use docmill_library::Converted;
    let tmp = Temp::new();
    let opts = AddOptions::default();
    let from = Library::create(tmp.0.join("from.dml")).unwrap();
    from.add_bytes(b"# Imported\n\nIMPORTED_ONE", "one.md", &opts)
        .unwrap();
    from.add_bytes(b"Pin,Limit\nIMPORTED_TWO,3mA\n", "two.csv", &opts)
        .unwrap();
    // Start from a version 1 file, so the cut also crosses the header upgrade.
    let path = tmp.file();
    fs::write(&path, include_bytes!("fixtures/v1.dml")).unwrap();
    let lib = Library::open(&path).unwrap();
    let size = || fs::metadata(&path).unwrap().len() as usize;
    let mut commits = vec![size()];
    let (md, index) = docmill::convert_bytes(
        b"Name\nCONVERTED_ONLY\n",
        "c.csv",
        &Library::conversion_options(),
    )
    .unwrap()
    .markdown_with_index();
    let converted = Converted {
        name: "c.csv",
        markdown: &md,
        index: &index,
        original: None,
    };
    lib.add_converted(converted, &opts).unwrap();
    commits.push(size());
    lib.import(&from, &opts).unwrap();
    let complete = fs::read(&path).unwrap();
    // The two imported documents are separate transactions.
    // The header already says 2 in every cut, as after a crash that
    // followed the upgrade but preceded the first version 2 commit.
    assert_eq!(complete[12], 2);
    let mut ends = vec![];
    let mut start = commits[1];
    while start < complete.len() {
        let end = u64::from_le_bytes(complete[start..start + 8].try_into().unwrap()) as usize;
        ends.push(end);
        start = end;
    }
    assert_eq!(ends.len(), 2);
    let commits = [commits[0], commits[1], ends[0], ends[1]];
    let copy = tmp.0.join("cut.dml");
    for n in commits[0]..=complete.len() {
        fs::write(&copy, &complete[..n]).unwrap();
        let cut = Library::open(&copy).unwrap();
        let live = commits.partition_point(|end| *end <= n) - 1;
        let docs = cut.list().unwrap();
        assert_eq!(docs.len(), 2 + live, "cut {n} of {commits:?}");
        assert_eq!(
            cut.raw(1).unwrap(),
            b"Pin,Idle current\nSENSE_EN,35uA\nPORT_B,12mA\n"
        );
        assert!(cut.markdown(2).unwrap().contains("RESET"));
        if live >= 1 {
            assert!(cut.markdown(3).unwrap().contains("CONVERTED"));
        }
        if live >= 3 {
            assert_eq!(cut.raw(5).unwrap(), b"Pin,Limit\nIMPORTED_TWO,3mA\n");
        }
        // Only sample the slower append path.
        if n % 97 == 0 || commits.contains(&n) {
            let next = cut.add_bytes(b"after the cut", "next.md", &opts).unwrap();
            assert_eq!(next.id as usize, 3 + live);
            assert_eq!(
                Library::open(&copy).unwrap().raw(next.id).unwrap(),
                b"after the cut"
            );
        }
    }
}
