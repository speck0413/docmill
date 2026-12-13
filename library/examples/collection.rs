//! Run without arguments for a temporary, self-contained demonstration.
//! With COLLECTION FILE QUERY, keep the collection and embed FILE.
use docmill_library::{AddOptions, Library, Read, SearchOptions};
use std::{
    env, fs,
    sync::{Arc, atomic::AtomicBool},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let demo = env::temp_dir().join(format!("docmill-demo-{}.dml", std::process::id()));
    let options = AddOptions {
        max_bytes: Some(64 << 20),
        cancel: Some(Arc::new(AtomicBool::new(false))),
        progress: Some(Arc::new(|done, total| {
            if done == total {
                eprintln!("Converted {done}/{total}");
            }
        })),
        ..Default::default()
    };
    let (collection, source, query) = match args.as_slice() {
        [] => {
            let lib = Library::create(&demo)?;
            let bytes = "Signal,Standby current\nSENSE_EN,35µA\nADC_EN,120µA\n".as_bytes();
            let doc = lib.add_bytes(bytes, "limits.csv", &options)?;
            assert_eq!(lib.raw(doc.id)?, bytes);
            (lib, doc, "35 uA")
        }
        [path, input, query] => {
            let lib = if fs::exists(path)? {
                Library::open(path)?
            } else {
                Library::create(path)?
            };
            let doc = lib.add_path(input, &options)?;
            (lib, doc, query.as_str())
        }
        _ => return Err("supply COLLECTION FILE QUERY or no arguments".into()),
    };
    let opts = SearchOptions {
        doc: Some(source.id),
        limit: 3,
        ..Default::default()
    };
    for hit in collection.search(query, &opts)? {
        let chunk = collection.read(hit.doc_id, Read::Chunk(hit.chunk_id), 2048)?;
        println!(
            "p{}  {}  L{}-{}  {:.2}\n{}",
            hit.page, hit.name, hit.first_line, hit.last_line, hit.score, chunk.text
        );
    }
    if args.is_empty() {
        fs::remove_file(demo)?;
    }
    Ok(())
}
