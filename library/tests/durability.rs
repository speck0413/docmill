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
