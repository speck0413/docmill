//! The table structure stage: docling's TableStructureModel (TableFormer accurate,
//! do_cell_matching=True) over docling-ibm-models' TFPredictor and TableModel04_rs.
//!
//! The network runs in ONNX Runtime as three graphs made by
//! scripts/export-tableformer-onnx.py (encoder, one greedy decoder step, bbox head);
//! this module drives the autoregressive loop exactly as TableModel04_rs.predict does.
//! Everything else is ported with Python's arithmetic: the OpenCV resizes (cv), the
//! OTSL conversions (otsl), the cell matching and its post-processing (matching), and
//! the Docling side (word selection, text normalization, the degenerate-structure
//! guard and keep_table_text_as_child).
//!
//! Confidence: TableFormer gives every tag a logit vector and every cell a class logit
//! vector, but neither reaches Docling's output; Docling never sets the page
//! table_score (it stays NaN). `predict_detailed` keeps the per-step logit margins.

mod cv;
mod matching;
mod otsl;

use super::geom::{BBox, Rect, TextCell};
use super::types::{Cluster, Table, TableCell};
use matching::{Pdf, TfCell};
use ndarray::{Array2, Array4};
use ort::session::Session;
use ort::value::TensorRef;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

/// TableStructureModel.scale: the page image and the words are taken at scale 2.
const SCALE: f64 = 2.0;
/// TFPredictor.resize_img(height=1024) and the 448x448 network input.
const PAGE_HEIGHT: usize = 1024;
const SIZE: usize = 448;
const LAYERS: usize = 6;
const DIM: usize = 512;

pub struct TableModel {
    encoder: Mutex<Session>,
    decoder: Mutex<Session>,
    bbox: Mutex<Session>,
    tags: HashMap<String, i64>,
    names: HashMap<i64, String>,
    mean: [f64; 3],
    std: [f64; 3],
    max_steps: usize,
    /// docmill's raised and lowered run rule (`super::raised`) in cell text; off
    /// reproduces Docling.
    pub join_raised: bool,
}

/// What the network said about one table, for the check tool.
#[derive(Clone, Debug, Default)]
pub struct TableDetails {
    /// The tag ids from <start> on, as TableModel04_rs.predict returns `seq`.
    pub seq: Vec<i64>,
    /// Per decoding step, the gap between the two largest tag logits.
    pub step_margins: Vec<f32>,
    /// Per predicted box (after merging), the gap between the two largest class logits.
    pub class_margins: Vec<f32>,
    pub seconds: f64,
}

fn session(path: &Path, threads: usize) -> anyhow::Result<Mutex<Session>> {
    let s = Session::builder(&super::ort_environment()?)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_intra_threads(threads)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        // The decoder's inputs grow every step; without these the arena keeps the
        // peak of every shape it has seen (gigabytes over a long document).
        .with_memory_pattern(false)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .commit_from_file(path)
        .map_err(|e| anyhow::anyhow!("could not load the TableFormer graph {}: {e}", path.display()))?;
    Ok(Mutex::new(s))
}

/// Python's str.strip() leaves nothing.
fn py_blank(s: &str) -> bool {
    s.chars().all(|c| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// libspatialindex's closed-box intersection on ordered bounds (BoundingBoxSpatialIndex).
fn meets(a: &BBox, b: &BBox) -> bool {
    let o = |x: &BBox| [x.l.min(x.r), x.t.min(x.b), x.l.max(x.r), x.t.max(x.b)];
    let (a, b) = (o(a), o(b));
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// table_structure_model._uncovered
fn uncovered(cells: Vec<TextCell>, covers: &[TextCell]) -> Vec<TextCell> {
    if cells.is_empty() || covers.is_empty() {
        return cells;
    }
    let boxes: Vec<BBox> = covers.iter().map(|c| c.rect.to_bounding_box()).collect();
    cells.into_iter().filter(|c| !boxes.iter().any(|b| meets(&c.rect.to_bounding_box(), b))).collect()
}

/// table_structure_model._words_and_ocr_cells
fn words_and_ocr_cells(words: Vec<TextCell>, cluster_cells: &[TextCell]) -> Vec<TextCell> {
    let native_lines: Vec<TextCell> = cluster_cells.iter().filter(|c| !c.from_ocr).cloned().collect();
    let ocr_lines: Vec<TextCell> = cluster_cells.iter().filter(|c| c.from_ocr).cloned().collect();
    let non_empty: Vec<TextCell> = words.into_iter().filter(|w| !py_blank(&w.text)).collect();
    let native_words = uncovered(non_empty.iter().filter(|w| !w.from_ocr).cloned().collect(), &ocr_lines);
    let mut covers = native_words.clone();
    covers.extend(ocr_lines.iter().cloned());
    let mut native_cells = native_words;
    native_cells.extend(uncovered(native_lines, &covers));
    let ocr_words = uncovered(non_empty.into_iter().filter(|w| w.from_ocr).collect(), &native_cells);
    let mut out = native_cells;
    out.extend(ocr_words.iter().cloned());
    out.extend(uncovered(ocr_lines, &ocr_words));
    out
}

/// docling.utils.text_normalization.normalize_extracted_text
pub fn normalize_extracted_text(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut t = text.to_string();
    for (raw, clean) in [("⁄", "/"), ("’", "'"), ("‘", "'"), ("“", "\""), ("”", "\""), ("•", "·")] {
        t = t.replace(raw, clean);
    }
    // _LIGATURE_RE: a ligature, and for U+FB00..U+FB06 the space after it when a word
    // character follows.
    let lig = |c: char| -> Option<&'static str> {
        Some(match c {
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            'ﬅ' | 'ﬆ' => "st",
            'Ĳ' => "IJ",
            'ĳ' => "ij",
            '\u{f0a0}' => "",
            _ => return None,
        })
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(rep) = lig(c) {
            out.push_str(rep);
            let eat_space = ('\u{fb00}'..='\u{fb06}').contains(&c);
            if eat_space && i + 2 < chars.len() && chars[i + 1] == ' ' && word(chars[i + 2]) {
                i += 2;
                continue;
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    // normalize_arabic_presentation_forms: NFKC on runs of U+FB50..U+FDFF, U+FE70..U+FEFF.
    let arabic = |c: char| ('\u{fb50}'..='\u{fdff}').contains(&c) || ('\u{fe70}'..='\u{feff}').contains(&c);
    let chars: Vec<char> = out.chars().collect();
    let mut res = String::with_capacity(out.len());
    let mut i = 0;
    while i < chars.len() {
        if arabic(chars[i]) {
            let j = (i..chars.len()).find(|&j| !arabic(chars[j])).unwrap_or(chars.len());
            res.extend(chars[i..j].iter().collect::<String>().nfkc());
            i = j;
        } else {
            res.push(chars[i]);
            i += 1;
        }
    }
    res
}

/// base_table_model.degenerate_structure_reason is not None
fn degenerate(otsl: &[String], max_steps: usize) -> bool {
    if otsl.is_empty() {
        return false;
    }
    if !otsl.iter().any(|t| t == "nl") {
        return true;
    }
    otsl.len() + 2 >= max_steps && otsl.last().map(String::as_str) != Some("nl")
}

/// base_table_model.keep_table_text_as_child: the page cells inside the table that no
/// other cluster holds become one text child of the table cluster.
fn keep_table_text_as_child(clusters: &mut [Cluster], ti: usize, page_cells: &[TextCell]) {
    fn walk<'a>(c: &'a Cluster, out: &mut Vec<&'a Cluster>) {
        out.push(c);
        for ch in &c.children {
            walk(ch, out);
        }
    }
    let table = &clusters[ti];
    let mut all: Vec<&Cluster> = Vec::new();
    let mut is_table: Vec<bool> = Vec::new();
    for (i, c) in clusters.iter().enumerate() {
        let n = all.len();
        walk(c, &mut all);
        is_table.extend((n..all.len()).map(|k| i == ti && k == n));
    }
    for ch in &table.children {
        let n = all.len();
        walk(ch, &mut all);
        is_table.extend((n..all.len()).map(|_| false));
    }
    let held: HashSet<usize> = all
        .iter()
        .zip(&is_table)
        .filter(|(_, t)| !**t)
        .flat_map(|(c, _)| c.cells.iter().map(|x| x.index))
        .collect();
    let cells: Vec<TextCell> = page_cells
        .iter()
        .filter(|c| !py_blank(&c.text) && c.rect.to_bounding_box().intersection_over_self(&table.bbox) > 0.5)
        .filter(|c| !held.contains(&c.index))
        .cloned()
        .collect();
    if cells.is_empty() {
        return;
    }
    let id = all.iter().map(|c| c.id).chain([table.id]).max().unwrap() + 1;
    let child =
        Cluster { id, label: "text".into(), bbox: table.bbox, confidence: table.confidence, cells, children: Vec::new() };
    clusters[ti].children.push(child);
}

/// numpy slice bounds for `a[start:stop]` on an axis of length n.
fn py_slice(start: i64, stop: i64, n: usize) -> (usize, usize) {
    let n = n as i64;
    let f = |v: i64| if v < 0 { (v + n).max(0) } else { v.min(n) };
    let (s, e) = (f(start), f(stop));
    (s as usize, e.max(s) as usize)
}

/// One network run: the tag ids from <start> on, the boxes as x1 y1 x2 y2 in [0, 1] of
/// the table image, the argmax class per box, and the margins.
struct Output {
    seq: Vec<i64>,
    boxes: Vec<[f64; 4]>,
    classes: Vec<i64>,
    details: TableDetails,
}

impl TableModel {
    /// Loads encoder.onnx, decoder.onnx, bbox.onnx and tm_config.json from `dir`.
    pub fn load(dir: &Path, threads: usize) -> anyhow::Result<TableModel> {
        let cfg: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("tm_config.json"))?)?;
        let map = cfg["dataset_wordmap"]["word_map_tag"]
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("tm_config.json has no tag word map"))?;
        let tags: HashMap<String, i64> = map.iter().map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(-1))).collect();
        let names = tags.iter().map(|(k, v)| (*v, k.clone())).collect();
        let norm = &cfg["dataset"]["image_normalization"];
        let three = |v: &serde_json::Value| -> anyhow::Result<[f64; 3]> {
            let a: Vec<f64> = serde_json::from_value(v.clone())?;
            anyhow::ensure!(a.len() == 3, "tm_config.json: expected three normalization values");
            Ok([a[0], a[1], a[2]])
        };
        Ok(TableModel {
            encoder: session(&dir.join("encoder.onnx"), threads)?,
            decoder: session(&dir.join("decoder.onnx"), threads)?,
            bbox: session(&dir.join("bbox.onnx"), threads)?,
            tags,
            names,
            mean: three(&norm["mean"])?,
            std: three(&norm["std"])?,
            max_steps: cfg["predict"]["max_steps"].as_u64().unwrap_or(1024) as usize,
            join_raised: false,
        })
    }

    /// TableStructureModel.predict_tables for one page. `clusters` are the page's layout
    /// clusters after post-processing (page.predictions.layout.clusters); as in Docling,
    /// a table whose text is kept as a child gets that child added in place. `image2` is
    /// page.get_image(scale=2.0). Returns the Table per table cluster id.
    pub fn predict(
        &self,
        page: &super::parse::Page,
        image2: &image::RgbImage,
        clusters: &mut [Cluster],
        page_no: usize,
    ) -> anyhow::Result<BTreeMap<usize, Table>> {
        Ok(self.predict_detailed(page, image2, clusters, page_no)?.into_iter().map(|(k, (t, _))| (k, t)).collect())
    }

    /// predict, with the network's margins per table.
    pub fn predict_detailed(
        &self,
        page: &super::parse::Page,
        image2: &image::RgbImage,
        clusters: &mut [Cluster],
        page_no: usize,
    ) -> anyhow::Result<BTreeMap<usize, (Table, TableDetails)>> {
        let mut out = BTreeMap::new();
        let tables: Vec<usize> = (0..clusters.len())
            .filter(|&i| clusters[i].label == "table" || clusters[i].label == "document_index")
            .collect();
        if tables.is_empty() {
            return Ok(out);
        }
        // TFPredictor.resize_img(page_image, height=1024), INTER_AREA.
        let (w, h) = (image2.width() as usize, image2.height() as usize);
        let sf = PAGE_HEIGHT as f64 / h as f64;
        let dw = (w as f64 * sf) as usize;
        let resized = cv::resize_area_u8(image2.as_raw(), w, h, 3, dw, PAGE_HEIGHT)?;
        for ti in tables {
            let cl = &clusters[ti];
            let r = |v: f64| v.round_ties_even() * SCALE;
            let tbl_box = [r(cl.bbox.l), r(cl.bbox.t), r(cl.bbox.r), r(cl.bbox.b)];
            // parsed_page.get_cells_in_bbox(WORD, cluster bbox), ios > 0.8
            let words: Vec<TextCell> = page
                .words
                .iter()
                .filter(|wc| wc.rect.to_bounding_box().intersection_over_self(&cl.bbox) > 0.8)
                .cloned()
                .collect();
            let mut tcells = words_and_ocr_cells(words, &cl.cells);
            if tcells.is_empty() {
                tcells = cl.cells.clone();
            }
            let mut tokens: Vec<Pdf> = Vec::new();
            for c in &tcells {
                if !py_blank(&c.text) {
                    let b = Rect::from_bounding_box(&c.rect.to_bounding_box().scaled(SCALE)).to_bounding_box();
                    tokens.push(Pdf { id: tokens.len() as i64, text: c.text.clone(), bbox: [b.l, b.t, b.r, b.b] });
                }
            }
            let (id, label) = (cl.id, cl.label.clone());
            if tokens.is_empty() {
                keep_table_text_as_child(clusters, ti, &page.lines);
                let table = Table {
                    label,
                    id,
                    page_no,
                    cluster: clusters[ti].clone(),
                    text: None,
                    otsl_seq: Vec::new(),
                    num_rows: 0,
                    num_cols: 0,
                    table_cells: Vec::new(),
                };
                out.insert(id, (table, TableDetails::default()));
                continue;
            }
            let t0 = std::time::Instant::now();
            // multi_table_predict: the box in resized-image pixels, the crop, predict().
            let tb: [f64; 4] = tbl_box.map(|v| v * sf);
            let rnd = |v: f64| v.round_ties_even() as i64;
            let (y0, y1) = py_slice(rnd(tb[1]), rnd(tb[3]), PAGE_HEIGHT);
            let (x0, x1) = py_slice(rnd(tb[0]), rnd(tb[2]), dw);
            if y1 <= y0 || x1 <= x0 {
                anyhow::bail!("table {id} on page {page_no} crops to an empty image");
            }
            let input = self.prepare(&resized, dw, x0, x1, y0, y1);
            let net = self.network(input)?;
            let rs: Vec<String> = if net.seq.len() >= 2 {
                net.seq[1..net.seq.len() - 1].iter().map(|t| self.names[t].clone()).collect()
            } else {
                Vec::new()
            };
            let scaled_tb = tb.map(|v| v / sf);
            let mut cells: Vec<TfCell> = matching::predict_cells(&rs, net.boxes, net.classes, &scaled_tb, &tokens)?;
            let (num_cols, num_rows) = matching::compress_indexes(&mut cells);
            let mut table_cells: Vec<TableCell> = cells
                .into_iter()
                .map(|c| TableCell {
                    bbox: Some(BBox::tl(c.bbox[0], c.bbox[1], c.bbox[2], c.bbox[3]).scaled(1.0 / SCALE)),
                    row_span: c.row_span as usize,
                    col_span: c.col_span as usize,
                    start_row_offset_idx: c.start_row_offset_idx as usize,
                    end_row_offset_idx: c.end_row_offset_idx as usize,
                    start_col_offset_idx: c.start_col_offset_idx as usize,
                    end_col_offset_idx: c.end_col_offset_idx as usize,
                    text: normalize_extracted_text(&if self.join_raised {
                        // Token ids index `tokens`; boxes are at SCALE, the rule works in points.
                        let runs: Vec<(&str, BBox)> = c
                            .token_ids
                            .iter()
                            .zip(&c.tokens)
                            .map(|(&id, t)| {
                                let b = tokens[id as usize].bbox;
                                (t.as_str(), BBox::tl(b[0], b[1], b[2], b[3]).scaled(1.0 / SCALE))
                            })
                            .collect();
                        super::raised::join_text(&runs)
                    } else {
                        c.tokens.join(" ")
                    }),
                    column_header: c.column_header,
                    row_header: c.row_header,
                    row_section: c.row_section,
                    fillable: false,
                })
                .collect();
            let (mut num_rows, mut num_cols) = (num_rows as usize, num_cols as usize);
            if degenerate(&rs, self.max_steps) {
                (num_rows, num_cols, table_cells) = (0, 0, Vec::new());
                keep_table_text_as_child(clusters, ti, &page.lines);
            }
            let mut details = net.details;
            details.seq = net.seq;
            details.seconds = t0.elapsed().as_secs_f64();
            let table = Table {
                label,
                id,
                page_no,
                cluster: clusters[ti].clone(),
                text: None,
                otsl_seq: rs,
                num_rows,
                num_cols,
                table_cells,
            };
            out.insert(id, (table, details));
        }
        Ok(out)
    }

    /// TFPredictor._prepare_image on the crop [y0..y1, x0..x1] of the resized page:
    /// normalize in float64, resize to 448x448 (INTER_LINEAR), transpose to
    /// (channel, x, y), divide by 255 and cast to float32.
    fn prepare(&self, page: &[u8], pw: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> Array4<f32> {
        let (cw, ch) = (x1 - x0, y1 - y0);
        let mut norm = Vec::with_capacity(cw * ch * 3);
        let m: [f64; 3] = self.mean.map(|v| 255.0 * v);
        for y in y0..y1 {
            for x in x0..x1 {
                for c in 0..3 {
                    let v = page[(y * pw + x) * 3 + c] as f32 as f64;
                    norm.push((v - m[c]) / self.std[c]);
                }
            }
        }
        let img = cv::resize_linear_f64(&norm, cw, ch, 3, SIZE, SIZE);
        let mut t = Array4::<f32>::zeros((1, 3, SIZE, SIZE));
        for y in 0..SIZE {
            for x in 0..SIZE {
                for c in 0..3 {
                    t[[0, c, x, y]] = (img[(y * SIZE + x) * 3 + c] / 255.0) as f32;
                }
            }
        }
        t
    }

    /// TableModel04_rs.predict: greedy tag decoding with its tag corrections, the bbox
    /// head on the collected hidden states, and the merge of horizontally spanned boxes;
    /// then TFPredictor's box_cxcywh_to_xyxy (float32) and argmax of the classes.
    fn network(&self, input: Array4<f32>) -> anyhow::Result<Output> {
        let mut details = TableDetails::default();
        let (memory, feat) = {
            let mut enc = self.encoder.lock().unwrap();
            let o = enc.run(ort::inputs!["image" => TensorRef::from_array_view(&input)?])?;
            let memory = o["memory"].try_extract_array::<f32>()?.to_owned().into_dimensionality::<ndarray::Ix3>()?;
            let feat = o["bbox_feat"].try_extract_array::<f32>()?.to_owned().into_dimensionality::<ndarray::Ix3>()?;
            (memory, feat)
        };
        let t = |n: &str| self.tags[n];
        let mut decoded: Vec<i64> = vec![t("<start>")];
        let mut cache: Vec<f32> = Vec::new();
        let mut output_tags = 0usize;
        let mut tag_h: Vec<Vec<f32>> = Vec::new();
        let mut skip_next = true;
        let mut prev_ucel = false;
        // TableModel04_rs.predict never advances line_num.
        let line_num = 0;
        let mut first_lcel = true;
        let mut to_merge: HashMap<i64, i64> = HashMap::new();
        let mut cur_bbox: i64 = -1;
        let mut bbox_ind: i64 = 0;
        let cell_tags = ["fcel", "ecel", "ched", "rhed", "srow", "nl", "ucel"].map(t);
        let mut dec = self.decoder.lock().unwrap();
        while output_tags < self.max_steps {
            let len = decoded.len();
            let tags = Array2::from_shape_vec((len, 1), decoded.clone())?;
            let past = ndarray::ArrayView3::from_shape((len - 1, LAYERS, DIM), &cache)?;
            let o = dec.run(ort::inputs![
                "tags" => TensorRef::from_array_view(&tags)?,
                "memory" => TensorRef::from_array_view(&memory)?,
                "cache" => TensorRef::from_array_view(past)?
            ])?;
            let logits: Vec<f32> = o["logits"].try_extract_array::<f32>()?.iter().copied().collect();
            let step: Vec<f32> = o["step"].try_extract_array::<f32>()?.iter().copied().collect();
            drop(o);
            cache.extend_from_slice(&step);
            let hidden = step[(LAYERS - 1) * DIM..].to_vec();
            let (best, margin) = argmax(&logits);
            details.step_margins.push(margin);
            let mut new_tag = best as i64;
            if line_num == 0 && new_tag == t("xcel") {
                new_tag = t("lcel");
            }
            if prev_ucel && new_tag == t("lcel") {
                new_tag = t("fcel");
            }
            output_tags += 1;
            if new_tag == t("<end>") {
                decoded.push(new_tag);
                break;
            }
            if !skip_next && cell_tags.contains(&new_tag) {
                tag_h.push(hidden.clone());
                if !first_lcel {
                    to_merge.insert(cur_bbox, bbox_ind);
                }
                bbox_ind += 1;
            }
            if new_tag != t("lcel") {
                first_lcel = true;
            } else if first_lcel {
                tag_h.push(hidden);
                first_lcel = false;
                cur_bbox = bbox_ind;
                to_merge.insert(cur_bbox, -1);
                bbox_ind += 1;
            }
            skip_next = [t("nl"), t("ucel"), t("xcel")].contains(&new_tag);
            prev_ucel = new_tag == t("ucel");
            decoded.push(new_tag);
        }
        drop(dec);
        let mut out = Output { seq: decoded, boxes: Vec::new(), classes: Vec::new(), details };
        if tag_h.is_empty() {
            return Ok(out);
        }
        let n = tag_h.len();
        let th = Array2::from_shape_vec((n, DIM), tag_h.concat())?;
        let (cls, coords) = {
            let mut bb = self.bbox.lock().unwrap();
            let o = bb.run(ort::inputs![
                "bbox_feat" => TensorRef::from_array_view(&feat)?,
                "tag_h" => TensorRef::from_array_view(&th)?
            ])?;
            let cls: Vec<f32> = o["classes"].try_extract_array::<f32>()?.iter().copied().collect();
            let coords: Vec<f32> = o["boxes"].try_extract_array::<f32>()?.iter().copied().collect();
            (cls, coords)
        };
        let nc = cls.len() / n;
        // Python indexing: merge target -1 is the last box.
        let coord = |i: i64| -> [f32; 4] {
            let i = if i < 0 { (n as i64 + i) as usize } else { i as usize };
            [coords[i * 4], coords[i * 4 + 1], coords[i * 4 + 2], coords[i * 4 + 3]]
        };
        let mut skip: Vec<i64> = Vec::new();
        for i in 0..n as i64 {
            let b = if let Some(&j) = to_merge.get(&i) {
                skip.push(j);
                merge_boxes(coord(i), coord(j))
            } else if !skip.contains(&i) {
                coord(i)
            } else {
                continue;
            };
            let [xc, yc, w, h] = b;
            out.boxes.push([(xc - 0.5 * w) as f64, (yc - 0.5 * h) as f64, (xc + 0.5 * w) as f64, (yc + 0.5 * h) as f64]);
            let (k, margin) = argmax(&cls[i as usize * nc..(i as usize + 1) * nc]);
            out.details.class_margins.push(margin);
            out.classes.push(k as i64);
        }
        Ok(out)
    }
}

/// torch argmax (the first maximum) and the gap to the runner-up.
fn argmax(v: &[f32]) -> (usize, f32) {
    let mut best = 0;
    for (i, x) in v.iter().enumerate() {
        if *x > v[best] {
            best = i;
        }
    }
    let second = v.iter().enumerate().filter(|(i, _)| *i != best).map(|(_, x)| *x).fold(f32::NEG_INFINITY, f32::max);
    (best, v[best] - second)
}

/// TableModel04_rs.mergebboxes, in float32 (cx, cy, w, h).
fn merge_boxes(b1: [f32; 4], b2: [f32; 4]) -> [f32; 4] {
    let new_w = (b2[0] + b2[2] / 2.0) - (b1[0] - b1[2] / 2.0);
    let new_h = (b2[1] + b2[3] / 2.0) - (b1[1] - b1[3] / 2.0);
    let new_left = b1[0] - b1[2] / 2.0;
    let (a, b) = (b2[1] - b2[3] / 2.0, b1[1] - b1[3] / 2.0);
    let new_top = if b < a { b } else { a };
    [new_left + new_w / 2.0, new_top + new_h / 2.0, new_w, new_h]
}
