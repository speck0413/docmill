//! Stage-by-stage comparison with a Docling run recorded by
//! scripts/docling_dump_stages.py: `docling_check STAGE PDF REF_DIR`.
//! REF_DIR holds chunk folders (0001, 0061, ...) each with pages/NNNN.json and doc.json.
//! Each stage feeds Docling's recorded input to docmill's port of that stage and
//! compares the output with Docling's recorded output. Stages: parse, layout, post, tables, doc.

mod doc;
mod layout;
mod parse;
mod post;
mod tables;

use std::path::{Path, PathBuf};

pub struct RefPage {
    pub no: usize,
    pub chunk: PathBuf,
    pub json: serde_json::Value,
}

/// Every recorded page under REF_DIR, in page order.
pub fn ref_pages(refdir: &Path) -> anyhow::Result<Vec<RefPage>> {
    let mut pages = Vec::new();
    for chunk in std::fs::read_dir(refdir)? {
        let chunk = chunk?.path();
        let dir = chunk.join("pages");
        if !dir.is_dir() {
            continue;
        }
        for f in std::fs::read_dir(dir)? {
            let f = f?.path();
            let no: usize = f.file_stem().unwrap().to_str().unwrap().parse()?;
            pages.push(RefPage { no, chunk: chunk.clone(), json: serde_json::from_slice(&std::fs::read(&f)?)? });
        }
    }
    pages.sort_by_key(|p| p.no);
    Ok(pages)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (stage, pdf, refdir) = (args[1].as_str(), Path::new(&args[2]), Path::new(&args[3]));
    let pages = ref_pages(refdir)?;
    match stage {
        "parse" => parse::run(pdf, &pages),
        "layout" => layout::run(pdf, &pages),
        "post" => post::run(pdf, &pages),
        "tables" => tables::run(pdf, &pages),
        "doc" => doc::run(pdf, refdir, &pages),
        _ => anyhow::bail!("stage must be parse, layout, post, tables or doc"),
    }
}
