//! TableFormer 04_rs. The two checkpoints share the same tensor names
//! and vocabulary but use different numbers of transformer layers.
use super::heron::{convolution, pool};
use candle_core::{Device::Cpu, Result, Tensor as T};
use candle_nn::ops::{layer_norm, sigmoid, softmax_last_dim};
use std::collections::HashMap;

#[cfg(feature = "full")]
#[test]
fn synthetic_table() -> anyhow::Result<()> {
    let image =
        image::load_from_memory(include_bytes!("../../tests/fixtures/limits.png"))?.into_rgb8();
    let model = Model::load()?;
    let t = std::time::Instant::now();
    let feat = model.features(&image)?;
    let (tags, boxes, classes) = model.predict(&feat)?;
    eprintln!("{:?} {tags:?} {:?} {:?}", t.elapsed(), boxes[0], classes[0]);
    assert_eq!(tags, [10, 10, 10, 9, 5, 5, 5, 9, 5, 5, 5, 9, 5, 5, 5, 9]);
    let (x, b, c) = if env!("TF_VARIANT") == "fast" {
        (
            0.5955797,
            [0.109642, 0.1225746, 0.1860726, 0.0870326],
            -15.555982,
        )
    } else {
        (
            1.829901,
            [0.1091357, 0.122395, 0.1750941, 0.0871454],
            -17.755043,
        )
    };
    assert!((feat.get(0)?.get(0)?.to_scalar::<f32>()? - x).abs() < 0.0001);
    for (v, w) in boxes[0].iter().zip(b) {
        assert!((v - w).abs() < 0.0001)
    }
    assert!((classes[0][0] - c).abs() < 0.001);
    Ok(())
}

#[test]
fn rectangular_span() {
    let s = structure(&[10, 6, 10, 9, 5, 6, 4, 9, 7, 8, 5, 9]).unwrap();
    assert_eq!(s, [vec![0, 0, 1], vec![2, 2, 3], vec![2, 2, 4]]);
    assert!(structure(&[7, 5, 9]).is_none());
    assert!(structure(&[5, 6, 9, 7, 5, 9]).is_none());
}

type Heads = (Vec<[f32; 4]>, Vec<[f32; 3]>);
type Prediction = (Vec<usize>, Vec<[f32; 4]>, Vec<[f32; 3]>);
/// The weights and the number of encoder and decoder layers (fast: 4 and
/// 2, accurate: 6 and 6), read from the checkpoint.
#[derive(Clone)]
struct Model(HashMap<String, T>, usize, usize);
const TAG: &str = "_tag_transformer";
const BOX: &str = "_bbox_decoder";

#[cfg(feature = "full")]
const EMBEDDED: Option<&[u8]> = Some(include_bytes!(env!("TF_WEIGHTS")));
#[cfg(not(feature = "full"))]
const EMBEDDED: Option<&[u8]> = None;

static MODEL: crate::models::Cache<crate::models::Source, Model> = crate::models::Cache::new();

fn model() -> std::result::Result<std::sync::Arc<Model>, String> {
    let source = crate::models::source(crate::models::Role::Table, "table")?;
    MODEL.get(source, |s| {
        Model::from_bytes(&s.read("table", EMBEDDED)?).map_err(|e| format!("table model: {e}"))
    })
}

#[test]
fn layer_counts_come_from_the_checkpoint() {
    let z = || T::zeros(1, candle_core::DType::F32, &Cpu).unwrap();
    let mut p = HashMap::new();
    for i in 0..4 {
        p.insert(format!("{TAG}._encoder.layers.{i}.linear1.weight"), z());
    }
    p.insert(format!("{TAG}._decoder.layers.1.norm1.bias"), z());
    assert_eq!(layers(&p, &format!("{TAG}._encoder.layers.")), 4);
    assert_eq!(layers(&p, &format!("{TAG}._decoder.layers.")), 2);
    assert_eq!(layers(&p, "absent."), 0);
}

/// The highest layer number under `prefix` plus one.
fn layers(params: &HashMap<String, T>, prefix: &str) -> usize {
    params
        .keys()
        .filter_map(|k| {
            k.strip_prefix(prefix)?
                .split('.')
                .next()?
                .parse::<usize>()
                .ok()
        })
        .max()
        .map_or(0, |n| n + 1)
}

impl Model {
    #[cfg(all(test, feature = "full"))]
    fn load() -> Result<Self> {
        Ok(std::sync::Arc::unwrap_or_clone(
            model().map_err(candle_core::Error::msg)?,
        ))
    }
    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let raw = candle_core::safetensors::load_buffer(bytes, &Cpu)?;
        let mut params = HashMap::new();
        for (name, w) in &raw {
            if w.rank() != 4 {
                if name.ends_with("in_proj_weight") || name.ends_with("in_proj_bias") {
                    let (p, k) = name.rsplit_once('_').unwrap();
                    for (i, key) in ["q", "k", "v"].iter().enumerate() {
                        params.insert(format!("{p}.{key}.{k}"), w.narrow(0, i * 512, 512)?);
                    }
                } else {
                    params.insert(name.clone(), w.clone());
                }
                continue;
            }
            let p = name.strip_suffix(".weight").unwrap();
            let bn = if p.ends_with(".0") {
                format!("{}1", &p[..p.len() - 1])
            } else {
                p.replace(".conv", ".bn")
            };
            let param = |k: &str| &raw[&format!("{bn}.{k}")];
            let scale = (param("weight") / (param("running_var") + 1e-5)?.sqrt()?)?;
            let b = (param("bias") - (param("running_mean") * &scale)?)?;
            let w = w
                .broadcast_mul(&scale.reshape(((), 1, 1, 1))?)?
                .permute((0, 2, 3, 1))?
                .contiguous()?
                .flatten_from(1)?;
            params.insert(name.clone(), w);
            params.insert(format!("{p}.bias"), b);
        }
        let enc = layers(&params, &format!("{TAG}._encoder.layers."));
        let dec = layers(&params, &format!("{TAG}._decoder.layers."));
        if enc == 0 || dec == 0 {
            return Err(candle_core::Error::msg("not a TableFormer checkpoint"));
        }
        Ok(Self(params, enc, dec))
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
    fn block(&self, mut x: T, p: &str, stride: usize) -> Result<T> {
        for i in 0..2 {
            let q = format!("{p}.{i}");
            let step = if i == 0 { stride } else { 1 };
            let skip = if self.0.contains_key(&format!("{q}.downsample.0.weight")) {
                let s = if step == 2 {
                    let side = x.dim(0)?.isqrt();
                    let ids = (0..side / 2)
                        .flat_map(|r| (0..side / 2).map(move |c| ((r * side + c) * 2) as u32))
                        .collect();
                    x.index_select(&T::from_vec(ids, side * side / 4, &Cpu)?, 0)?
                } else {
                    x.clone()
                };
                self.linear(&s, &format!("{q}.downsample.0"))?
            } else {
                x.clone()
            };
            let h = convolution(&x, step, |t| self.linear(t, &format!("{q}.conv1")))?.relu()?;
            x = (convolution(&h, 1, |t| self.linear(t, &format!("{q}.conv2")))? + skip)?.relu()?;
        }
        Ok(x)
    }
    fn features(&self, img: &image::RgbImage) -> Result<T> {
        let img = image::imageops::resize(img, 448, 448, image::imageops::FilterType::Triangle);
        // tf_predictor transposes HWC to CWH, not CHW.
        let mut padded = vec![0.; 454 * 454 * 3];
        for (x, y, p) in img.enumerate_pixels() {
            let i = ((x as usize + 3) * 454 + y as usize + 3) * 3;
            for c in 0..3 {
                padded[i + c] = (p[c] as f32 / 255. - [0.9424785, 0.9425467, 0.9429261][c])
                    / [0.17910956, 0.17940404, 0.17931663][c];
            }
        }
        let mut data = Vec::with_capacity(224 * 224 * 147);
        for y in 0..224 {
            for x in 0..224 {
                for k in 0..7 {
                    let i = ((2 * y + k) * 454 + 2 * x) * 3;
                    data.extend_from_slice(&padded[i..i + 21]);
                }
            }
        }
        let h = self
            .linear(
                &T::from_vec(data, (224 * 224, 147), &Cpu)?,
                "_encoder._resnet.0",
            )?
            .relu()?;
        let mut h = pool(&h, true)?;
        for i in 4..=6 {
            h = self.block(
                h,
                &format!("_encoder._resnet.{i}"),
                if i == 4 { 1 } else { 2 },
            )?;
        }
        Ok(h)
    }
    fn heads(&self, x: &T, p: &str, kind: &str) -> Result<T> {
        self.linear(x, &format!("{p}.in_proj.{kind}"))?
            .reshape(((), 8, 64))?
            .transpose(0, 1)?
            .contiguous()
    }
    fn kv(&self, x: &T, p: &str) -> Result<(T, T)> {
        Ok((self.heads(x, p, "k")?, self.heads(x, p, "v")?))
    }
    fn attention(&self, x: &T, p: &str, (k, v): &(T, T)) -> Result<T> {
        let q = self.heads(x, p, "q")?;
        let a = softmax_last_dim(&(q.matmul(&k.t()?)? / 8.)?)?;
        let h = a
            .matmul(v)?
            .transpose(0, 1)?
            .contiguous()?
            .reshape(((), 512))?;
        x + self.linear(&h, &format!("{p}.out_proj"))?
    }
    fn ff(&self, x: &T, p: &str, n: usize) -> Result<T> {
        let h = self.linear(x, &format!("{p}.linear1"))?.relu()?;
        self.norm(
            &(x + self.linear(&h, &format!("{p}.linear2"))?)?,
            &format!("{p}.norm{n}"),
        )
    }
    fn predict(&self, feat: &T) -> Result<Prediction> {
        let (enc, dec) = (self.1, self.2);
        let mut mem = self.block(feat.clone(), &format!("{TAG}._input_filter"), 1)?;
        for i in 0..enc {
            let p = format!("{TAG}._encoder.layers.{i}");
            let q = format!("{p}.self_attn");
            let h = self.attention(&mem, &q, &self.kv(&mem, &q)?)?;
            mem = self.ff(&self.norm(&h, &format!("{p}.norm1"))?, &p, 2)?;
        }
        let mut layers = vec![];
        for i in 0..dec {
            let p = format!("{TAG}._decoder.layers.{i}");
            let cross = self.kv(&mem, &format!("{p}.multihead_attn"))?;
            layers.push((p, cross, None::<(T, T)>));
        }
        let mut tags = vec![];
        let mut states = vec![];
        let mut last = 2;
        let mut ended = false;
        for step in 0..1024 {
            let mut h = (self.w(TAG, "_embedding.weight").narrow(0, last, 1)?
                + self.w(TAG, "_positional_encoding.pe").get(step)?)?;
            for (p, cross, cache) in &mut layers {
                let q = format!("{p}.self_attn");
                let (k, v) = self.kv(&h, &q)?;
                let kv = if let Some((a, b)) = cache.take() {
                    (T::cat(&[a, k], 1)?, T::cat(&[b, v], 1)?)
                } else {
                    (k, v)
                };
                h = self.norm(&self.attention(&h, &q, &kv)?, &format!("{p}.norm1"))?;
                *cache = Some(kv);
                h = self.norm(
                    &self.attention(&h, &format!("{p}.multihead_attn"), cross)?,
                    &format!("{p}.norm2"),
                )?;
                h = self.ff(&h, p, 3)?;
            }
            let mut tag = self
                .linear(&h, &format!("{TAG}._fc"))?
                .argmax(1)?
                .get(0)?
                .to_scalar::<u32>()? as usize;
            if tag == 3 {
                ended = true;
                break;
            }
            if tag == 8 && !tags.contains(&9) {
                tag = 6
            }
            if last == 7 && tag == 6 {
                tag = 5
            }
            tags.push(tag);
            states.push(h);
            last = tag;
        }
        if !ended || tags.is_empty() {
            candle_core::bail!("incomplete OTSL")
        }
        // Hidden state at the following token locates a cell. Horizontal
        // continuations contribute a second box at the far edge.
        let mut ranges = vec![];
        let mut selected = vec![];
        for (i, t) in tags.iter().enumerate() {
            if !matches!(t, 4 | 5 | 10..=12) {
                continue;
            }
            let start = selected.len();
            let mut end = i + 1;
            while tags.get(end) == Some(&6) {
                end += 1
            }
            if end >= states.len() {
                candle_core::bail!("missing row terminator")
            }
            selected.push(&states[i + 1]);
            if end != i + 1 {
                selected.push(&states[end]);
            }
            ranges.push((start, selected.len() - 1));
        }
        if selected.is_empty() {
            candle_core::bail!("empty table")
        }
        let (boxes, classes) = self.boxes(feat, &T::cat(&selected, 0)?)?;
        let mut out = vec![];
        let mut labels = vec![];
        for (a, b) in ranges {
            let [x, y, w, h] = boxes[a];
            let [u, v, r, s] = boxes[b];
            let width = u + r / 2. - x + w / 2.;
            let height = v + s / 2. - y + h / 2.;
            out.push([
                x - w / 2. + width / 2.,
                (y - h / 2.).min(v - s / 2.) + height / 2.,
                width,
                height,
            ]);
            labels.push(classes[a]);
        }
        Ok((tags, out, labels))
    }
    fn boxes(&self, feat: &T, states: &T) -> Result<Heads> {
        let mem = self.block(feat.clone(), &format!("{BOX}._input_filter"), 1)?;
        let lin = |x: &T, k: &str| self.linear(x, &format!("{BOX}._{k}"));
        let h = lin(&mem.mean_keepdim(0)?, "init_h")?;
        let a = lin(&mem, "attention._encoder_att")?
            .broadcast_add(&lin(&h, "attention._language_att")?)?;
        let b = lin(states, "attention._tag_decoder_att")?;
        let mut scores = vec![];
        for i in 0..b.dim(0)? {
            let x = a.broadcast_add(&b.get(i)?)?.relu()?;
            scores.push(lin(&x, "attention._full_att")?.reshape((1, 784))?);
        }
        let weights = softmax_last_dim(&T::cat(&scores, 0)?)?;
        let feat = weights
            .matmul(&mem)?
            .broadcast_mul(&(sigmoid(&lin(&h, "f_beta")?)? * h)?)?;
        let classes = lin(&feat, "class_embed")?;
        let mut x = feat;
        for i in 0..3 {
            x = lin(&x, &format!("bbox_embed.layers.{i}"))?;
            if i < 2 {
                x = x.relu()?
            }
        }
        Ok((
            sigmoid(&x)?
                .flatten_all()?
                .to_vec1::<f32>()?
                .as_chunks::<4>()
                .0
                .to_vec(),
            classes
                .flatten_all()?
                .to_vec1::<f32>()?
                .as_chunks::<3>()
                .0
                .to_vec(),
        ))
    }
}

// OTSL continuations reference the same cell as their left/upper
// neighbor. Reject ragged rows and non-rectangular spans.
fn structure(tags: &[usize]) -> Option<Vec<Vec<usize>>> {
    let mut rows: Vec<Vec<usize>> = vec![];
    let mut count = 0;
    for line in tags.strip_suffix(&[9])?.split(|t| *t == 9) {
        let mut row = vec![];
        for (j, t) in line.iter().enumerate() {
            let id = match t {
                4 | 5 | 10..=12 => {
                    count += 1;
                    count - 1
                }
                6 => *row.last()?,
                7 | 8 => {
                    let a = *rows.last()?.get(j)?;
                    if (*t == 8) != (row.last() == Some(&a)) {
                        return None;
                    }
                    a
                }
                _ => return None,
            };
            row.push(id);
        }
        if row.is_empty() || rows.last().is_some_and(|r| r.len() != row.len()) {
            return None;
        }
        rows.push(row);
    }
    let mut spans = vec![(usize::MAX, 0, usize::MAX, 0, 0); count];
    for (i, r) in rows.iter().enumerate() {
        for (j, id) in r.iter().enumerate() {
            let a = &mut spans[*id];
            a.0 = a.0.min(i);
            a.1 = i;
            a.2 = a.2.min(j);
            a.3 = a.3.max(j);
            a.4 += 1;
        }
    }
    (!rows.is_empty()
        && spans
            .iter()
            .all(|&(t, b, l, r, n)| (b + 1 - t) * (r + 1 - l) == n))
    .then_some(rows)
}

pub(super) struct Cells {
    pub ids: Vec<Vec<usize>>,
    pub boxes: Vec<[f32; 4]>,
}
pub(super) fn recognize(img: &image::RgbImage, scale: f32, rect: [f32; 4]) -> Option<Cells> {
    let [x, y, u, v] = rect.map(|s| (s * scale).round() as u32);
    let w = u.min(img.width()).checked_sub(x)?;
    let h = v.min(img.height()).checked_sub(y)?;
    if w < 8 || h < 8 {
        return None;
    }
    let crop = image::imageops::crop_imm(img, x, y, w, h).to_image();
    let m = model().ok()?;
    let (tags, boxes, _) = m.predict(&m.features(&crop).ok()?).ok()?;
    let ids = structure(&tags)?;
    if ids.len() < 2 || !(2..=64).contains(&ids[0].len()) {
        return None;
    }
    let px = |a: f32| (x as f32 + a * w as f32) / scale;
    let py = |a: f32| (y as f32 + a * h as f32) / scale;
    let boxes = boxes
        .into_iter()
        .map(|[a, b, c, d]| {
            [
                px(a - c / 2.),
                py(b - d / 2.),
                px(a + c / 2.),
                py(b + d / 2.),
            ]
        })
        .collect();
    Some(Cells { ids, boxes })
}
