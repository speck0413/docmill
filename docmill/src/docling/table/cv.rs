//! The two OpenCV resizes TFPredictor runs (cv2.resize, as Docling's OpenCV 5.1 wheel
//! computes them), ported with the same arithmetic so the model sees the same pixels:
//! INTER_AREA on the uint8 page image (resize_img to height 1024) and INTER_LINEAR on the
//! float64 normalized table crop (Resize to 448x448). Images are row-major, channels interleaved.

/// One DecimateAlpha entry of computeResizeAreaTab.
struct Alpha {
    si: usize,
    di: usize,
    alpha: f32,
}

/// computeResizeAreaTab: which source pixels feed each destination pixel, and how much.
fn area_tab(ssize: usize, dsize: usize, cn: usize, scale: f64) -> Vec<Alpha> {
    let mut tab = Vec::new();
    for dx in 0..dsize {
        let fsx1 = dx as f64 * scale;
        let fsx2 = fsx1 + scale;
        let cell_width = scale.min(ssize as f64 - fsx1);
        let mut sx1 = fsx1.ceil() as i64;
        let mut sx2 = fsx2.floor() as i64;
        sx2 = sx2.min(ssize as i64 - 1);
        sx1 = sx1.min(sx2);
        if sx1 as f64 - fsx1 > 1e-3 {
            tab.push(Alpha { di: dx * cn, si: (sx1 - 1) as usize * cn, alpha: ((sx1 as f64 - fsx1) / cell_width) as f32 });
        }
        for sx in sx1..sx2 {
            tab.push(Alpha { di: dx * cn, si: sx as usize * cn, alpha: (1.0 / cell_width) as f32 });
        }
        if fsx2 - sx2 as f64 > 1e-3 {
            tab.push(Alpha {
                di: dx * cn,
                si: sx2 as usize * cn,
                alpha: ((fsx2 - sx2 as f64).min(1.0).min(cell_width) / cell_width) as f32,
            });
        }
    }
    tab
}

/// saturate_cast<uchar>(float): round half to even, then clamp.
fn sat_u8(v: f32) -> u8 {
    let r = v.round_ties_even();
    if r <= 0.0 {
        0
    } else if r >= 255.0 {
        255
    } else {
        r as u8
    }
}

/// cv2.resize(src, (dw, dh), interpolation=INTER_AREA) for a uint8 image: resizeArea_
/// when it shrinks in both directions by non-integer factors, the fixed-point linear
/// path in area mode when it grows in both. Integer shrink factors (resizeAreaFast_)
/// and mixed cases take other OpenCV code and are refused.
pub fn resize_area_u8(src: &[u8], w: usize, h: usize, cn: usize, dw: usize, dh: usize) -> anyhow::Result<Vec<u8>> {
    if dw == w && dh == h {
        return Ok(src.to_vec());
    }
    let inv_scale_x = dw as f64 / w as f64;
    let inv_scale_y = dh as f64 / h as f64;
    let (scale_x, scale_y) = (1.0 / inv_scale_x, 1.0 / inv_scale_y);
    if scale_x < 1.0 && scale_y < 1.0 {
        return Ok(enlarge_area_u8(src, w, h, cn, dw, dh));
    }
    if scale_x < 1.0 || scale_y < 1.0 {
        anyhow::bail!("the page image grows in one direction and shrinks in the other; this OpenCV path is not ported");
    }
    let (ix, iy) = (scale_x.round(), scale_y.round());
    if (scale_x - ix).abs() < f64::EPSILON && (scale_y - iy).abs() < f64::EPSILON {
        anyhow::bail!("the page image shrinks by a whole factor; OpenCV's fast area path is not ported");
    }
    let xtab = area_tab(w, dw, cn, scale_x);
    let ytab = area_tab(h, dh, 1, scale_y);
    let dwc = dw * cn;
    let mut dst = vec![0u8; dwc * dh];
    let mut buf = vec![0f32; dwc];
    let mut sum = vec![0f32; dwc];
    let mut prev_dy = ytab[0].di;
    for y in &ytab {
        let beta = y.alpha;
        let row = &src[y.si * w * cn..(y.si + 1) * w * cn];
        buf.iter_mut().for_each(|v| *v = 0.0);
        for x in &xtab {
            for c in 0..cn {
                buf[x.di + c] += row[x.si + c] as f32 * x.alpha;
            }
        }
        if y.di != prev_dy {
            let d = &mut dst[prev_dy * dwc..(prev_dy + 1) * dwc];
            for dx in 0..dwc {
                d[dx] = sat_u8(sum[dx]);
                sum[dx] = beta * buf[dx];
            }
            prev_dy = y.di;
        } else {
            for dx in 0..dwc {
                sum[dx] += beta * buf[dx];
            }
        }
    }
    let d = &mut dst[prev_dy * dwc..(prev_dy + 1) * dwc];
    for dx in 0..dwc {
        d[dx] = sat_u8(sum[dx]);
    }
    Ok(dst)
}

/// saturate_cast<short>(float)
fn sat_i16(v: f32) -> i32 {
    v.round_ties_even().clamp(i16::MIN as f32, i16::MAX as f32) as i32
}

/// INTER_AREA when enlarging: resizeGeneric_ with linear kernels in "area mode"
/// coefficients, fixed point for uint8 (INTER_RESIZE_COEF_BITS = 11). The vertical
/// pass mixes OpenCV's SIMD formula (VResizeLinearVec_32s8u, 128-bit lanes) for the
/// leading elements of each row with the scalar FixedPtCast for the tail, as OpenCV does.
fn enlarge_area_u8(src: &[u8], w: usize, h: usize, cn: usize, dw: usize, dh: usize) -> Vec<u8> {
    const ONE: i32 = 1 << 11;
    let (inv_x, inv_y) = (dw as f64 / w as f64, dh as f64 / h as f64);
    let (scale_x, scale_y) = (1.0 / inv_x, 1.0 / inv_y);
    let coef = |d: usize, scale: f64, inv: f64| -> (i64, f32) {
        let s = (d as f64 * scale).floor() as i64;
        let mut f = ((d + 1) as f64 - (s + 1) as f64 * inv) as f32;
        f = if f <= 0.0 { 0.0 } else { f - f.floor() };
        (s, f)
    };
    // (sx, a0, a1, copy): copy marks dx >= xmax, where HResizeLinear takes S[sx]*ONE.
    let xt: Vec<(usize, i32, i32, bool)> = (0..dw)
        .map(|dx| {
            let (mut sx, mut fx) = coef(dx, scale_x, inv_x);
            let copy = sx + 1 >= w as i64;
            if sx >= w as i64 - 1 {
                fx = 0.0;
                sx = w as i64 - 1;
            }
            (sx as usize, sat_i16((1.0 - fx) * ONE as f32), sat_i16(fx * ONE as f32), copy)
        })
        .collect();
    let mut xmax_reached = false;
    let xt: Vec<(usize, i32, i32, bool)> = xt
        .into_iter()
        .map(|(sx, a0, a1, copy)| {
            xmax_reached |= copy;
            (sx, a0, a1, xmax_reached)
        })
        .collect();
    let hrow = |sy: usize| -> Vec<i32> {
        let row = &src[sy * w * cn..(sy + 1) * w * cn];
        let mut out = vec![0i32; dw * cn];
        for (dx, &(sx, a0, a1, copy)) in xt.iter().enumerate() {
            for c in 0..cn {
                out[dx * cn + c] = if copy {
                    row[sx * cn + c] as i32 * ONE
                } else {
                    row[sx * cn + c] as i32 * a0 + row[(sx + 1) * cn + c] as i32 * a1
                };
            }
        }
        out
    };
    let width = dw * cn;
    let mut dst = vec![0u8; width * dh];
    let mut rows: Vec<Option<Vec<i32>>> = vec![None; h];
    for dy in 0..dh {
        let (sy0, fy) = coef(dy, scale_y, inv_y);
        let (b0, b1) = (sat_i16((1.0 - fy) * ONE as f32), sat_i16(fy * ONE as f32));
        let sy = sy0.clamp(0, h as i64 - 1) as usize;
        let sy1 = (sy0 + 1).clamp(0, h as i64 - 1) as usize;
        for s in [sy, sy1] {
            if rows[s].is_none() {
                rows[s] = Some(hrow(s));
            }
        }
        let (s0, s1) = (rows[sy].as_ref().unwrap(), rows[sy1].as_ref().unwrap());
        let d = &mut dst[dy * width..(dy + 1) * width];
        let simd = |x: usize| -> u8 {
            let mh = |a: i32, b: i32| ((a >> 4).clamp(-32768, 32767) * b) >> 16;
            let v = (mh(s0[x], b0) + mh(s1[x], b1)) as i16 as i32;
            ((v + 2) >> 2).clamp(0, 255) as u8
        };
        let mut x = 0usize;
        while x + 16 <= width {
            for e in x..x + 16 {
                d[e] = simd(e);
            }
            x += 16;
        }
        while (x as i64) < width as i64 - 8 {
            for e in x..x + 8 {
                d[e] = simd(e);
            }
            x += 8;
        }
        for e in x..width {
            d[e] = ((s0[e] * b0 + s1[e] * b1 + (1 << 21)) >> 22).clamp(0, 255) as u8;
        }
    }
    dst
}

/// INTER_LINEAR coefficients along one axis for float images: (sx, fx) per destination
/// index with fx = fma(dx + 0.5, s / d, -0.5) - floor. Columns are clamped to the image
/// (fx 0 at the edges); rows are not (`clamp` false): only their two row indexes are.
/// Matched bit for bit against cv2 5.1 with impulse and random images.
fn linear_tab(ssize: usize, dsize: usize, clamp: bool) -> Vec<(i64, f64)> {
    let scale = ssize as f64 / dsize as f64;
    (0..dsize)
        .map(|dx| {
            let f = (dx as f64 + 0.5).mul_add(scale, -0.5);
            let mut sx = f.floor() as i64;
            let mut fx = f - sx as f64;
            if clamp && sx < 0 {
                fx = 0.0;
                sx = 0;
            }
            if clamp && sx >= ssize as i64 - 1 {
                fx = 0.0;
                sx = ssize as i64 - 1;
            }
            (sx, fx)
        })
        .collect()
}

/// cv2.resize(src, (dw, dh), interpolation=INTER_LINEAR) for a float64 image: a
/// horizontal then a vertical pass, each value fma(s1 - s0, fx, s0).
pub fn resize_linear_f64(src: &[f64], w: usize, h: usize, cn: usize, dw: usize, dh: usize) -> Vec<f64> {
    if dw == w && dh == h {
        return src.to_vec();
    }
    let xt = linear_tab(w, dw, true);
    let yt = linear_tab(h, dh, false);
    let lerp = |s0: f64, s1: f64, f: f64| (s1 - s0).mul_add(f, s0);
    let hrow = |sy: usize| -> Vec<f64> {
        let row = &src[sy * w * cn..(sy + 1) * w * cn];
        let mut out = vec![0f64; dw * cn];
        for (dx, &(sx, fx)) in xt.iter().enumerate() {
            let sx = sx as usize;
            for c in 0..cn {
                out[dx * cn + c] =
                    if sx + 1 >= w { row[sx * cn + c] } else { lerp(row[sx * cn + c], row[(sx + 1) * cn + c], fx) };
            }
        }
        out
    };
    let mut rows: Vec<Option<Vec<f64>>> = vec![None; h];
    let mut dst = vec![0f64; dw * dh * cn];
    for (dy, &(sy0, fy)) in yt.iter().enumerate() {
        let sy = sy0.clamp(0, h as i64 - 1) as usize;
        let sy1 = (sy0 + 1).clamp(0, h as i64 - 1) as usize;
        for s in [sy, sy1] {
            if rows[s].is_none() {
                rows[s] = Some(hrow(s));
            }
        }
        let (r0, r1) = (rows[sy].as_ref().unwrap(), rows[sy1].as_ref().unwrap());
        let d = &mut dst[dy * dw * cn..(dy + 1) * dw * cn];
        for x in 0..dw * cn {
            d[x] = lerp(r0[x], r1[x], fy);
        }
    }
    dst
}
