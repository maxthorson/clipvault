//! Port of OpenCV 5.0 SIFT_create(contrastThreshold=.015, edgeThreshold=14, sigma=1.2),
//! BFMatcher.knnMatch(k=2) and estimateAffinePartial2D(RANSAC). OpenCV is Apache-2.0.
//!
//! OpenCV rounds once for `a * b + c` on ARM and on x86 with AVX2, so this uses `mul_add`
//! everywhere. The answer is then the same on every processor.

// Numbers and loops are kept as OpenCV has them, to compare the two.
#![allow(clippy::approx_constant, clippy::excessive_precision, clippy::needless_range_loop)]

#[derive(Clone)]
struct Mat {
    w: usize,
    h: usize,
    d: Vec<f32>,
}
impl Mat {
    #[inline]
    fn at(&self, r: i32, c: i32) -> f32 {
        self.d[r as usize * self.w + c as usize]
    }
}
#[derive(Clone, Debug)]
pub struct Key {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub angle: f32,
    pub response: f32,
    pub octave: i32,
}
const LAYERS: usize = 3;
const BORDER: i32 = 5;
fn round(v: f32) -> i32 {
    v.round_ties_even() as i32
}

#[inline(always)]
fn atan2_deg(y: f32, x: f32) -> f32 {
    const D: f32 = (180.0 / std::f64::consts::PI) as f32;
    let (p1, p3, p5, p7) =
        (0.9997878412794807f32 * D, -0.3258083974640975f32 * D, 0.1555786518463281f32 * D, -0.04432655554792128f32 * D);
    let (ax, ay) = (x.abs(), y.abs());
    let c = ax.min(ay) / (ax.max(ay) + f64::EPSILON as f32);
    let cc = c * c;
    let mut a = cc.mul_add(p7, p5).mul_add(cc, p3).mul_add(cc, p1) * c;
    if ax < ay {
        a = 90.0 - a
    }
    if x < 0.0 {
        a = 180.0 - a
    }
    if y < 0.0 {
        a = 360.0 - a
    }
    a
}
fn reflect101(mut p: i64, n: i64) -> usize {
    if n == 1 {
        return 0;
    }
    while p < 0 || p >= n {
        p = if p < 0 { -p } else { 2 * n - 2 - p }
    }
    p as usize
}
#[inline(always)]
fn blur(m: &Mat, sigma: f64) -> Mat {
    let n = ((sigma * 8.0 + 1.0).round_ties_even() as i64 | 1) as usize;
    let half = n / 2;
    let s2 = -0.125 / (sigma * sigma);
    let mut k: Vec<f64> = (0..half)
        .map(|i| {
            let x = 1 - n as i64 + 2 * i as i64;
            ((x * x) as f64 * s2).exp()
        })
        .collect();
    let mul = 1.0 / (k.iter().sum::<f64>() * 2.0 + 1.0);
    k.push(1.0);
    let k: Vec<f32> = k.iter().map(|v| (v * mul) as f32).collect(); // k[0] outermost, k[half] centre
    let (w, h) = (m.w, m.h);
    let mut t = vec![0f32; w * h];
    let mut ext = vec![0f32; w + 2 * half];
    for y in 0..h {
        for (i, e) in ext.iter_mut().enumerate() {
            *e = m.d[y * w + reflect101(i as i64 - half as i64, w as i64)]
        }
        let out = &mut t[y * w..(y + 1) * w];
        for x in 0..w {
            out[x] = ext[x] * k[0]
        }
        for i in 1..n {
            let kv = k[if i <= half { i } else { n - 1 - i }];
            for x in 0..w {
                out[x] = ext[x + i].mul_add(kv, out[x])
            }
        }
    }
    let mut d = vec![0f32; w * h];
    for y in 0..h {
        let out = &mut d[y * w..(y + 1) * w];
        for x in 0..w {
            out[x] = t[y * w + x] * k[half]
        }
        for i in 1..=half {
            let (a, b) = (reflect101(y as i64 - i as i64, h as i64), reflect101(y as i64 + i as i64, h as i64));
            let kv = k[half - i];
            for x in 0..w {
                out[x] = (t[b * w + x] + t[a * w + x]).mul_add(kv, out[x])
            }
        }
    }
    Mat { w, h, d }
}
/// cv::resize(INTER_LINEAR) by two: the Python default, `enable_precise_upscale=False`.
fn upscale(g: &[u8], w: usize, h: usize) -> Mat {
    let tap = |i: usize, n: usize| {
        let c = i / 2;
        if i.is_multiple_of(2) {
            if c == 0 { (0, 0, 0f32) } else { (c - 1, c, 0.75) }
        } else if c + 1 < n {
            (c, c + 1, 0.25)
        } else {
            (c, c, 0.0)
        }
    };
    let mut d = Vec::with_capacity(w * h * 4);
    for y in 0..2 * h {
        let (y0, y1, fy) = tap(y, h);
        for x in 0..2 * w {
            let (x0, x1, fx) = tap(x, w);
            let row = |r: usize| g[r * w + x0] as f32 * (1.0 - fx) + g[r * w + x1] as f32 * fx;
            d.push(row(y0) * (1.0 - fy) + row(y1) * fy);
        }
    }
    Mat { w: 2 * w, h: 2 * h, d }
}
fn halve(m: &Mat) -> Mat {
    let (w, h) = (m.w / 2, m.h / 2);
    let (fx, fy) = (1.0 / (w as f64 / m.w as f64), 1.0 / (h as f64 / m.h as f64));
    let xs: Vec<usize> = (0..w).map(|x| ((x as f64 * fx).floor() as usize).min(m.w - 1)).collect();
    let mut d = Vec::with_capacity(w * h);
    for y in 0..h {
        let sy = ((y as f64 * fy).floor() as usize).min(m.h - 1);
        d.extend(xs.iter().map(|x| m.d[sy * m.w + x]))
    }
    Mat { w, h, d }
}
#[inline(always)]
fn orientation(img: &Mat, px: i32, py: i32, radius: i32, sigma: f32) -> ([f32; 36], f32) {
    let n = 36i32;
    let scale = -1.0 / (2.0 * sigma * sigma);
    let mut t = [0f32; 40];
    for i in -radius..=radius {
        let y = py + i;
        if y <= 0 || y >= img.h as i32 - 1 {
            continue;
        }
        for j in -radius..=radius {
            let x = px + j;
            if x <= 0 || x >= img.w as i32 - 1 {
                continue;
            }
            let (dx, dy) = (img.at(y, x + 1) - img.at(y, x - 1), img.at(y - 1, x) - img.at(y + 1, x));
            let w = ((i * i + j * j) as f32 * scale).exp();
            let mut bin = round((n as f32 / 360.0) * atan2_deg(dy, dx));
            if bin >= n {
                bin -= n
            }
            if bin < 0 {
                bin += n
            }
            t[bin as usize + 2] += w * dx.mul_add(dx, dy * dy).sqrt();
        }
    }
    t[1] = t[37];
    t[0] = t[36];
    t[38] = t[2];
    t[39] = t[3];
    let mut h = [0f32; 36];
    for i in 0..36 {
        let i2 = i + 2;
        h[i] = (t[i2 - 2] + t[i2 + 2])
            .mul_add(1.0 / 16.0, (t[i2 - 1] + t[i2 + 1]).mul_add(4.0 / 16.0, t[i2] * (6.0 / 16.0)))
    }
    (h, h.iter().copied().fold(f32::MIN, f32::max))
}
fn adjust(dog: &[Mat], o: usize, layer: &mut i32, r: &mut i32, c: &mut i32) -> Option<Key> {
    let (contrast, edge, sigma) = (0.015f32, 14f32, 1.2f32);
    let is = 1.0f32 / 255.0;
    let (ds, ss, cs) = (is * 0.5, is, is * 0.25);
    let (mut xi, mut xr, mut xc) = (0f32, 0f32, 0f32);
    let mut ok = false;
    for _ in 0..5 {
        let idx = o * (LAYERS + 2) + *layer as usize;
        let (img, prev, next) = (&dog[idx], &dog[idx - 1], &dog[idx + 1]);
        let (r0, c0) = (*r, *c);
        let b = [
            (img.at(r0, c0 + 1) - img.at(r0, c0 - 1)) * ds,
            (img.at(r0 + 1, c0) - img.at(r0 - 1, c0)) * ds,
            (next.at(r0, c0) - prev.at(r0, c0)) * ds,
        ];
        let v2 = img.at(r0, c0) * 2.0;
        let dxx = (img.at(r0, c0 + 1) + img.at(r0, c0 - 1) - v2) * ss;
        let dyy = (img.at(r0 + 1, c0) + img.at(r0 - 1, c0) - v2) * ss;
        let dss = (next.at(r0, c0) + prev.at(r0, c0) - v2) * ss;
        let dxy =
            (img.at(r0 + 1, c0 + 1) - img.at(r0 + 1, c0 - 1) - img.at(r0 - 1, c0 + 1) + img.at(r0 - 1, c0 - 1)) * cs;
        let dxs = (next.at(r0, c0 + 1) - next.at(r0, c0 - 1) - prev.at(r0, c0 + 1) + prev.at(r0, c0 - 1)) * cs;
        let dys = (next.at(r0 + 1, c0) - next.at(r0 - 1, c0) - prev.at(r0 + 1, c0) + prev.at(r0 - 1, c0)) * cs;
        let a = [[dxx, dxy, dxs], [dxy, dyy, dys], [dxs, dys, dss]];
        let det = a[0][0] * (a[1][1] * a[2][2] - a[2][1] * a[1][2]) - a[0][1] * (a[1][0] * a[2][2] - a[2][0] * a[1][2])
            + a[0][2] * (a[1][0] * a[2][1] - a[2][0] * a[1][1]);
        let x = if det == 0.0 {
            [0.0; 3]
        } else {
            let d = 1.0 / det;
            [
                d * (b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
                    + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2])),
                d * (a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2]) - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
                    + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0])),
                d * (a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1]) - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
                    + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])),
            ]
        };
        (xi, xr, xc) = (-x[2], -x[1], -x[0]);
        if xi.abs() < 0.5 && xr.abs() < 0.5 && xc.abs() < 0.5 {
            ok = true;
            break;
        }
        let big = (i32::MAX / 3) as f32;
        if !(xi.abs() <= big && xr.abs() <= big && xc.abs() <= big) {
            return None;
        }
        *c += round(xc);
        *r += round(xr);
        *layer += round(xi);
        if *layer < 1
            || *layer > LAYERS as i32
            || *c < BORDER
            || *c >= img.w as i32 - BORDER
            || *r < BORDER
            || *r >= img.h as i32 - BORDER
        {
            return None;
        }
    }
    if !ok {
        return None;
    }
    let idx = o * (LAYERS + 2) + *layer as usize;
    let (img, prev, next) = (&dog[idx], &dog[idx - 1], &dog[idx + 1]);
    let (r0, c0) = (*r, *c);
    let t = (img.at(r0, c0 + 1) - img.at(r0, c0 - 1)) * ds * xc
        + (img.at(r0 + 1, c0) - img.at(r0 - 1, c0)) * ds * xr
        + (next.at(r0, c0) - prev.at(r0, c0)) * ds * xi;
    let contr = img.at(r0, c0) * is + t * 0.5;
    if contr.abs() * (LAYERS as f32) < contrast {
        return None;
    }
    let v2 = img.at(r0, c0) * 2.0;
    let dxx = (img.at(r0, c0 + 1) + img.at(r0, c0 - 1) - v2) * ss;
    let dyy = (img.at(r0 + 1, c0) + img.at(r0 - 1, c0) - v2) * ss;
    let dxy = (img.at(r0 + 1, c0 + 1) - img.at(r0 + 1, c0 - 1) - img.at(r0 - 1, c0 + 1) + img.at(r0 - 1, c0 - 1)) * cs;
    let (tr, det) = (dxx + dyy, dxx * dyy - dxy * dxy);
    if det <= 0.0 || tr * tr * edge >= (edge + 1.0) * (edge + 1.0) * det {
        return None;
    }
    let m = (1 << o) as f32;
    Some(Key {
        x: (c0 as f32 + xc) * m,
        y: (r0 as f32 + xr) * m,
        response: contr.abs(),
        angle: 0.0,
        octave: o as i32 + (*layer << 8) + (((xi as f64 + 0.5) * 255.0).round_ties_even() as i32) * 65536,
        size: sigma * 2f32.powf((*layer as f32 + xi) / LAYERS as f32) * m * 2.0,
    })
}
#[inline(always)]
fn descriptor(img: &Mat, px: f32, py: f32, ori: f32, scl: f32) -> [u8; 128] {
    let (d, n) = (4i32, 8i32);
    let (cx, cy) = (round(px), round(py));
    let rad = ori * (std::f64::consts::PI / 180.0) as f32;
    let hw = 3.0 * scl;
    let radius = round(hw * 1.4142135623730951f32 * (d + 1) as f32 * 0.5)
        .min(((img.w * img.w + img.h * img.h) as f64).sqrt() as i32);
    let (ct, st) = (rad.cos() / hw, rad.sin() / hw);
    let es = -1.0 / (d * d) as f32 / 0.5;
    let mut hist = [0f32; 360];
    for i in -radius..=radius {
        for j in -radius..=radius {
            let cr = j as f32 * ct - i as f32 * st;
            let rr = j as f32 * st + i as f32 * ct;
            let (rb, cb) = (rr + 2.0 - 0.5, cr + 2.0 - 0.5);
            let (r, c) = (cy + i, cx + j);
            if !(rb > -1.0
                && rb < 4.0
                && cb > -1.0
                && cb < 4.0
                && r > 0
                && r < img.h as i32 - 1
                && c > 0
                && c < img.w as i32 - 1)
            {
                continue;
            }
            let (dx, dy) = (img.at(r, c + 1) - img.at(r, c - 1), img.at(r - 1, c) - img.at(r + 1, c));
            let w = ((cr * cr + rr * rr) * es).exp();
            let ob = (atan2_deg(dy, dx) - ori) * (n as f32 / 360.0);
            let mag = dx.mul_add(dx, dy * dy).sqrt() * w;
            let (r0, c0, mut o0) = (rb.floor(), cb.floor(), ob.floor() as i32);
            let (rf, cf, of) = (rb - r0, cb - c0, ob - ob.floor());
            if o0 < 0 {
                o0 += n
            }
            if o0 >= n {
                o0 -= n
            }
            let v1 = mag * rf;
            let v0 = mag - v1;
            let v11 = v1 * cf;
            let v10 = v1 - v11;
            let v01 = v0 * cf;
            let v00 = v0 - v01;
            let (a111, a101, a011, a001) = (v11 * of, v10 * of, v01 * of, v00 * of);
            let idx = (((r0 as i32 + 1) * 6 + c0 as i32 + 1) * 10 + o0) as usize;
            for (off, v) in [
                (0, v00 - a001),
                (1, a001),
                (10, v01 - a011),
                (11, a011),
                (60, v10 - a101),
                (61, a101),
                (70, v11 - a111),
                (71, a111),
            ] {
                hist[idx + off] += v
            }
        }
    }
    let mut raw = [0f32; 128];
    for i in 0..4 {
        for j in 0..4 {
            let idx = ((i + 1) * 6 + j + 1) * 10;
            hist[idx] += hist[idx + 8];
            hist[idx + 1] += hist[idx + 9];
            raw[(i * 4 + j) * 8..][..8].copy_from_slice(&hist[idx..idx + 8]);
        }
    }
    let thr = raw.iter().map(|v| v * v).sum::<f32>().sqrt() * 0.2;
    let mut nrm = 0f32;
    for v in raw.iter_mut() {
        *v = v.min(thr);
        nrm += *v * *v
    }
    let k = 512.0 / nrm.sqrt().max(f32::EPSILON);
    std::array::from_fn(|i| (raw[i] * k).round_ties_even().clamp(0.0, 255.0) as u8)
}
/// Points and descriptors of a gray picture.
pub fn detect(gray: &[u8], w: usize, h: usize) -> (Vec<Key>, Vec<[u8; 128]>) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: the processor has both features.
        return unsafe { detect_avx2(gray, w, h) };
    }
    detect_body(gray, w, h)
}
/// The same code, compiled with fused instructions. Without them `mul_add` is a slow library call.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn detect_avx2(gray: &[u8], w: usize, h: usize) -> (Vec<Key>, Vec<[u8; 128]>) {
    detect_body(gray, w, h)
}
#[inline(always)]
fn detect_body(gray: &[u8], w: usize, h: usize) -> (Vec<Key>, Vec<[u8; 128]>) {
    let sigma = 1.2f32;
    let base = blur(&upscale(gray, w, h), (sigma * sigma - 1.0).max(0.01).sqrt() as f64);
    let octaves = ((base.w.min(base.h) as f64).ln() / 2f64.ln() - 2.0).round_ties_even() as usize + 1;
    let k = 2f64.powf(1.0 / LAYERS as f64);
    let sig: Vec<f64> = (0..LAYERS + 3)
        .map(|i| {
            if i == 0 {
                1.2
            } else {
                let p = k.powi(i as i32 - 1) * 1.2;
                let t = p * k;
                (t * t - p * p).sqrt()
            }
        })
        .collect();
    let mut g: Vec<Mat> = vec![];
    for o in 0..octaves {
        for i in 0..LAYERS + 3 {
            let m = if o == 0 && i == 0 {
                base.clone()
            } else if i == 0 {
                halve(&g[(o - 1) * (LAYERS + 3) + LAYERS])
            } else {
                blur(g.last().unwrap(), sig[i])
            };
            g.push(m);
        }
    }
    let mut dog = vec![];
    for o in 0..octaves {
        for i in 0..LAYERS + 2 {
            let (a, b) = (&g[o * (LAYERS + 3) + i], &g[o * (LAYERS + 3) + i + 1]);
            dog.push(Mat { w: a.w, h: a.h, d: b.d.iter().zip(&a.d).map(|(b, a)| b - a).collect() });
        }
    }
    let mut keys = vec![];
    for o in 0..octaves {
        for i in 1..=LAYERS {
            let idx = o * (LAYERS + 2) + i;
            let m = &dog[idx];
            for r in BORDER..m.h as i32 - BORDER {
                for c in BORDER..m.w as i32 - BORDER {
                    let v = m.at(r, c);
                    if v == 0.0 {
                        continue;
                    }
                    let extreme = [idx, idx - 1, idx + 1].iter().all(|&q| {
                        let q = &dog[q];
                        (-1..=1).all(|dr| {
                            (-1..=1).all(|dc| {
                                let u = q.at(r + dr, c + dc);
                                if v > 0.0 { v >= u } else { v <= u }
                            })
                        })
                    });
                    if !extreme {
                        continue;
                    }
                    let (mut l, mut r1, mut c1) = (i as i32, r, c);
                    let Some(kp) = adjust(&dog, o, &mut l, &mut r1, &mut c1) else { continue };
                    let so = kp.size * 0.5 / (1 << o) as f32;
                    let (h, max) = orientation(&g[o * (LAYERS + 3) + l as usize], c1, r1, round(4.5 * so), 1.5 * so);
                    let thr = max * 0.8;
                    for j in 0..36 {
                        let (a, b) = (h[(j + 35) % 36], h[(j + 1) % 36]);
                        if h[j] > a && h[j] > b && h[j] >= thr {
                            let mut bin = j as f32 + 0.5 * (a - b) / (a - 2.0 * h[j] + b);
                            if bin < 0.0 {
                                bin += 36.0
                            } else if bin >= 36.0 {
                                bin -= 36.0
                            }
                            let mut angle = 360.0 - 10.0 * bin;
                            if (angle - 360.0).abs() < f32::EPSILON {
                                angle = 0.0
                            }
                            keys.push(Key { angle, ..kp.clone() });
                        }
                    }
                }
            }
        }
    }
    keys.sort_by(|a, b| {
        a.x.total_cmp(&b.x)
            .then(a.y.total_cmp(&b.y))
            .then(b.size.total_cmp(&a.size))
            .then(a.angle.total_cmp(&b.angle))
            .then(b.response.total_cmp(&a.response))
            .then(b.octave.cmp(&a.octave))
    });
    keys.dedup_by(|b, a| a.x == b.x && a.y == b.y && a.size == b.size && a.angle == b.angle);
    let desc = keys
        .iter_mut()
        .map(|k| {
            k.octave = (k.octave & !255) | ((k.octave - 1) & 255);
            k.x *= 0.5;
            k.y *= 0.5;
            k.size *= 0.5;
            let oct = {
                let o = k.octave & 255;
                if o < 128 { o } else { o | -128 }
            };
            let layer = (k.octave >> 8) & 255;
            let s = if oct >= 0 { 1.0 / (1 << oct) as f32 } else { (1 << -oct) as f32 };
            let mut a = 360.0 - k.angle;
            if (a - 360.0).abs() < f32::EPSILON {
                a = 0.0
            }
            descriptor(&g[(oct + 1) as usize * (LAYERS + 3) + layer as usize], k.x * s, k.y * s, a, k.size * s * 0.5)
        })
        .collect();
    (keys, desc)
}
/// Lowe ratio test: (reference index, query index) pairs.
pub fn ratio_pairs(reference: &[u8], query: &[[u8; 128]]) -> Vec<(usize, usize)> {
    reference
        .as_chunks::<128>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let (mut b0, mut b1, mut j0) = (u32::MAX, u32::MAX, 0);
            for (j, q) in query.iter().enumerate() {
                let d: u32 = r
                    .iter()
                    .zip(q)
                    .map(|(a, b)| {
                        let d = *a as i32 - *b as i32;
                        (d * d) as u32
                    })
                    .sum();
                if d < b0 {
                    b1 = b0;
                    b0 = d;
                    j0 = j
                } else if d < b1 {
                    b1 = d
                }
            }
            (query.len() > 1 && ((b0 as f32).sqrt() as f64) < 0.83 * (b1 as f32).sqrt() as f64).then_some((i, j0))
        })
        .collect()
}
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = (self.0 as u32 as u64).wrapping_mul(4164903690) + (self.0 >> 32);
        (self.0 as u32 % n as u32) as usize
    }
}
type P = [f32; 2];
/// Returns the scale of the refined similarity and the inlier mask.
pub fn affine_partial(src: &[P], dst: &[P]) -> Option<(f64, Vec<bool>)> {
    let n = src.len();
    if n < 2 {
        return None;
    }
    let (mut rng, mut best, mut good, mut iters, mut it) = (Rng(u64::MAX), vec![], 0usize, 2000i32, 0);
    while it < iters {
        it += 1;
        let i = rng.below(n);
        let mut j = rng.below(n);
        while j == i {
            j = rng.below(n)
        }
        let p = |v: P| (v[0] as f64, v[1] as f64);
        let ((x1, y1), (x2, y2), (u1, v1), (u2, v2)) = (p(src[i]), p(src[j]), p(dst[i]), p(dst[j]));
        let d = 1.0 / ((x1 - x2) * (x1 - x2) + (y1 - y2) * (y1 - y2));
        let s0 = d * ((u1 - u2) * (x1 - x2) + (v1 - v2) * (y1 - y2));
        let s1 = d * ((v1 - v2) * (x1 - x2) - (u1 - u2) * (y1 - y2));
        let s2 =
            d * ((v1 - v2) * (x1 * y2 - x2 * y1) - (u1 * y2 - u2 * y1) * (y1 - y2) - (u1 * x2 - u2 * x1) * (x1 - x2));
        let s3 =
            d * (-(u1 - u2) * (x1 * y2 - x2 * y1) - (v1 * x2 - v2 * x1) * (x1 - x2) - (v1 * y2 - v2 * y1) * (y1 - y2));
        let f = [s0 as f32, -s1 as f32, s2 as f32, s1 as f32, s0 as f32, s3 as f32];
        let mask: Vec<bool> = src
            .iter()
            .zip(dst)
            .map(|(a, b)| {
                let e = f[0] * a[0] + f[1] * a[1] + f[2] - b[0];
                let g = f[3] * a[0] + f[4] * a[1] + f[5] - b[1];
                e * e + g * g <= 9.0
            })
            .collect();
        let count = mask.iter().filter(|m| **m).count();
        if count > good.max(1) {
            good = count;
            best = mask;
            let ep = (n - count) as f64 / n as f64;
            let den = 1.0 - (1.0 - ep).powi(2);
            iters = if den < f64::MIN_POSITIVE {
                0
            } else {
                let (nu, de) = (0.01f64.ln(), den.ln());
                if de >= 0.0 || -nu >= iters as f64 * -de { iters } else { (nu / de).round_ties_even() as i32 }
            };
        }
    }
    if good == 0 {
        return None;
    }
    // The refinement is a linear least-squares problem, solved directly.
    let sel: Vec<(P, P)> = src.iter().zip(dst).zip(&best).filter(|(_, m)| **m).map(|((a, b), _)| (*a, *b)).collect();
    let m = sel.len() as f64;
    let mean = |f: &dyn Fn(&(P, P)) -> f32| sel.iter().map(|v| f(v) as f64).sum::<f64>() / m;
    let (mx, my, mu, mv) = (mean(&|v| v.0[0]), mean(&|v| v.0[1]), mean(&|v| v.1[0]), mean(&|v| v.1[1]));
    let (mut a, mut b, mut q) = (0.0, 0.0, 0.0);
    for (s, t) in &sel {
        let (x, y, u, v) = (s[0] as f64 - mx, s[1] as f64 - my, t[0] as f64 - mu, t[1] as f64 - mv);
        a += x * u + y * v;
        b += x * v - y * u;
        q += x * x + y * y
    }
    Some(((a * a + b * b).sqrt() / q, best))
}
