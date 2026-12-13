//! Deterministic damaged-input smoke test. Isolation matters here: neither
//! a blocked decoder nor a stack overflow can be caught by catch_unwind.
mod support;
use docmill::{Error, Options, convert_bytes};
use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn exercise(bytes: &[u8], name: &str) {
    let options = Options {
        max_pages: Some(4),
        ..Options::default()
    };
    match convert_bytes(bytes, name, &options) {
        Ok(d) => {
            // Exercise graph construction as well as parsing.
            let _ = d.to_text();
            let _ = d.to_markdown();
            let _ = d.to_json();
        }
        Err(Error::Parse(s)) => assert!(!s.contains("panicked"), "{name}: {s}"),
        Err(_) => (),
    }
}

fn mutate(data: &[u8], name: &str) {
    let len = data.len();
    for cut in [0, 1, len / 4, len / 2, len.saturating_sub(7)] {
        exercise(&data[..cut.min(len)], name);
    }
    for offset in [0, len / 3, len / 2, len.saturating_sub(24)] {
        let mut bytes = data.to_vec();
        for (i, b) in bytes[offset..].iter_mut().take(16).enumerate() {
            *b ^= 0xA5_u8.rotate_left(i as u32);
        }
        exercise(&bytes, name)
    }
}

// Also corrupt actual page commands. The four-page ceiling on arbitrary
// mutations above keeps rewritten /Count fields and model runs bounded.
fn damaged_page(data: &[u8], name: &str) {
    let mut pdf = lopdf::Document::load_mem(data).unwrap();
    let pages = pdf.get_pages();
    pdf.delete_pages(&pages.keys().copied().skip(1).collect::<Vec<_>>());
    pdf.prune_objects();
    let page = pages[&1];
    let mut content = pdf.get_page_content_with_limit(page, 64 << 20).unwrap();
    content.truncate(content.len() * 2 / 3);
    content.extend_from_slice(b"\nq BT [ (truncated) 7 -0.4 ");
    pdf.change_page_content(page, content).unwrap();
    let mut damaged = vec![];
    pdf.save_to(&mut damaged).unwrap();
    exercise(&damaged, name);
}

fn local_samples() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::{Cursor, Write};
    mutate(b"p,q\n1,2\n3,4\n", "sample.csv");
    mutate(b"# H\n\n|A|B|\n|-|-|\n|1|2|\n", "sample.md");
    let png = include_bytes!("fixtures/limits.png");
    for data in [&png[..png.len() / 2], &png[..png.len() - 1]] {
        let img = format!(
            r#"<h1>Example</h1><img src="data:image/png;base64,{}">"#,
            STANDARD.encode(data)
        );
        mutate(img.as_bytes(), "sample.html");
        exercise(img.as_bytes(), "sample.html");
    }
    for (name, path) in [
        ("s.xlsx", "xl/workbook.xml"),
        ("s.docx", "word/document.xml"),
        ("s.pptx", "ppt/presentation.xml"),
    ] {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        z.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"<document><p>example</p></document>").unwrap();
        mutate(&z.finish().unwrap().into_inner(), name)
    }
    let mut pdf = lopdf::Document::with_version("1.5");
    let parent = pdf.new_object_id();
    let contents = pdf.add_object(lopdf::Stream::new(
        lopdf::dictionary! {},
        b"q 50 50 70 70 re S Q".to_vec(),
    ));
    let page =
        pdf.add_object(lopdf::dictionary! {"Type"=>"Page","Parent"=>parent,"Contents"=>contents});
    pdf.objects.insert(
        parent,
        lopdf::dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
    );
    let root = pdf.add_object(lopdf::dictionary! {"Type"=>"Catalog","Pages"=>parent});
    pdf.trailer.set("Root", root);
    let mut bytes = vec![];
    pdf.save_to(&mut bytes).unwrap();
    mutate(&bytes, "s.pdf");
    damaged_page(&bytes, "s.pdf");
}

#[test]
fn damaged_inputs() {
    const KEY: &str = "DOCMILL_TEST_DAMAGED_INPUT";
    let corpus = support::corpus();
    if let Some(id) = std::env::var_os(KEY) {
        let id = id.to_str().unwrap().parse::<usize>().unwrap();
        if id == 0 {
            return local_samples();
        }
        let path = &corpus[id - 1];
        let name = path.file_name().unwrap().to_str().unwrap();
        let data = fs::read(path).unwrap();
        mutate(&data, name);
        if name.ends_with(".pdf") {
            damaged_page(&data, name)
        }
        return;
    }
    let exe = std::env::current_exe().unwrap();
    for i in 0..=corpus.len() {
        let name = if i == 0 {
            "generated samples".into()
        } else {
            corpus[i - 1].display().to_string()
        };
        let mut child = Command::new(&exe)
            .args(["--exact", "damaged_inputs", "--nocapture"])
            .stdout(std::process::Stdio::null())
            .env(KEY, i.to_string())
            .spawn()
            .unwrap();
        let started = Instant::now();
        let limit = Duration::from_secs(if cfg!(debug_assertions) { 180 } else { 45 });
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success(), "decoder failed for {name}: {status}");
                break;
            }
            if started.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                panic!("decoder timeout after {limit:?} on {name}");
            }
            thread::sleep(Duration::from_millis(15));
        }
    }
    eprintln!(
        "Damaged copies tested for {} corpus originals and generated samples",
        corpus.len()
    );
}

#[test]
fn reject_oversize_rectangles_before_export() {
    let mut ragged = "x,".repeat(8000);
    ragged.push_str(&"\ny".repeat(8000));
    assert!(convert_bytes(ragged.as_bytes(), "sparse.csv", &Default::default()).is_err());
    let mut padded = "x".repeat(100_000);
    padded.push_str(&"\ny".repeat(20_000));
    assert!(convert_bytes(padded.as_bytes(), "padded.csv", &Default::default()).is_err());
}
