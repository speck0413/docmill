//! cargo run --offline --locked -p docmill --example ingest -- [input] [output-dir]
use docmill::{Error, ImageMode, Options, convert_bytes, convert_path};
use std::{
    env, fs,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

fn main() -> docmill::Result<()> {
    let mut args = env::args_os().skip(1);
    let path = args.next().map(PathBuf::from);
    let output = args.next().map(PathBuf::from);
    // A UI can keep a clone and call cancel.store(true, Ordering::Release)
    // from another thread.
    let cancel = Arc::new(AtomicBool::new(false));
    let options = Options {
        image_mode: ImageMode::Referenced,
        page_markers: true,
        compact_tables: true,
        strict_docling: false,
        max_pages: Some(2_000),
        max_bytes: Some(64 << 20),
        cancel: Some(cancel),
        progress: Some(Arc::new(|done, total| {
            eprintln!("Converted {done}/{total}")
        })),
        ..Default::default()
    };
    let result = match path {
        Some(file) => convert_path(file, &options),
        None => convert_bytes(b"Name,Limit,Unit\nProbe,42,mV\n", "limits.csv", &options),
    };
    let doc = match result {
        Err(Error::Cancelled) => return Ok(()),
        result => result?,
    };
    for warning in &doc.warnings {
        eprintln!("Warning: {warning}")
    }
    let (markdown, index) = doc.markdown_with_index();
    eprintln!(
        "{} pages, {} tables, {} figures",
        index.counts.pages, index.counts.tables, index.counts.figures
    );
    if let Some(dir) = output {
        fs::create_dir_all(&dir)?;
        doc.write_referenced_images(&dir)?;
        fs::write(dir.join("attachment.md"), markdown)?;
        fs::write(dir.join("attachment.index.json"), index.json())?;
        fs::write(dir.join("attachment.txt"), doc.to_text())?;
        fs::write(dir.join("attachment.json"), doc.to_json())?;
    } else {
        println!("{markdown}");
    }
    Ok(())
}
