//! The layout stage: docling-layout-heron (RT-DETRv2) in ONNX Runtime, with
//! transformers' RTDetrImageProcessor preprocessing and post_process_object_detection,
//! and docling's LayoutObjectDetectionModel._predictions_to_clusters.

use super::geom::BBox;
use super::types::Cluster;
use ndarray::Array4;
use ort::session::Session;
use ort::value::TensorRef;
use std::path::Path;
use std::sync::Mutex;

/// The model's id2label (config.json of docling-project/docling-layout-heron).
pub const LABELS: [&str; 17] = [
    "caption",
    "footnote",
    "formula",
    "list_item",
    "page_footer",
    "page_header",
    "picture",
    "section_header",
    "table",
    "text",
    "title",
    "document_index",
    "code",
    "checkbox_selected",
    "checkbox_unselected",
    "form",
    "key_value_region",
];

/// TransformersObjectDetectionEngineOptions.score_threshold, compared in float32.
pub const SCORE_THRESHOLD: f32 = 0.3;
const SIZE: usize = 640;

pub struct LayoutModel {
    session: Mutex<Session>,
}

impl LayoutModel {
    pub fn load(path: &Path, threads: usize) -> anyhow::Result<LayoutModel> {
        let session = Session::builder(&super::ort_environment()?)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_intra_threads(threads)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .commit_from_file(path)
            .map_err(|e| anyhow::anyhow!("could not load the layout model {}: {e}", path.display()))?;
        Ok(LayoutModel { session: Mutex::new(session) })
    }

    /// Raw clusters for one page image rendered at scale 1 (page.get_image(scale=1.0)).
    pub fn predict(&self, image: &image::RgbImage, page_width: f64, page_height: f64) -> anyhow::Result<Vec<Cluster>> {
        let input = preprocess(image);
        let mut session = self.session.lock().unwrap();
        let outputs = session.run(ort::inputs!["pixel_values" => TensorRef::from_array_view(&input)?])?;
        let logits = outputs["logits"].try_extract_array::<f32>()?;
        let boxes = outputs["pred_boxes"].try_extract_array::<f32>()?;
        let (queries, classes) = (logits.shape()[1], logits.shape()[2]);
        let logits: Vec<f32> = logits.iter().copied().collect();
        let boxes: Vec<f32> = boxes.iter().copied().collect();
        Ok(to_clusters(&logits, &boxes, queries, classes, image.width(), image.height(), page_width, page_height))
    }
}

/// RTDetrImageProcessor: torchvision resize to 640x640 (bilinear, antialias, on uint8),
/// then rescale by 1/255 in float32 (do_normalize is false).
pub fn preprocess(image: &image::RgbImage) -> Array4<f32> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut planes: Vec<Vec<u8>> = (0..3).map(|c| image.pixels().map(|p| p.0[c]).collect()).collect();
    // Horizontal pass first, then vertical, each only when that side changes.
    if w != SIZE {
        planes = planes.iter().map(|p| resample(p, h, w, SIZE, true)).collect();
    }
    if h != SIZE {
        planes = planes.iter().map(|p| resample(p, h, SIZE, SIZE, false)).collect();
    }
    let scale = 0.00392156862745098f64 as f32;
    let mut out = Array4::<f32>::zeros((1, 3, SIZE, SIZE));
    for (c, plane) in planes.iter().enumerate() {
        for y in 0..SIZE {
            for x in 0..SIZE {
                out[[0, c, y, x]] = plane[y * SIZE + x] as f32 * scale;
            }
        }
    }
    out
}

/// torch's uint8 antialiased bilinear resampling along one axis (the AVX int16 path of
/// _upsample_bilinear2d_aa, as in Pillow-SIMD): double weights, normalized, converted to
/// int16 with the largest precision that keeps them below 2^15, rounded accumulation.
/// Checked bit-exact against torchvision on rendered pages.
fn resample(src: &[u8], h: usize, w: usize, out: usize, horizontal: bool) -> Vec<u8> {
    let insize = if horizontal { w } else { h };
    let scale = insize as f64 / out as f64;
    let support = if scale >= 1.0 { (2.0 * 0.5) * scale } else { 2.0 * 0.5 };
    let invscale = if scale >= 1.0 { 1.0 / scale } else { 1.0 };
    let mut rows: Vec<(usize, Vec<f64>)> = Vec::with_capacity(out);
    let mut wmax = 0.0f64;
    for i in 0..out {
        let center = scale * (i as f64 + 0.5);
        let xmin = ((center - support + 0.5) as i64).max(0) as usize;
        let xsize = (((center + support + 0.5) as i64).min(insize as i64) - xmin as i64).max(0) as usize;
        let mut ws = Vec::with_capacity(xsize);
        let mut total = 0.0;
        for j in 0..xsize {
            let x = ((j + xmin) as f64 - center + 0.5) * invscale;
            let x = if x < 0.0 { -x } else { x };
            let w = if x < 1.0 { 1.0 - x } else { 0.0 };
            ws.push(w);
            total += w;
        }
        if total != 0.0 {
            for w in &mut ws {
                *w /= total;
            }
        }
        for &w in &ws {
            if w > wmax {
                wmax = w;
            }
        }
        rows.push((xmin, ws));
    }
    let mut prec = 0u32;
    while prec < 22 {
        let next = (0.5 + wmax * (1i64 << (prec + 1)) as f64) as i64;
        if next >= 1 << 15 {
            break;
        }
        prec += 1;
    }
    let f = (1i64 << prec) as f64;
    let iw: Vec<(usize, Vec<i64>)> = rows
        .into_iter()
        .map(|(xmin, ws)| (xmin, ws.iter().map(|&w| (w * f + if w < 0.0 { -0.5 } else { 0.5 }) as i64).collect()))
        .collect();
    let round = 1i64 << (prec - 1);
    if horizontal {
        let mut dst = vec![0u8; h * out];
        for y in 0..h {
            let row = &src[y * w..(y + 1) * w];
            for (i, (xmin, ws)) in iw.iter().enumerate() {
                let mut acc = round;
                for (j, &wt) in ws.iter().enumerate() {
                    acc += row[xmin + j] as i64 * wt;
                }
                dst[y * out + i] = (acc >> prec).clamp(0, 255) as u8;
            }
        }
        dst
    } else {
        let mut dst = vec![0u8; out * w];
        for (i, (ymin, ws)) in iw.iter().enumerate() {
            for x in 0..w {
                let mut acc = round;
                for (j, &wt) in ws.iter().enumerate() {
                    acc += src[(ymin + j) * w + x] as i64 * wt;
                }
                dst[i * w + x] = (acc >> prec).clamp(0, 255) as u8;
            }
        }
        dst
    }
}

/// post_process_object_detection (use_focal_loss): sigmoid scores, top-k over all
/// query x class scores (k = number of queries), corners scaled to the image in
/// float32, kept when score > threshold; then _predictions_to_clusters scales to the
/// page and clamps to it.
#[allow(clippy::too_many_arguments)]
pub fn to_clusters(
    logits: &[f32],
    boxes: &[f32],
    queries: usize,
    classes: usize,
    img_w: u32,
    img_h: u32,
    page_width: f64,
    page_height: f64,
) -> Vec<Cluster> {
    let scores: Vec<f32> = logits.iter().map(|&x| 1.0 / (1.0 + (-x).exp())).collect();
    let mut order: Vec<usize> = (0..scores.len()).collect();
    // torch.topk(sorted=True): descending score; ties keep the lower index first.
    order.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap().then(a.cmp(&b)));
    order.truncate(queries);
    let (sx, sy) = (page_width / img_w as f64, page_height / img_h as f64);
    let (fw, fh) = (img_w as f32, img_h as f32);
    let mut clusters = Vec::new();
    for idx in order {
        let score = scores[idx];
        if score <= SCORE_THRESHOLD {
            continue;
        }
        let (q, label) = (idx / classes, idx % classes);
        let b = &boxes[q * 4..q * 4 + 4];
        let (cx, cy, w, h) = (b[0], b[1], b[2], b[3]);
        let corners = [(cx - 0.5 * w) * fw, (cy - 0.5 * h) * fh, (cx + 0.5 * w) * fw, (cy + 0.5 * h) * fh];
        let clamp = |v: f32, s: f64, max: f64| (v as f64 * s).max(0.0).min(max);
        clusters.push(Cluster {
            id: clusters.len(),
            label: LABELS[label].to_string(),
            bbox: BBox::tl(
                clamp(corners[0], sx, page_width),
                clamp(corners[1], sy, page_height),
                clamp(corners[2], sx, page_width),
                clamp(corners[3], sy, page_height),
            ),
            confidence: score as f64,
            cells: Vec::new(),
            children: Vec::new(),
        });
    }
    clusters
}
