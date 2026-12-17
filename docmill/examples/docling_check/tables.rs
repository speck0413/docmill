//! tables: Docling's post-processed clusters (the recorded "post" stage, cells taken from
//! the page's text lines) through docmill's TableFormer port on the docling-parse page
//! and its scale-2 render, compared with Docling's recorded Table per cluster: otsl_seq,
//! num_rows/num_cols, every table cell (bbox exactly, spans, offsets, text, header flags)
//! and the cluster's children. Graph directory: $DOCMILL_TABLEFORMER_DIR.
//!
//! Each differing table is classified. A different tag sequence is a model near-tie when
//! the first differing tag was decided by a small logit margin (TableFormer's own top-2
//! gap at that step); with the same tags, cells that differ are reported with the
//! words involved, for manual classification.

use crate::RefPage;
use docmill::docling::geom::BBox;
use docmill::docling::parse::Doc;
use docmill::docling::table::TableModel;
use docmill::docling::types::{Cluster, Table, TableCell};
use serde_json::Value;
use std::path::Path;

/// A post-processed cluster from the compact "post" record, cells resolved by index.
fn cluster(v: &Value, lines: &[docmill::docling::geom::TextCell]) -> Cluster {
    let b: Vec<f64> = v["bbox"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    Cluster {
        id: v["id"].as_u64().unwrap() as usize,
        label: v["label"].as_str().unwrap().into(),
        bbox: BBox::tl(b[0], b[1], b[2], b[3]),
        confidence: v["conf"].as_f64().unwrap(),
        cells: v["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| lines.iter().find(|c| c.index as u64 == i.as_u64().unwrap()).expect("cell index").clone())
            .collect(),
        children: v["children"].as_array().unwrap().iter().map(|c| cluster(c, lines)).collect(),
    }
}

/// (description, only the box differs and by less than 0.01 pt)
fn cell_diff(m: &TableCell, r: &TableCell) -> Option<(String, bool)> {
    let bb = |c: &TableCell| c.bbox.map(|b| [b.l, b.t, b.r, b.b]);
    let key = |c: &TableCell| {
        (
            c.row_span,
            c.col_span,
            c.start_row_offset_idx,
            c.end_row_offset_idx,
            c.start_col_offset_idx,
            c.end_col_offset_idx,
            c.column_header,
            c.row_header,
            c.row_section,
            c.fillable,
        )
    };
    if bb(m) != bb(r) || key(m) != key(r) || m.text != r.text {
        let tiny = key(m) == key(r)
            && m.text == r.text
            && match (bb(m), bb(r)) {
                (Some(a), Some(b)) => a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.01),
                _ => false,
            };
        return Some((format!(
            "mine r{}c{} {:?} {:?} hdr {} | docling r{}c{} {:?} {:?} hdr {}",
            m.start_row_offset_idx,
            m.start_col_offset_idx,
            m.text,
            bb(m),
            m.column_header,
            r.start_row_offset_idx,
            r.start_col_offset_idx,
            r.text,
            bb(r),
            r.column_header
        ), tiny));
    }
    None
}

fn ids(c: &Cluster) -> Vec<usize> {
    let mut v = vec![c.id];
    for k in &c.children {
        v.extend(ids(k));
    }
    v
}

pub fn run(pdf: &Path, pages: &[RefPage]) -> anyhow::Result<()> {
    let model = TableModel::load(Path::new(&std::env::var("DOCMILL_TABLEFORMER_DIR")?), 4)?;
    let doc = Doc::open(pdf)?;
    let (mut n, mut same, mut near, mut boxf, mut other) = (0, 0, 0, 0, 0);
    let (mut cells_total, mut cells_same) = (0usize, 0usize);
    let mut secs = 0.0;
    for r in pages {
        let Some(tables) = r.json["tables"].as_object() else { continue };
        if tables.is_empty() {
            continue;
        }
        let page = doc.page(r.no - 1)?;
        let image2 = page.render(2.0)?;
        let post = r.json["post"].as_array().unwrap();
        let mut clusters: Vec<Cluster> = post.iter().map(|c| cluster(c, &page.lines)).collect();
        let mine = model.predict_detailed(&page, &image2, &mut clusters, r.no)?;
        for (id, want) in tables {
            n += 1;
            let want: Table = serde_json::from_value(want.clone())?;
            let id: usize = id.parse()?;
            let Some((got, det)) = mine.get(&id) else {
                println!("page {} table {id}: not predicted", r.no);
                other += 1;
                continue;
            };
            secs += det.seconds;
            let mut notes = Vec::new();
            if ids(&got.cluster) != ids(&want.cluster) {
                notes.push(format!("cluster tree {:?} vs {:?}", ids(&got.cluster), ids(&want.cluster)));
            }
            let mut tie = None;
            if got.otsl_seq != want.otsl_seq {
                let k = got.otsl_seq.iter().zip(&want.otsl_seq).take_while(|(a, b)| a == b).count();
                let margin = det.step_margins.get(k).copied().unwrap_or(f32::NAN);
                notes.push(format!(
                    "otsl differs at {k} ({} tags vs {}): mine {:?} docling {:?}, margin {margin:.4}",
                    got.otsl_seq.len(),
                    want.otsl_seq.len(),
                    got.otsl_seq.get(k),
                    want.otsl_seq.get(k)
                ));
                tie = Some(margin);
            }
            if (got.num_rows, got.num_cols) != (want.num_rows, want.num_cols) {
                notes.push(format!("size {}x{} vs {}x{}", got.num_rows, got.num_cols, want.num_rows, want.num_cols));
            }
            cells_total += want.table_cells.len();
            if got.table_cells.len() != want.table_cells.len() {
                notes.push(format!("{} cells vs {}", got.table_cells.len(), want.table_cells.len()));
            }
            let mut shown = 0;
            let mut all_tiny = got.table_cells.len() == want.table_cells.len();
            for (m, w) in got.table_cells.iter().zip(&want.table_cells) {
                match cell_diff(m, w) {
                    None => cells_same += 1,
                    Some((d, tiny)) => {
                        all_tiny &= tiny;
                        if shown < 4 {
                            notes.push(d);
                        }
                        shown += 1;
                    }
                }
            }
            if shown > 4 {
                notes.push(format!("... {shown} cells differ"));
            }
            let min_margin = det.step_margins.iter().copied().fold(f32::INFINITY, f32::min);
            let min_class = det.class_margins.iter().copied().fold(f32::INFINITY, f32::min);
            if notes.is_empty() {
                same += 1;
                continue;
            }
            let only_cells = notes.iter().all(|n| n.starts_with("mine ") || n.starts_with("..."));
            let kind = match tie {
                Some(m) if m < 0.01 => {
                    near += 1;
                    "model near-tie (tags)"
                }
                None if only_cells && all_tiny => {
                    boxf += 1;
                    "model float (network boxes, < 0.01 pt)"
                }
                _ => {
                    other += 1;
                    "UNCLASSIFIED"
                }
            };
            println!(
                "page {} table {id} [{kind}] ({:.2}s, min tag margin {min_margin:.4}, min class margin {min_class:.4}):",
                r.no, det.seconds
            );
            for note in notes {
                println!("  {note}");
            }
        }
    }
    println!(
        "tables {n} identical {same} near-tie {near} box-float {boxf} unclassified {other}; cells {cells_same}/{cells_total} identical; {:.2}s per table",
        secs / n.max(1) as f64
    );
    Ok(())
}
