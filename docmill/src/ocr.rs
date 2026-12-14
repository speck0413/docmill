//! Optical character recognition for pages and pictures without a text
//! layer: PP-OCR text detection (differentiable binarization) and line
//! recognition (CTC), run on the pure-Rust rten engine. The full build
//! embeds the models. Other builds load them at run time from
//! `$DOCMILL_MODELS/ppocr/` when present and otherwise skip OCR.
use image::GrayImage;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::sync::OnceLock;

/// When to recognize text in rendered pages and pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OcrMode {
    /// Pages without a usable text layer, and pictures large enough to
    /// hold text. A good text layer is never replaced.
    #[default]
    Auto,
    /// Never run OCR.
    Off,
    /// Replace the text layer of every page with recognized text.
    Force,
}

impl std::str::FromStr for OcrMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "off" => Ok(Self::Off),
            "force" => Ok(Self::Force),
            _ => Err(format!("unknown OCR mode {s}: use auto, off or force")),
        }
    }
}

/// One recognized text box in pixel coordinates: left, top, right, bottom.
#[derive(Debug, Clone)]
pub(crate) struct Word {
    pub text: String,
    pub rect: [f32; 4],
    /// Height of the box, for the type size.
    pub line: f32,
}

#[cfg(not(feature = "full"))]
const DETECTION: &str = "PP-OCRv6_det_small.onnx";
#[cfg(not(feature = "full"))]
const RECOGNITION: &str = "PP-OCRv6_rec_small.onnx";

/// The recognition model stores its alphabet, one symbol per line, in the
/// ONNX metadata entry `character` (ModelProto field 14).
fn alphabet(onnx: &[u8]) -> Option<Vec<String>> {
    fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*i)?;
            *i += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    // Yield (field, payload) for length-delimited fields; skip the rest.
    fn fields(b: &[u8]) -> Vec<(u64, &[u8])> {
        let mut out = vec![];
        let mut i = 0;
        while i < b.len() {
            let Some(key) = varint(b, &mut i) else { break };
            match key & 7 {
                0 => {
                    if varint(b, &mut i).is_none() {
                        break;
                    }
                }
                1 => i += 8,
                5 => i += 4,
                2 => {
                    let Some(n) = varint(b, &mut i) else { break };
                    let Some(end) = i.checked_add(n as usize).filter(|&e| e <= b.len()) else {
                        break;
                    };
                    out.push((key >> 3, &b[i..end]));
                    i = end
                }
                _ => break,
            }
        }
        out
    }
    fields(onnx)
        .into_iter()
        .filter(|(f, _)| *f == 14)
        .find_map(|(_, entry)| {
            let kv = fields(entry);
            let key = kv.iter().find(|(f, _)| *f == 1)?.1;
            let value = kv.iter().find(|(f, _)| *f == 2)?.1;
            (key == b"character").then(|| {
                String::from_utf8_lossy(value)
                    .lines()
                    .map(String::from)
                    .collect()
            })
        })
}

fn engine_from(det: Vec<u8>, rec: Vec<u8>) -> Result<Engine, String> {
    let keys = alphabet(&rec).ok_or("OCR recognition model has no alphabet")?;
    Ok(Engine {
        det: Model::load(det).map_err(|e| format!("OCR detection model: {e}"))?,
        rec: Model::load(rec).map_err(|e| format!("OCR recognition model: {e}"))?,
        keys,
    })
}

#[cfg(feature = "full")]
fn load() -> Result<Engine, String> {
    engine_from(
        include_bytes!(env!("OCR_DETECTION_WEIGHTS")).to_vec(),
        include_bytes!(env!("OCR_RECOGNITION_WEIGHTS")).to_vec(),
    )
}

#[cfg(not(feature = "full"))]
fn load() -> Result<Engine, String> {
    let dir = std::env::var_os("DOCMILL_MODELS")
        .map(|d| std::path::PathBuf::from(d).join("ppocr"))
        .ok_or("no OCR models (set DOCMILL_MODELS or use the full build)")?;
    let read = |name: &str| {
        let path = dir.join(name);
        std::fs::read(&path).map_err(|e| format!("OCR model {}: {e}", path.display()))
    };
    engine_from(read(DETECTION)?, read(RECOGNITION)?)
}

static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();

fn engine() -> Result<&'static Engine, &'static str> {
    ENGINE.get_or_init(load).as_ref().map_err(String::as_str)
}

/// Why OCR cannot run, if it cannot.
pub(crate) fn unavailable() -> Option<&'static str> {
    engine().err()
}

/// Recognize the text boxes of a greyscale image, top to bottom.
pub(crate) fn words(img: &GrayImage) -> anyhow::Result<Vec<Word>> {
    engine().map_err(|e| anyhow::anyhow!("{e}"))?.words(img)
}

struct Engine {
    det: Model,
    rec: Model,
    keys: Vec<String>,
}

const LIMIT_MIN: f32 = 736.;
const LIMIT_MAX: f32 = 2000.;
const THRESH: f32 = 0.3;
const BOX_THRESH: f32 = 0.5;
const UNCLIP: f32 = 1.6;
const REC_H: u32 = 48;

fn det_size(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w as f32, h as f32);
    let mut r = 1f32;
    if w.max(h) > LIMIT_MAX {
        r = LIMIT_MAX / w.max(h);
    }
    let (w2, h2) = (w * r, h * r);
    let mut r2 = 1f32;
    if w2.min(h2) < LIMIT_MIN {
        r2 = LIMIT_MIN / w2.min(h2);
    }
    let round = |v: f32| (((v * r2) / 32.).round() * 32.).max(32.) as u32;
    (round(w2), round(h2))
}

fn tensor(img: &GrayImage) -> NdTensor<f32, 4> {
    let (w, h) = img.dimensions();
    let mut t = NdTensor::zeros([1, 3, h as usize, w as usize]);
    for (x, y, p) in img.enumerate_pixels() {
        let v = p.0[0] as f32 / 127.5 - 1.;
        for c in 0..3 {
            t[[0, c, y as usize, x as usize]] = v;
        }
    }
    t
}

impl Engine {
    /// Axis-aligned text boxes in image pixels with their scores.
    fn detect(&self, img: &GrayImage) -> anyhow::Result<Vec<[f32; 4]>> {
        let (w, h) = img.dimensions();
        let (dw, dh) = det_size(w, h);
        let small = image::imageops::resize(img, dw, dh, image::imageops::FilterType::Triangle);
        let out: Tensor<f32> = self
            .det
            .run_one(tensor(&small).view().into(), None)?
            .try_into()?;
        let shape = out.shape().to_vec();
        let (mh, mw) = (shape[2], shape[3]);
        let prob = out.to_vec();
        // Binarize and dilate by a 2x2 kernel.
        let mut mask = vec![false; mh * mw];
        for y in 0..mh {
            for x in 0..mw {
                let on = |yy: usize, xx: usize| prob[yy * mw + xx] > THRESH;
                mask[y * mw + x] = on(y, x)
                    || x > 0 && on(y, x - 1)
                    || y > 0 && on(y - 1, x)
                    || x > 0 && y > 0 && on(y - 1, x - 1);
            }
        }
        // Connected components, 4-neighbourhood.
        let mut label = vec![0u32; mh * mw];
        let mut boxes = vec![];
        let mut stack = vec![];
        let mut next = 0;
        for start in 0..mh * mw {
            if !mask[start] || label[start] != 0 {
                continue;
            }
            next += 1;
            label[start] = next;
            stack.push(start);
            let (mut l, mut t, mut r, mut b) = (usize::MAX, usize::MAX, 0, 0);
            let (mut sum, mut n) = (0f32, 0usize);
            while let Some(i) = stack.pop() {
                let (y, x) = (i / mw, i % mw);
                l = l.min(x);
                r = r.max(x);
                t = t.min(y);
                b = b.max(y);
                sum += prob[i];
                n += 1;
                let mut push = |j: usize| {
                    if mask[j] && label[j] == 0 {
                        label[j] = next;
                        stack.push(j)
                    }
                };
                if x > 0 {
                    push(i - 1)
                }
                if x + 1 < mw {
                    push(i + 1)
                }
                if y > 0 {
                    push(i - mw)
                }
                if y + 1 < mh {
                    push(i + mw)
                }
            }
            let (bw, bh) = ((r - l + 1) as f32, (b - t + 1) as f32);
            if bw.min(bh) < 3. || sum / (n as f32) < BOX_THRESH {
                continue;
            }
            let d = bw * bh * UNCLIP / (2. * (bw + bh));
            let (sx, sy) = (w as f32 / mw as f32, h as f32 / mh as f32);
            let rect = [
                ((l as f32 - d) * sx).max(0.),
                ((t as f32 - d) * sy).max(0.),
                ((r as f32 + 1. + d) * sx).min(w as f32),
                ((b as f32 + 1. + d) * sy).min(h as f32),
            ];
            if rect[2] - rect[0] > 3. && rect[3] - rect[1] > 3. {
                boxes.push(rect)
            }
        }
        Ok(boxes)
    }

    fn recognize(&self, img: &GrayImage, boxes: &[[f32; 4]]) -> anyhow::Result<Vec<(String, f32)>> {
        let mut out = vec![(String::new(), 0.); boxes.len()];
        let mut order = (0..boxes.len()).collect::<Vec<_>>();
        let ratio = |b: &[f32; 4]| (b[2] - b[0]) / (b[3] - b[1]).max(1.);
        order.sort_by(|&a, &b| ratio(&boxes[a]).total_cmp(&ratio(&boxes[b])));
        for chunk in order.chunks(6) {
            let max_ratio = chunk
                .iter()
                .map(|&i| ratio(&boxes[i]))
                .fold(320. / 48., f32::max);
            let width = (REC_H as f32 * max_ratio).ceil() as usize;
            let mut t = NdTensor::<f32, 4>::zeros([chunk.len(), 3, REC_H as usize, width]);
            for (k, &i) in chunk.iter().enumerate() {
                let [l, tt, r, b] = boxes[i];
                let crop = image::imageops::crop_imm(
                    img,
                    l as u32,
                    tt as u32,
                    ((r - l) as u32).max(1),
                    ((b - tt) as u32).max(1),
                )
                .to_image();
                let rw = ((REC_H as f32 * ratio(&boxes[i])).ceil() as u32).clamp(1, width as u32);
                let small = image::imageops::resize(
                    &crop,
                    rw,
                    REC_H,
                    image::imageops::FilterType::Triangle,
                );
                for (x, y, p) in small.enumerate_pixels() {
                    let v = p.0[0] as f32 / 127.5 - 1.;
                    for c in 0..3 {
                        t[[k, c, y as usize, x as usize]] = v;
                    }
                }
            }
            let pred: Tensor<f32> = self.rec.run_one(t.view().into(), None)?.try_into()?;
            let s = pred.shape().to_vec();
            let (steps, classes) = (s[1], s[2]);
            let data = pred.to_vec();
            for (k, &i) in chunk.iter().enumerate() {
                let mut text = String::new();
                let mut last = 0;
                let (mut conf, mut n) = (0f32, 0);
                for step in 0..steps {
                    let row = &data[(k * steps + step) * classes..(k * steps + step + 1) * classes];
                    let (best, p) = row
                        .iter()
                        .enumerate()
                        .fold((0, f32::MIN), |a, (j, &v)| if v > a.1 { (j, v) } else { a });
                    if best != 0 && best != last {
                        if let Some(c) = self.keys.get(best - 1) {
                            text.push_str(c)
                        } else {
                            text.push(' ')
                        }
                        conf += p;
                        n += 1;
                    }
                    last = best;
                }
                out[i] = (text, if n > 0 { conf / n as f32 } else { 0. });
            }
        }
        Ok(out)
    }

    fn words(&self, img: &GrayImage) -> anyhow::Result<Vec<Word>> {
        let mut boxes = self.detect(img)?;
        boxes.sort_by(|a, b| {
            (a[1] / 10.)
                .floor()
                .total_cmp(&(b[1] / 10.).floor())
                .then(a[0].total_cmp(&b[0]))
        });
        let texts = self.recognize(img, &boxes)?;
        Ok(boxes
            .into_iter()
            .zip(texts)
            .filter(|(_, (t, c))| !t.trim().is_empty() && *c >= 0.5)
            .map(|(rect, (text, _))| Word {
                text: text.trim().to_owned(),
                line: rect[3] - rect[1],
                rect,
            })
            .collect())
    }
}
