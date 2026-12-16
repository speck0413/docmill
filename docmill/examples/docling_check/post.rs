//! post: Docling's raw layout clusters through docmill's LayoutPostprocessor port,
//! compared with Docling's post-processed clusters (order, ids, labels,
//! confidences, boxes, cell indices, children) and, where the chunk recorded
//! confidence.json, the page layout_score.

use crate::RefPage;
use docmill::docling::geom::BBox;
use docmill::docling::parse::Doc;
use docmill::docling::postprocess::{layout_score, postprocess};
use docmill::docling::types::Cluster;
use serde_json::Value;
use std::path::Path;

fn raw_cluster(v: &Value) -> Cluster {
    let b: Vec<f64> = v["bbox"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    Cluster {
        id: v["id"].as_u64().unwrap() as usize,
        label: v["label"].as_str().unwrap().into(),
        bbox: BBox::tl(b[0], b[1], b[2], b[3]),
        confidence: v["conf"].as_f64().unwrap(),
        cells: Vec::new(),
        children: Vec::new(),
    }
}

/// First difference between a docmill cluster and a recorded one, if any.
fn diff(m: &Cluster, r: &Value, path: &str) -> Option<String> {
    let b: Vec<f64> = r["bbox"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let cells: Vec<usize> = r["cells"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
    let mine_cells: Vec<usize> = m.cells.iter().map(|c| c.index).collect();
    if m.id as u64 != r["id"].as_u64().unwrap()
        || m.label != r["label"].as_str().unwrap()
        || m.confidence != r["conf"].as_f64().unwrap()
    {
        return Some(format!("{path}: {} {} {} vs {} {} {}", m.id, m.label, m.confidence, r["id"], r["label"], r["conf"]));
    }
    if [m.bbox.l, m.bbox.t, m.bbox.r, m.bbox.b] != b[..] {
        return Some(format!("{path} id {}: bbox {:?} vs {:?}", m.id, [m.bbox.l, m.bbox.t, m.bbox.r, m.bbox.b], b));
    }
    if mine_cells != cells {
        return Some(format!("{path} id {}: cells {:?} vs {:?}", m.id, mine_cells, cells));
    }
    let kids = r["children"].as_array().unwrap();
    if kids.len() != m.children.len() {
        return Some(format!("{path} id {}: {} children vs {}", m.id, m.children.len(), kids.len()));
    }
    for (i, (mk, rk)) in m.children.iter().zip(kids).enumerate() {
        if let Some(d) = diff(mk, rk, &format!("{path}.{i}")) {
            return Some(d);
        }
    }
    None
}

pub fn run(pdf: &Path, pages: &[RefPage]) -> anyhow::Result<()> {
    let doc = Doc::open(pdf)?;
    let (mut same, mut scored, mut same_score, mut n) = (0, 0, 0, 0);
    for r in pages {
        let (Some(raw), Some(post)) = (r.json["raw"].as_array(), r.json["post"].as_array()) else { continue };
        n += 1;
        let page = doc.page(r.no - 1)?;
        let mine = postprocess(raw.iter().map(raw_cluster).collect(), &page.lines, page.width, page.height);
        let mut bad = None;
        if mine.len() != post.len() {
            bad = Some(format!("{} clusters vs {}", mine.len(), post.len()));
        } else {
            for (i, (m, p)) in mine.iter().zip(post).enumerate() {
                if let Some(d) = diff(m, p, &i.to_string()) {
                    bad = Some(d);
                    break;
                }
            }
        }
        match bad {
            None => same += 1,
            Some(d) => println!("page {}: {d}", r.no),
        }
        let conf = r.chunk.join("confidence.json");
        if let Ok(bytes) = std::fs::read(&conf) {
            let c: Value = serde_json::from_slice(&bytes)?;
            if let Some(want) = c["pages"][r.no.to_string()]["layout_score"].as_f64() {
                scored += 1;
                let got = layout_score(&mine);
                if got == want {
                    same_score += 1;
                } else {
                    println!("page {}: layout_score {got} vs {want}", r.no);
                }
            }
        }
    }
    println!("pages {n} post-identical {same} layout-score {same_score}/{scored}");
    Ok(())
}
