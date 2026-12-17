//! parse: line cells (text and rectangle), the page images at scale 1 and 2, and
//! the page parse_score where the chunk recorded confidence.json.

use crate::RefPage;
use docmill::docling::confidence::parse_score;
use docmill::docling::parse::Doc;
use sha2::{Digest, Sha256};
use std::path::Path;

pub fn run(pdf: &Path, pages: &[RefPage]) -> anyhow::Result<()> {
    let doc = Doc::open(pdf)?;
    let (mut same_cells, mut same_img1, mut same_img2, mut scored, mut same_score) = (0, 0, 0, 0, 0);
    for r in pages {
        let no = r.no;
        let page = doc.page(no - 1)?;
        let pre = &r.json["pre"];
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
        if let Ok(bytes) = std::fs::read(r.chunk.join("confidence.json")) {
            let c: serde_json::Value = serde_json::from_slice(&bytes)?;
            let want = c["pages"][no.to_string()]["parse_score"].as_f64().unwrap_or(f64::NAN);
            let got = parse_score(page.lines.iter().map(|c| c.text.as_str()));
            scored += 1;
            if got == want || (got.is_nan() && want.is_nan()) {
                same_score += 1;
            } else {
                println!("page {no}: parse_score {got} vs {want}");
            }
        }
        for (scale, key, count) in [(1.0, "img1", &mut same_img1), (2.0, "img2", &mut same_img2)] {
            let img = page.render(scale)?;
            let want = &pre[key];
            let digest: String = Sha256::digest(img.as_raw()).iter().map(|b| format!("{b:02x}")).collect();
            if want[0].as_u64() == Some(img.width() as u64)
                && want[1].as_u64() == Some(img.height() as u64)
                && want[2].as_str() == Some(&digest)
            {
                *count += 1;
            } else {
                println!("page {no}: {key} differs ({}x{} vs {want})", img.width(), img.height());
            }
        }
    }
    println!(
        "pages {} cells-identical {} img1-identical {} img2-identical {} parse-score {}/{}",
        pages.len(),
        same_cells,
        same_img1,
        same_img2,
        same_score,
        scored
    );
    Ok(())
}
