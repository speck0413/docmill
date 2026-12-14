//! Independent v1 reader for a generated collection. Exercise the public
//! format contract without private reader functions or serde record types.
mod support;
use docmill_library::Library;
use serde_json::Value;
use std::fs;

fn n32(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().unwrap()) as usize
}
fn n64(b: &[u8]) -> usize {
    u64::from_le_bytes(b[..8].try_into().unwrap()) as usize
}
fn number(n: &Value) -> usize {
    n.as_u64().unwrap() as usize
}
fn checked_entry<'a>(data: &'a [u8], entry: &[u8]) -> &'a [u8] {
    let offset = n32(entry);
    let length = n32(&entry[4..]);
    let stream = &data[offset..offset + length];
    assert_eq!(n32(&entry[8..]), crc32fast::hash(stream) as usize);
    stream
}

fn array(data: &[u8], descriptor: &Value) -> Vec<u8> {
    let mut raw = Vec::new();
    for i in 0..number(&descriptor["len"]).div_ceil(16_384) {
        let addr = number(&descriptor["dir"]) + 12 * i;
        let stream = checked_entry(data, &data[addr..]);
        raw.extend(miniz_oxide::inflate::decompress_to_vec_with_limit(stream, 16_384).unwrap());
    }
    assert_eq!(raw.len(), number(&descriptor["len"]));
    raw
}

#[test]
fn independently_follow_v2_to_the_original_text_and_postings() {
    let tmp = support::Temp::new();
    let library = Library::create(tmp.file()).unwrap();
    library
        .add_bytes(b"prior", "first.md", &Default::default())
        .unwrap();
    let mut csv = String::from("port,label\n");
    for n in 0..800 {
        csv.push_str(&format!("SENSOR_{n},sample\n"));
    }
    let doc = library
        .add_bytes(csv.as_bytes(), "ports.csv", &Default::default())
        .unwrap();
    library.remove(1).unwrap();
    let bytes = fs::read(tmp.file()).unwrap();
    assert_eq!(&bytes[..16], b"DOCMILL-LIB\0\x02\0\0\0");
    let mut start = 16;
    for high in [1, 2, 2] {
        let link = &bytes[start..start + 16];
        let end = n64(link);
        assert_eq!(n32(&link[8..]), high);
        let mut digest = crc32fast::Hasher::new();
        digest.update(&(start as u64).to_le_bytes());
        digest.update(&link[..12]);
        assert_eq!(n32(&link[12..]), digest.finalize() as usize);
        let footer = &bytes[end - 16..end];
        assert_eq!(n64(footer), start);
        let mut digest = crc32fast::Hasher::new();
        digest.update(&(end as u64).to_le_bytes());
        digest.update(&footer[..8]);
        assert_eq!(n32(&footer[8..]), digest.finalize() as usize);
        assert_eq!(&footer[12..], b"CMIT");
        start = end;
    }
    assert_eq!(start, bytes.len());
    let root = &bytes[start - 16 - 260..start - 16];
    assert_eq!(crc32fast::hash(&root[..256]) as usize, n32(&root[256..]));
    assert_eq!(n64(root), 0); // deleted
    let rec = &bytes[n64(&root[8..])..];
    let json = &rec[8..8 + n32(rec)];
    assert_eq!(crc32fast::hash(json) as usize, n32(&rec[4..]));
    let meta: Value = serde_json::from_slice(json).unwrap();
    assert_eq!(meta["info"]["id"], 2);
    assert_eq!(meta["info"]["has_original"], true);
    let base = number(&meta["base"]);
    assert_eq!(
        &bytes[base - number(&meta["info"]["size"])..base],
        csv.as_bytes()
    );
    let data = &bytes[base..];
    let markdown = array(data, &meta["markdown"]);
    assert!(markdown.len() > 16_384);
    assert_eq!(markdown, library.markdown(doc.id).unwrap().as_bytes());
    let index: docmill::AgentIndex = serde_json::from_slice(&array(data, &meta["index"])).unwrap();
    assert_eq!(index, library.index(doc.id).unwrap());
    let lines = array(data, &meta["lines"]);
    let pair = array(data, &meta["tables"]);
    let a = n32(&lines[(n32(&pair) - 1) * 8..]);
    let b = n32(&lines[n32(&pair[4..]) * 8..]) - 1;
    assert_eq!(&markdown[a..b], markdown);
    let chunks = array(data, &meta["chunks"]);
    assert_eq!(chunks.len(), 100 * 64);
    let row = &chunks[64..128];
    assert_eq!(n32(&row[16..]), 1);
    let prefix = array(data, &meta["prefixes"]);
    let mut text = prefix[n32(&row[32..])..n32(&row[36..])].to_vec();
    text.extend(&markdown[n32(&row[24..])..n32(&row[28..])]);
    assert_eq!(
        String::from_utf8(text).unwrap(),
        library
            .read(doc.id, docmill_library::Read::Chunk(2), 4096)
            .unwrap()
            .text
    );

    let key = b"sample";
    let terms = &meta["terms"];
    let slot = crc32fast::hash(key) as usize % number(&terms["buckets"]);
    let mut bucket = checked_entry(data, &data[number(&terms["dir"]) + slot * 12..]);
    loop {
        let size = bucket[0] as usize;
        let word = &bucket[1..=size];
        bucket = &bucket[1 + size..];
        if word == key {
            break;
        }
        bucket = &bucket[16..];
    }
    assert_eq!(n32(bucket), 100);
    // Every chunk has eight occurrences, gap one, hence code 3 and tf 8.
    assert_eq!(checked_entry(data, &bucket[4..]), [3, 8].repeat(100));
}
