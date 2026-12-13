//! Public API exercised as an external, model-free host.
use docmill::{Error, ImageMode, Limit, Options, convert_bytes, convert_path};
use serde_json::Value;
use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[test]
fn path_and_named_bytes_have_the_same_source() {
    let dir = std::env::temp_dir().join(format!("docmill-host-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("part.rev.HTML");
    let bytes=br#"<h1>M_1</h1><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="><table><tr><th>Pin</th><th>Number</th></tr><tr><td>VDD</td><td>1</td></tr></table>"#;
    fs::write(&path, bytes).unwrap();
    let events = Arc::new(Mutex::new(vec![]));
    let sink = events.clone();
    let mut opts = Options {
        image_mode: ImageMode::Referenced,
        compact_tables: true,
        max_bytes: Some(bytes.len()),
        max_pages: Some(1),
        progress: Some(Arc::new(move |done, total| {
            sink.lock().unwrap().push((done, total))
        })),
        ..Default::default()
    };
    let doc = convert_path(&path, &opts).unwrap();
    assert_eq!(&*events.lock().unwrap(), &[(1, 1)]);
    let buf = convert_bytes(bytes, "anywhere/part.rev.HTML", &opts).unwrap();
    assert_eq!(buf.to_markdown(), doc.to_markdown());
    assert!(doc.to_markdown().contains("| Pin | Number |"));
    assert_eq!(doc.to_json(), buf.to_json());
    assert!(doc.to_text().contains("M_1"));
    let j: Value = serde_json::from_str(&doc.to_json()).unwrap();
    assert_eq!(j["origin"]["filename"], "part.rev.HTML");
    let uri = j["pictures"][0]["image"]["uri"].as_str().unwrap();
    assert!(uri.starts_with("part.rev_artifacts/"));
    assert!(doc.to_markdown().contains(&format!("![Image]({uri})")));
    let paths = doc.write_referenced_images(dir.join("assets")).unwrap();
    assert_eq!(paths, [dir.join("assets").join(uri)]);
    assert!(fs::read(&paths[0]).unwrap().starts_with(b"\x89PNG"));
    opts.max_bytes = Some(bytes.len() - 1);
    for result in [
        convert_path(&path, &opts),
        convert_bytes(bytes, "x.html", &opts),
    ] {
        assert!(matches!(
            result,
            Err(Error::TooLarge {
                limit: Limit::Bytes,
                ..
            })
        ));
    }
    assert_eq!(&*events.lock().unwrap(), &[(1, 1), (1, 1)]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typed_errors_and_single_page_limits() {
    let opts = Options::default();
    assert!(matches!(
        convert_bytes(b"", "x.invalid", &opts),
        Err(Error::UnsupportedFormat(_))
    ));
    assert!(matches!(
        convert_bytes(b"%PDF-1.7", "x.pdf", &opts),
        Err(Error::Parse(_))
    ));
    assert!(matches!(
        convert_bytes(&[255], "x.md", &opts),
        Err(Error::Parse(_))
    ));
    assert!(matches!(
        convert_path("missing-dir/file.pdf", &opts),
        Err(Error::Io(_))
    ));
    let no_pages = Options {
        max_pages: Some(0),
        ..Default::default()
    };
    for name in ["x.md", "a.csv", "x.htm"] {
        assert!(matches!(
            convert_bytes(b"content", name, &no_pages),
            Err(Error::TooLarge {
                limit: Limit::Pages,
                ..
            })
        ));
    }
    let flag = Arc::new(AtomicBool::new(true));
    let cancelled = Options {
        cancel: Some(flag.clone()),
        ..Default::default()
    };
    assert!(matches!(
        convert_bytes(b"", "x.pdf", &cancelled),
        Err(Error::Cancelled)
    ));
    flag.store(false, Ordering::Release);
    assert!(convert_bytes(b"x\ny", "x.csv", &cancelled).is_ok());
}
