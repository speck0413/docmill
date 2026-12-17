//! layout: heron in ONNX Runtime on docmill's own scale-1 render, against Docling's raw
//! clusters (before post-processing). Model-level agreement: a Docling detection is
//! matched by a docmill one with the same label and IoU >= 0.9 (greedy, best IoU).
//! Model path: $DOCMILL_LAYOUT_ONNX.

use crate::RefPage;
use docmill::docling::geom::BBox;
use docmill::docling::layout::LayoutModel;
use docmill::docling::parse::Doc;
use std::path::Path;

pub fn run(pdf: &Path, pages: &[RefPage]) -> anyhow::Result<()> {
    let model = LayoutModel::load(Path::new(&std::env::var("DOCMILL_LAYOUT_ONNX")?), 4)?;
    let doc = Doc::open(pdf)?;
    let (mut ident, mut total_ref, mut matched, mut extra) = (0, 0, 0, 0);
    let mut max_dev = 0.0f64;
    let mut near = 0;
    for r in pages {
        let page = doc.page(r.no - 1)?;
        let img = page.render(1.0)?;
        let mine = model.predict(&img, page.width, page.height)?;
        let raw = r.json["raw"].as_array().unwrap();
        let refs: Vec<(String, f64, BBox)> = raw
            .iter()
            .map(|c| {
                let b: Vec<f64> = c["bbox"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                (c["label"].as_str().unwrap().to_string(), c["conf"].as_f64().unwrap(), BBox::tl(b[0], b[1], b[2], b[3]))
            })
            .collect();
        total_ref += refs.len();
        let mut used = vec![false; mine.len()];
        let mut page_ok = refs.len() == mine.len();
        for (label, conf, bbox) in &refs {
            let best = mine
                .iter()
                .enumerate()
                .filter(|(i, m)| !used[*i] && &m.label == label)
                .map(|(i, m)| (i, m.bbox.intersection_over_union(bbox)))
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
            match best {
                Some((i, iou)) if iou >= 0.9 => {
                    used[i] = true;
                    matched += 1;
                    let m = &mine[i].bbox;
                    let dev = [(m.l - bbox.l).abs(), (m.t - bbox.t).abs(), (m.r - bbox.r).abs(), (m.b - bbox.b).abs()]
                        .into_iter()
                        .fold(0.0, f64::max);
                    max_dev = max_dev.max(dev);
                    if dev > 0.5 {
                        page_ok = false;
                    }
                }
                _ => {
                    page_ok = false;
                    if *conf < 0.4 {
                        near += 1;
                    }
                    println!("page {}: docling {label} {conf:.3} {:?} unmatched", r.no, bbox.as_tuple());
                }
            }
        }
        for (i, m) in mine.iter().enumerate() {
            if !used[i] {
                extra += 1;
                if m.confidence < 0.4 {
                    near += 1;
                }
                println!("page {}: docmill {} {:.3} {:?} unmatched", r.no, m.label, m.confidence, m.bbox.as_tuple());
            }
        }
        ident += page_ok as usize;
    }
    println!(
        "pages {} same-detections {} | docling detections {} matched {} docmill-only {} | unmatched near threshold (<0.4) {} | max box deviation of matched {:.3} pt",
        pages.len(),
        ident,
        total_ref,
        matched,
        extra,
        near,
        max_dev
    );
    Ok(())
}
