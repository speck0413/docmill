//! doc: page assembly and the DoclingDocument. Each chunk folder under REF_DIR is
//! one Docling run over a page range. Its recorded post-processed clusters
//! (`post`, cell indices into the native page's line cells) and table predictions
//! (`tables`) go through docmill's page assembly, reading order and document
//! construction; the page elements are compared with `assembled` and the
//! document with the chunk's doc.json.
//!
//! Ignored by construction: the PNG bytes of picture images (`image.uri`); the
//! decoded pixels are compared instead, with mimetype, dpi and size as usual.

use crate::RefPage;
use base64::Engine;
use docmill::docling::assemble::assemble_page;
use docmill::docling::document::{Json, binary_hash, build_from_elements};
use docmill::docling::geom::BBox;
use docmill::docling::parse::{Doc, Page};
use docmill::docling::types::{Cluster, PageScores, PageState, Table};
use std::collections::BTreeMap;
use std::path::Path;

fn cluster(v: &serde_json::Value, page: &Page) -> Cluster {
    let b: Vec<f64> = v["bbox"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    Cluster {
        id: v["id"].as_u64().unwrap() as usize,
        label: v["label"].as_str().unwrap().to_string(),
        bbox: BBox::tl(b[0], b[1], b[2], b[3]),
        confidence: v["conf"].as_f64().unwrap(),
        cells: v["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let i = i.as_u64().unwrap() as usize;
                page.lines.iter().find(|c| c.index == i).expect("cell index").clone()
            })
            .collect(),
        children: v["children"].as_array().unwrap().iter().map(|c| cluster(c, page)).collect(),
    }
}

/// Differences between two ordered JSON trees: (path, ours, theirs), the first `max`.
fn diff(path: &str, a: &Json, b: &Json, out: &mut Vec<String>, count: &mut usize, max: usize) {
    let note = |m: String, count: &mut usize, out: &mut Vec<String>| {
        *count += 1;
        if out.len() < max {
            out.push(m);
        }
    };
    match (a, b) {
        (Json::Obj(x), Json::Obj(y)) => {
            let kx: Vec<&String> = x.iter().map(|p| &p.0).collect();
            let ky: Vec<&String> = y.iter().map(|p| &p.0).collect();
            if kx != ky {
                note(format!("{path}: keys {kx:?} vs {ky:?}"), count, out);
            }
            for (k, v) in x {
                if let Some((_, w)) = y.iter().find(|p| &p.0 == k) {
                    if k == "uri" && path.ends_with(".image") {
                        if let Some(m) = png_diff(v, w) {
                            note(format!("{path}.uri: {m}"), count, out);
                        }
                        continue;
                    }
                    diff(&format!("{path}.{k}"), v, w, out, count, max);
                }
            }
        }
        (Json::Arr(x), Json::Arr(y)) => {
            if x.len() != y.len() {
                note(format!("{path}: length {} vs {}", x.len(), y.len()), count, out);
            }
            for (k, (v, w)) in x.iter().zip(y).enumerate() {
                diff(&format!("{path}[{k}]"), v, w, out, count, max);
            }
        }
        (Json::Float(x), Json::Float(y)) if x.to_bits() == y.to_bits() => {}
        _ if a == b => {}
        _ => {
            let show = |j: &Json| {
                let s = serde_json::to_string(j).unwrap();
                if s.len() > 160 { format!("{}...", &s[..s.floor_char_boundary(160)]) } else { s }
            };
            note(format!("{path}: {} vs {}", show(a), show(b)), count, out);
        }
    }
}

fn decode_png(j: &Json) -> Option<image::RgbImage> {
    let Json::Str(s) = j else { return None };
    let b64 = s.strip_prefix("data:image/png;base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    Some(image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.to_rgb8())
}

fn png_diff(a: &Json, b: &Json) -> Option<String> {
    match (decode_png(a), decode_png(b)) {
        (Some(x), Some(y)) if x.dimensions() == y.dimensions() && x.as_raw() == y.as_raw() => None,
        (Some(x), Some(y)) => {
            let n = x.as_raw().iter().zip(y.as_raw()).filter(|(p, q)| p != q).count();
            Some(format!("pixels differ: {:?} vs {:?}, {n} bytes", x.dimensions(), y.dimensions()))
        }
        _ => Some("undecodable PNG".into()),
    }
}

pub fn run(pdf: &Path, refdir: &Path, pages: &[RefPage]) -> anyhow::Result<()> {
    let doc = Doc::open(pdf)?;
    let bytes = std::fs::read(pdf)?;
    let hash = binary_hash(&bytes);
    let file_name = pdf.file_name().unwrap().to_string_lossy().into_owned();
    let mut chunks: Vec<_> = std::fs::read_dir(refdir)?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("doc.json").is_file()).collect();
    chunks.sort();
    let (mut asm_pages, mut asm_same, mut docs_same) = (0, 0, 0);
    for chunk in &chunks {
        let refs: Vec<&RefPage> = pages.iter().filter(|r| &r.chunk == chunk).collect();
        let mut states = Vec::new();
        let mut elements = Vec::new();
        let mut chunk_asm_same = 0;
        for r in &refs {
            let page = doc.page(r.no - 1)?;
            let size = &r.json["pre"]["size"];
            if size[0].as_f64() != Some(page.width) || size[1].as_f64() != Some(page.height) {
                println!("page {}: size {}x{} vs {size}", r.no, page.width, page.height);
            }
            let clusters: Vec<Cluster> = r.json["post"].as_array().unwrap().iter().map(|c| cluster(c, &page)).collect();
            let mut tables = BTreeMap::new();
            if let Some(t) = r.json["tables"].as_object() {
                for (k, v) in t {
                    tables.insert(k.parse::<usize>()?, serde_json::from_value::<Table>(v.clone())?);
                }
            }
            let image2 = Some(page.render(2.0)?);
            let state = PageState {
                page_no: r.no,
                width: page.width,
                height: page.height,
                page,
                image2,
                clusters,
                tables,
                scores: PageScores::default(),
            };
            let els = assemble_page(&state);
            let want = r.json["assembled"].as_array().unwrap();
            let mut same = els.len() == want.len();
            for (e, w) in els.iter().zip(want) {
                let ok = w["label"].as_str() == Some(&e.label)
                    && w["id"].as_u64() == Some(e.id as u64)
                    && w["text"].as_str() == e.text()
                    && w["type"].as_str() == Some(e.type_name());
                if !ok {
                    if same {
                        println!("page {} element {}: {:?} {:?} vs {w}", r.no, e.id, e.label, e.text());
                    }
                    same = false;
                }
            }
            if els.len() != want.len() {
                println!("page {}: {} elements vs {}", r.no, els.len(), want.len());
            }
            asm_pages += 1;
            asm_same += same as usize;
            chunk_asm_same += same as usize;
            elements.extend(els);
            states.push(state);
        }
        let ours = build_from_elements(&states, elements, &file_name, hash, &[]).to_json();
        let theirs: Json = serde_json::from_slice(&std::fs::read(chunk.join("doc.json"))?)?;
        let mut out = Vec::new();
        let mut count = 0;
        diff("", &ours, &theirs, &mut out, &mut count, 12);
        let name = chunk.file_name().unwrap().to_string_lossy();
        println!(
            "chunk {name}: pages {} assembled-identical {} doc {}",
            refs.len(),
            chunk_asm_same,
            if count == 0 { "IDENTICAL".to_string() } else { format!("{count} differences") }
        );
        for m in &out {
            println!("  {m}");
        }
        docs_same += (count == 0) as usize;
    }
    println!("chunks {} doc-identical {}; pages {} assembled-identical {}", chunks.len(), docs_same, asm_pages, asm_same);
    Ok(())
}
