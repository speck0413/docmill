//! Stage-by-stage comparison with a Docling run recorded by
//! scripts/docling_dump_stages.py: `docling_check PDF REF_DIR [stage...]`.
//! Stages: parse (cells and page images). Prints one line per page that differs.

use docmill::docling::parse::Doc;
use sha2::{Digest, Sha256};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let pdf = Path::new(&args[1]);
    let refdir = Path::new(&args[2]);
    let doc = Doc::open(pdf)?;
    let mut pages: Vec<(usize, serde_json::Value)> = Vec::new();
    for chunk in std::fs::read_dir(refdir)? {
        let dir = chunk?.path().join("pages");
        if !dir.is_dir() {
            continue;
        }
        for f in std::fs::read_dir(dir)? {
            let f = f?.path();
            let no: usize = f.file_stem().unwrap().to_str().unwrap().parse()?;
            pages.push((no, serde_json::from_slice(&std::fs::read(&f)?)?));
        }
    }
    pages.sort_by_key(|p| p.0);
    let (mut same_cells, mut same_img1, mut same_img2) = (0, 0, 0);
    for (no, r) in &pages {
        let page = doc.page(no - 1)?;
        let pre = &r["pre"];
        let cells = pre["cells"].as_array().unwrap();
        let mut ok = cells.len() == page.lines.len();
        if ok {
            for (c, m) in cells.iter().zip(&page.lines) {
                let rr: Vec<f64> = c["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                let mr = [m.rect.r_x0, m.rect.r_y0, m.rect.r_x1, m.rect.r_y1, m.rect.r_x2, m.rect.r_y2, m.rect.r_x3, m.rect.r_y3];
                if c["text"].as_str().unwrap() != m.text || rr != mr {
                    ok = false;
                    println!("page {no}: cell {} {:?} vs {:?} {:?} vs {:?}", m.index, c["text"], m.text, rr, mr);
                    break;
                }
            }
        } else {
            println!("page {no}: {} cells vs {}", cells.len(), page.lines.len());
        }
        same_cells += ok as usize;
        for (scale, key, count) in [(1.0, "img1", &mut same_img1), (2.0, "img2", &mut same_img2)] {
            let img = page.render(scale)?;
            let want = &pre[key];
            let digest: String = Sha256::digest(img.as_raw()).iter().map(|b| format!("{b:02x}")).collect();
            if want[0].as_u64() == Some(img.width() as u64) && want[1].as_u64() == Some(img.height() as u64) && want[2].as_str() == Some(&digest) {
                *count += 1;
            } else {
                println!("page {no}: {key} differs ({}x{} vs {want})", img.width(), img.height());
            }
        }
    }
    println!("pages {} cells-identical {} img1-identical {} img2-identical {}", pages.len(), same_cells, same_img1, same_img2);
    Ok(())
}
