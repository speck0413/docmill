//! Fixed-shape, batch-one RT-DETRv2 inference. Feature maps are flattened
//! channels-last throughout, so 1x1 convolutions are ordinary matrix products.
use candle_core::{Device::Cpu, Result, Storage, Tensor as T};
// Enable runtime-dispatched AVX-512 kernels in Candle’s CPU backend.
use candle_nn::ops::{layer_norm, sigmoid, softmax_last_dim};
use gemm as _;
use std::collections::HashMap;

#[cfg(all(test, feature = "full"))]
#[test]
fn synthetic_reference() -> Result<()> {
    let m = Model::load()?;
    let mut x = vec![1f32; 640 * 640 * 3];
    for i in (50..560).step_by(20) {
        for j in (50..550).step_by(9) {
            for y in i..i + 8 {
                x[(y * 640 + j) * 3..(y * 640 + j + 6) * 3].fill(0.)
            }
        }
    }
    let t = std::time::Instant::now();
    let (scores, boxes) = m.forward(T::from_vec(x, (640 * 640, 3), &Cpu)?)?;
    let scores = scores.flatten_all()?.to_vec1::<f32>()?;
    let (k, s) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    let b = boxes.get(k / 17)?.to_vec1::<f32>()?;
    eprintln!("{:?} {} {s} {b:?}", t.elapsed(), k % 17);
    assert_eq!(k % 17, 9);
    assert!((s - 0.9812865).abs() < 0.001);
    for (v, w) in b
        .iter()
        .zip([0.46959034, 0.47124153, 0.78725564, 0.798_188_3])
    {
        assert!((v - w).abs() < 0.0002)
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Model(HashMap<String, T>);
fn values(x: &T) -> Result<Vec<f32>> {
    x.flatten_all()?.to_vec1()
}
fn pixels(x: &T, f: impl FnOnce(&[f32]) -> Vec<f32>) -> Result<Vec<f32>> {
    let (s, l) = x.storage_and_layout();
    let Storage::Cpu(s) = &*s else {
        candle_core::bail!("CPU only")
    };
    let (a, b) = l.contiguous_offsets().unwrap();
    Ok(f(&s.as_slice::<f32>()?[a..b]))
}
// Materialize at most roughly 8 MiB of im2col data per worker.
// Each strip borrows the same padded input, including its halo. Output
// rows remain contiguous so the following layer needs no permutation.
pub(super) fn convolution(x: &T, stride: usize, linear: impl Fn(&T) -> Result<T>) -> Result<T> {
    let (n, c) = x.dims2()?;
    let w = n.isqrt();
    let out = w / stride;
    let padded = pixels(x, |src| {
        let mut padded = vec![0.; (w + 2) * (w + 2) * c];
        for (y, row) in src.chunks_exact(w * c).enumerate() {
            let i = ((y + 1) * (w + 2) + 1) * c;
            padded[i..i + w * c].copy_from_slice(row);
        }
        padded
    })?;
    let step = (2_097_152 / (out * 9 * c)).max(1);
    let mut strips = vec![];
    for start in (0..out).step_by(step) {
        let end = out.min(start + step);
        let mut data = Vec::with_capacity((end - start) * out * 9 * c);
        for y in start..end {
            for col in 0..out {
                for k in 0..3 {
                    let i = ((y * stride + k) * (w + 2) + col * stride) * c;
                    data.extend_from_slice(&padded[i..i + 3 * c]);
                }
            }
        }
        let strip = linear(&T::from_vec(data, ((end - start) * out, 9 * c), &Cpu)?)?;
        if start == 0 && end == out {
            return Ok(strip);
        }
        strips.push(strip);
    }
    T::cat(&strips, 0)
}
pub(super) fn pool(x: &T, max: bool) -> Result<T> {
    let (n, c) = x.dims2()?;
    let w = n.isqrt();
    let v = pixels(x, |s| {
        let mut v = vec![0f32; n * c / 4];
        for (i, row) in v.chunks_exact_mut(c).enumerate() {
            let y = i / (w / 2) * 2;
            let x = i % (w / 2) * 2;
            for a in y.saturating_sub(max as usize)..y + 2 {
                for b in x.saturating_sub(max as usize)..x + 2 {
                    let start = (a * w + b) * c;
                    for (r, p) in row.iter_mut().zip(&s[start..start + c]) {
                        *r = if max { r.max(*p) } else { *r + p * 0.25 }
                    }
                }
            }
        }
        v
    })?;
    T::from_vec(v, (n / 4, c), &Cpu)
}
#[cfg(feature = "full")]
const EMBEDDED: Option<&[u8]> = Some(include_bytes!(env!("HERON_WEIGHTS")));
#[cfg(not(feature = "full"))]
const EMBEDDED: Option<&[u8]> = None;

static MODEL: crate::models::Cache<crate::models::Source, Model> = crate::models::Cache::new();

/// The layout model, or why there is none.
pub(super) fn model() -> std::result::Result<std::sync::Arc<Model>, String> {
    let source = crate::models::source(crate::models::Role::Layout, "layout")?;
    MODEL.get(source, |s| {
        Model::from_bytes(&s.read("layout", EMBEDDED)?).map_err(|e| format!("layout model: {e}"))
    })
}

impl Model {
    #[cfg(test)]
    pub(super) fn load() -> Result<Self> {
        Ok(std::sync::Arc::unwrap_or_clone(
            model().map_err(candle_core::Error::msg)?,
        ))
    }
    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let raw = candle_core::safetensors::load_buffer(bytes, &Cpu)?;
        let mut weights = HashMap::new();
        for (key, w) in &raw {
            let Some(path) = key.strip_prefix("model.") else {
                continue;
            };
            if w.rank() != 4 {
                weights.insert(path.to_string(), w.clone());
                continue;
            }
            // Fold frozen batch norms into the filters once at load time.
            let (p, norm) = if let Some(p) = path.strip_suffix(".convolution.weight") {
                (p, "normalization")
            } else if let Some(p) = path.strip_suffix(".conv.weight") {
                (p, "norm")
            } else {
                (path.strip_suffix(".0.weight").unwrap(), "1")
            };
            let bn = |k: &str| &raw[&format!("model.{p}.{norm}.{k}")];
            let scale = (bn("weight") / (bn("running_var") + 1e-5)?.sqrt()?)?;
            let bias = (bn("bias") - (bn("running_mean") * &scale)?)?;
            let w = w
                .broadcast_mul(&scale.reshape(((), 1, 1, 1))?)?
                .permute((0, 2, 3, 1))?
                .contiguous()?
                .flatten_from(1)?;
            weights.insert(format!("{p}.weight"), w);
            weights.insert(format!("{p}.bias"), bias);
        }
        Ok(Self(weights))
    }
    fn w(&self, p: &str, k: &str) -> &T {
        &self.0[&format!("{p}.{k}")]
    }
    fn linear(&self, x: &T, p: &str) -> Result<T> {
        x.matmul(&self.w(p, "weight").t()?)?
            .broadcast_add(self.w(p, "bias"))
    }
    fn norm(&self, x: &T, p: &str) -> Result<T> {
        layer_norm(x, self.w(p, "weight"), self.w(p, "bias"), 1e-5)
    }
    fn conv(&self, x: &T, p: &str, stride: usize) -> Result<T> {
        if self.w(p, "weight").dim(1)? == x.dim(1)? {
            self.linear(x, p)
        } else {
            convolution(x, stride, |t| self.linear(t, p))
        }
    }
    fn backbone(&self, mut x: T) -> Result<Vec<T>> {
        for i in 0..3 {
            x = self
                .conv(
                    &x,
                    &format!("backbone.model.embedder.embedder.{i}"),
                    if i == 0 { 2 } else { 1 },
                )?
                .relu()?
        }
        x = pool(&x, true)?;
        let mut features = vec![];
        for (i, depth) in [3, 4, 6, 3].into_iter().enumerate() {
            for j in 0..depth {
                let p = format!("backbone.model.encoder.stages.{i}.layers.{j}");
                let down = i != 0 && j == 0;
                let skip = if down {
                    self.linear(&pool(&x, false)?, &format!("{p}.shortcut.1"))?
                } else if j == 0 {
                    self.linear(&x, &format!("{p}.shortcut"))?
                } else {
                    x.clone()
                };
                x = self.linear(&x, &format!("{p}.layer.0"))?.relu()?;
                x = self
                    .conv(&x, &format!("{p}.layer.1"), if down { 2 } else { 1 })?
                    .relu()?;
                x = (self.linear(&x, &format!("{p}.layer.2"))? + skip)?.relu()?;
            }
            if i > 0 {
                features.push(self.linear(&x, &format!("encoder_input_proj.{}", i - 1))?)
            }
        }
        Ok(features)
    }
    fn csp(&self, a: T, b: &T, p: &str) -> Result<T> {
        let x = T::cat(&[&a, b], 1)?;
        let mut h = self.linear(&x, &format!("{p}.conv1"))?.silu()?;
        for i in 0..3 {
            let q = format!("{p}.bottlenecks.{i}");
            h = (self.conv(&h, &format!("{q}.conv1"), 1)?
                + self.linear(&h, &format!("{q}.conv2"))?)?
            .silu()?;
        }
        h + self.linear(&x, &format!("{p}.conv2"))?.silu()?
    }
    fn self_attention(&self, x: &T, pos: &T, p: &str) -> Result<T> {
        let qk = (x + pos)?;
        let n = x.dim(0)?;
        let proj = |t: &T, k| {
            self.linear(t, &format!("{p}.self_attn.{k}_proj"))?
                .reshape((n, 8, 32))?
                .transpose(0, 1)?
                .contiguous()
        };
        let logits = (proj(&qk, "q")?.matmul(&proj(&qk, "k")?.t()?)? / 32f64.sqrt())?;
        let h = softmax_last_dim(&logits)?
            .matmul(&proj(x, "v")?)?
            .transpose(0, 1)?
            .contiguous()?
            .reshape((n, 256))?;
        self.norm(
            &(x + self.linear(&h, &format!("{p}.self_attn.out_proj"))?)?,
            &format!("{p}.self_attn_layer_norm"),
        )
    }
    fn feed_forward(&self, x: &T, p: &str, encoder: bool) -> Result<T> {
        let h = self.linear(x, &format!("{p}.fc1"))?;
        let h = if encoder { h.gelu_erf()? } else { h.relu()? };
        self.norm(
            &(x + self.linear(&h, &format!("{p}.fc2"))?)?,
            &format!("{p}.final_layer_norm"),
        )
    }
    fn encode(&self, mut f: Vec<T>) -> Result<T> {
        let side = f[2].dim(0)?.isqrt();
        let pos = (0..side * side * 256)
            .map(|i| {
                let index = if i % 256 < 128 {
                    i / 256 / side
                } else {
                    i / 256 % side
                };
                let a = index as f64 / 10000f64.powf((i % 64) as f64 / 64.);
                (if i % 128 < 64 { a.sin() } else { a.cos() }) as f32
            })
            .collect();
        let p = "encoder.encoder.0.layers.0";
        f[2] = self.feed_forward(
            &self.self_attention(&f[2], &T::from_vec(pos, (side * side, 256), &Cpu)?, p)?,
            p,
            true,
        )?;
        for i in 0..2 {
            let w = side << i;
            let h = self
                .linear(&f[2 - i], &format!("encoder.lateral_convs.{i}"))?
                .silu()?;
            let up = h
                .reshape((w, 1, w, 1, 256))?
                .broadcast_as((w, 2, w, 2, 256))?
                .contiguous()?
                .reshape((w * w * 4, 256))?;
            f[2 - i] = h;
            f[1 - i] = self.csp(up, &f[1 - i], &format!("encoder.fpn_blocks.{i}"))?;
        }
        for i in 0..2 {
            let h = self
                .conv(&f[i], &format!("encoder.downsample_convs.{i}"), 2)?
                .silu()?;
            f[i + 1] = self.csp(h, &f[i + 1], &format!("encoder.pan_blocks.{i}"))?;
        }
        for (i, h) in f.iter_mut().enumerate() {
            *h = self.linear(h, &format!("decoder_input_proj.{i}"))?
        }
        T::cat(&f, 0)
    }
    fn head(&self, x: &T, p: &str, layers: usize) -> Result<T> {
        let mut h = x.clone();
        for i in 0..layers {
            h = self.linear(&h, &format!("{p}.layers.{i}"))?;
            if i + 1 < layers {
                h = h.relu()?
            }
        }
        Ok(h)
    }
    fn deform(&self, x: &T, pos: &T, source: &T, boxes: &T, p: &str) -> Result<T> {
        let q = (x + pos)?;
        let proj = |a: &T, k| self.linear(a, &format!("{p}.encoder_attn.{k}"));
        let v = proj(source, "value_proj")?;
        let weights = values(&softmax_last_dim(
            &proj(&q, "attention_weights")?.reshape((300, 8, 12))?,
        )?)?;
        let offsets = values(&proj(&q, "sampling_offsets")?)?;
        let boxes = values(boxes)?;
        // Four samples per level and head. grid_sample with zero padding
        // and align_corners=false places pixel centres at half-integers.
        let side = (source.dim(0)? / 21).isqrt() * 4;
        let data = pixels(&v, |src| {
            let mut out = vec![0.; 300 * 256];
            for (i, dst) in out.as_chunks_mut::<32>().0.iter_mut().enumerate() {
                let b = &boxes[i / 8 * 4..];
                for j in 0..12 {
                    let k = i * 12 + j;
                    let w = (side as i32) >> (j / 4);
                    let base = [0, side * side, side * side * 5 / 4][j / 4];
                    let coord =
                        |a: usize| (b[a] + offsets[2 * k + a] * b[a + 2] * 0.125) * w as f32 - 0.5;
                    let (x, y) = (coord(0), coord(1));
                    let (l, t) = (x.floor() as i32, y.floor() as i32);
                    for row in [t, t + 1] {
                        for col in [l, l + 1] {
                            if (0..w).contains(&row) && (0..w).contains(&col) {
                                let a = weights[k]
                                    * (1. - (y - row as f32).abs())
                                    * (1. - (x - col as f32).abs());
                                let start = (base + (row * w + col) as usize) * 256 + i % 8 * 32;
                                for (d, s) in dst.iter_mut().zip(&src[start..start + 32]) {
                                    *d += a * s
                                }
                            }
                        }
                    }
                }
            }
            out
        })?;
        let h = proj(&T::from_vec(data, (300, 256), &Cpu)?, "output_proj")?;
        self.norm(&(x + h)?, &format!("{p}.encoder_attn_layer_norm"))
    }
    fn forward(&self, x: T) -> Result<(T, T)> {
        let source = self.encode(self.backbone(x)?)?;
        let mut anchors = vec![];
        let mut mask = vec![];
        let n = source.dim(0)?;
        let side = (n / 21).isqrt();
        for w in [side * 4, side * 2, side] {
            for i in 0..w * w {
                let at = |k| (k as f32 + 0.5) / w as f32;
                let b = [at(i % w), at(i / w), 4. / w as f32, 4. / w as f32];
                let valid = b.iter().all(|&v| v > 0.01 && v < 0.99);
                mask.push(if valid { 1f32 } else { 0. });
                anchors.extend(b.map(|v| if valid { logit(v) } else { f32::MAX }));
            }
        }
        let mem = source.broadcast_mul(&T::from_vec(mask, (n, 1), &Cpu)?)?;
        let mem = self.norm(&self.linear(&mem, "enc_output.0")?, "enc_output.1")?;
        let scores = values(&self.linear(&mem, "enc_score_head")?.max(1)?)?;
        let mut ids: Vec<u32> = (0..n as u32).collect();
        ids.select_nth_unstable_by(300, |&i, &j| {
            scores[j as usize].total_cmp(&scores[i as usize])
        });
        ids.truncate(300);
        let ids = T::from_vec(ids, 300, &Cpu)?;
        let mut h = mem.index_select(&ids, 0)?;
        let a = T::from_vec(anchors, (n, 4), &Cpu)?.index_select(&ids, 0)?;
        let mut boxes = sigmoid(&(self.head(&h, "enc_bbox_head", 3)? + a)?)?;
        for i in 0..6 {
            let p = format!("decoder.layers.{i}");
            let pos = self.head(&boxes, "decoder.query_pos_head", 2)?;
            h = self.self_attention(&h, &pos, &p)?;
            h = self.deform(&h, &pos, &source, &boxes, &p)?;
            h = self.feed_forward(&h, &p, false)?;
            let inv = T::from_vec(
                values(&boxes)?.into_iter().map(logit).collect(),
                (300, 4),
                &Cpu,
            )?;
            boxes = sigmoid(&(self.head(&h, &format!("decoder.bbox_embed.{i}"), 3)? + inv)?)?;
        }
        Ok((sigmoid(&self.linear(&h, "decoder.class_embed.5")?)?, boxes))
    }
}
fn logit(x: f32) -> f32 {
    (x.max(1e-5) / (1. - x).max(1e-5)).ln()
}

#[derive(Clone, Debug)]
pub(super) struct Region {
    pub label: usize,
    pub score: f32,
    pub rect: [f32; 4],
}
impl Model {
    fn predict(&self, img: image::RgbImage, width: f32, height: f32) -> Result<Vec<Region>> {
        self.predict_size(img, width, height, 448)
    }
    fn predict_size(
        &self,
        img: image::RgbImage,
        width: f32,
        height: f32,
        size: u32,
    ) -> Result<Vec<Region>> {
        let img = image::imageops::resize(&img, size, size, image::imageops::FilterType::Triangle);
        let x = img
            .into_raw()
            .into_iter()
            .map(|v| v as f32 / 255.)
            .collect();
        let (scores, b) = self.forward(T::from_vec(x, ((size * size) as usize, 3), &Cpu)?)?;
        let boxes = values(&b)?;
        let mut regions = vec![];
        for (i, score) in values(&scores)?.into_iter().enumerate() {
            let label = i % 17;
            if score < super::post::LABELS[label].threshold() {
                continue;
            }
            let a = &boxes[i / 17 * 4..];
            let x = |s: f32| (a[0] + s * a[2]).clamp(0., 1.) * width;
            let y = |s: f32| (a[1] + s * a[3]).clamp(0., 1.) * height;
            regions.push(Region {
                label,
                score,
                rect: [x(-0.5), y(-0.5), x(0.5), y(0.5)],
            })
        }
        regions.sort_by(|a, b| b.score.total_cmp(&a.score));
        regions.truncate(300);
        Ok(regions)
    }
}
pub(super) fn infer(
    pdf: &super::RenderPdf,
    cs: &mut [super::Canvas],
    options: &crate::Options,
) -> anyhow::Result<()> {
    use rayon::prelude::*;
    let model = model().map_err(|e| anyhow::anyhow!("{e}"))?;
    // Share the page budget across simultaneous attachment conversions.
    static POOL: std::sync::OnceLock<std::result::Result<rayon::ThreadPool, String>> =
        std::sync::OnceLock::new();
    let pool = POOL
        .get_or_init(|| {
            let limit = std::env::var("DOCMILL_PAGES")
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(12)
                .clamp(1, 12);
            let threads = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(limit);
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    pool.install(|| {
        cs.par_iter_mut().try_for_each(|c| -> anyhow::Result<()> {
            options.check_cancelled()?;
            let n = c.page.number.unwrap();
            let img = super::raster(pdf, n, 1.)?;
            c.detected = model.predict(img, c.page.width, c.page.height)?;
            super::layout::prepare(c, pdf);
            Ok(())
        })
    })
}

/// Set DOCMILL_CORPUS to a local copy of the paired reference corpus.
/// The third page has two pinouts and two tables in the reference export.
#[cfg(test)]
#[test]
fn pinout_regions() -> anyhow::Result<()> {
    let Some(root) = std::env::var_os("DOCMILL_CORPUS") else {
        return Ok(());
    };
    let path = std::path::PathBuf::from(root).join("docs/ti/ads1115/vA/ads1115.pdf");
    if !path.is_file() {
        return Ok(());
    }
    let data = std::fs::read(path)?;
    let img = super::render_page(&data, 3, 1.)?;
    let width = img.width() as f32;
    let height = img.height() as f32;
    let regions = Model::load()?.predict_size(img, width, height, 640)?;
    let pictures: Vec<_> = regions
        .iter()
        .filter(|r| r.label == 6 && r.rect[3] - r.rect[1] >= 50.)
        .collect();
    assert_eq!(pictures.len(), 2);
    assert_eq!(
        regions
            .iter()
            .filter(|r| r.label == 8 && r.score > 0.9)
            .count(),
        2
    );
    for expected in [[97., 267., 255., 429.], [337., 285., 520., 418.]] {
        assert!(
            pictures
                .iter()
                .any(|p| p.score > 0.9
                    && p.rect.iter().zip(expected).all(|(v, w)| (v - w).abs() < 3.))
        );
    }
    Ok(())
}
