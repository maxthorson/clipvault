//! Byte-exact ports of the Pillow 12.3 operations the engine relies on.
#[derive(Clone, Debug, PartialEq)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub c: usize,
    pub px: Vec<u8>,
}
#[derive(Clone, Copy)]
pub enum Filter {
    Bilinear,
    Bicubic,
    Lanczos,
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let x = x * std::f64::consts::PI;
        x.sin() / x
    }
}
impl Filter {
    fn support(self) -> f64 {
        match self {
            Filter::Bilinear => 1.0,
            Filter::Bicubic => 2.0,
            Filter::Lanczos => 3.0,
        }
    }
    fn eval(self, x: f64) -> f64 {
        match self {
            Filter::Bilinear => {
                let x = x.abs();
                if x < 1.0 { 1.0 - x } else { 0.0 }
            }
            Filter::Bicubic => {
                let (a, x) = (-0.5, x.abs());
                if x < 1.0 {
                    ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
                } else if x < 2.0 {
                    (((x - 5.0) * x + 8.0) * x - 4.0) * a
                } else {
                    0.0
                }
            }
            Filter::Lanczos => {
                if (-3.0..3.0).contains(&x) {
                    sinc(x) * sinc(x / 3.0)
                } else {
                    0.0
                }
            }
        }
    }
}
type Coeffs = Vec<(usize, Vec<f64>)>;
fn coeffs(input: usize, out: usize, f: Filter) -> Coeffs {
    let scale = input as f64 / out as f64;
    let fs = scale.max(1.0);
    let support = f.support() * fs;
    let inv = 1.0 / fs;
    (0..out)
        .map(|xx| {
            let center = (xx as f64 + 0.5) * scale;
            let lo = ((center - support + 0.5) as i64).max(0) as usize;
            let hi = ((center + support + 0.5) as i64).min(input as i64) as usize;
            let mut k: Vec<f64> = (lo..hi).map(|x| f.eval((x as f64 - center + 0.5) * inv)).collect();
            let sum: f64 = k.iter().fold(0.0, |a, b| a + b);
            if sum != 0.0 {
                k.iter_mut().for_each(|v| *v /= sum)
            }
            (lo, k)
        })
        .collect()
}
const BITS: u32 = 22;
fn fixed(k: Coeffs) -> Vec<(usize, Vec<i32>)> {
    k.into_iter()
        .map(|(lo, k)| {
            (
                lo,
                k.into_iter()
                    .map(|v| {
                        let s = v * (1u32 << BITS) as f64;
                        (if v < 0.0 { s - 0.5 } else { s + 0.5 }) as i32
                    })
                    .collect(),
            )
        })
        .collect()
}
fn clip8(v: i32) -> u8 {
    (v >> BITS).clamp(0, 255) as u8
}

pub fn resize(im: &Img, w: usize, h: usize, f: Filter) -> Img {
    if (w, h) == (im.w, im.h) {
        return im.clone();
    }
    let c = im.c;
    let mut cur = im.clone();
    if w != im.w {
        let ks = fixed(coeffs(im.w, w, f));
        let mut px = vec![0u8; w * im.h * c];
        for y in 0..im.h {
            let row = &im.px[y * im.w * c..(y + 1) * im.w * c];
            for (x, (lo, k)) in ks.iter().enumerate() {
                for b in 0..c {
                    let mut s = 1i32 << (BITS - 1);
                    for (i, kv) in k.iter().enumerate() {
                        s += row[(lo + i) * c + b] as i32 * kv
                    }
                    px[(y * w + x) * c + b] = clip8(s);
                }
            }
        }
        cur = Img { w, h: im.h, c, px };
    }
    if h != im.h {
        let ks = fixed(coeffs(im.h, h, f));
        let stride = w * c;
        let mut px = vec![0u8; stride * h];
        let mut acc = vec![0i32; stride];
        for (y, (lo, k)) in ks.iter().enumerate() {
            acc.fill(1 << (BITS - 1));
            for (i, kv) in k.iter().enumerate() {
                let row = &cur.px[(lo + i) * stride..(lo + i + 1) * stride];
                for (a, p) in acc.iter_mut().zip(row) {
                    *a += *p as i32 * kv
                }
            }
            for (o, a) in px[y * stride..].iter_mut().zip(&acc) {
                *o = clip8(*a)
            }
        }
        cur = Img { w, h, c, px };
    }
    cur
}

/// Mode "F": float32 storage, double accumulation.
pub fn resize_f(src: &[f32], w0: usize, h0: usize, w: usize, h: usize, f: Filter) -> Vec<f32> {
    let mut cur = src.to_vec();
    if w != w0 {
        let ks = coeffs(w0, w, f);
        cur = (0..h0)
            .flat_map(|y| {
                let row = &src[y * w0..(y + 1) * w0];
                ks.iter()
                    .map(move |(lo, k)| {
                        let mut s = 0.0f64;
                        for (i, v) in k.iter().enumerate() {
                            s = v.mul_add(row[lo + i] as f64, s)
                        }
                        s as f32
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    if h != h0 {
        let ks = coeffs(h0, h, f);
        let c = cur;
        cur = ks
            .iter()
            .flat_map(|(lo, k)| {
                let c = &c;
                (0..w)
                    .map(move |x| {
                        let mut s = 0.0f64;
                        for (i, v) in k.iter().enumerate() {
                            s = v.mul_add(c[(lo + i) * w + x] as f64, s)
                        }
                        s as f32
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    cur
}

pub fn to_l(im: &Img) -> Img {
    if im.c == 1 {
        return im.clone();
    }
    Img {
        w: im.w,
        h: im.h,
        c: 1,
        px: im
            .px
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| ((p[0] as u32 * 19595 + p[1] as u32 * 38470 + p[2] as u32 * 7471 + 0x8000) >> 16) as u8)
            .collect(),
    }
}
pub fn crop(im: &Img, x0: i64, y0: i64, x1: i64, y1: i64) -> Img {
    let (w, h, c) = ((x1 - x0).max(0) as usize, (y1 - y0).max(0) as usize, im.c);
    let mut px = vec![0u8; w * h * c];
    // The columns that lie inside the picture. The rest stays black.
    let (from, to) = (x0.clamp(0, im.w as i64), x1.clamp(0, im.w as i64));
    if from < to {
        for y in y0.max(0)..y1.min(im.h as i64) {
            let (s, d) = ((y as usize * im.w + from as usize) * c, ((y - y0) as usize * w + (from - x0) as usize) * c);
            let n = (to - from) as usize * c;
            px[d..d + n].copy_from_slice(&im.px[s..s + n]);
        }
    }
    Img { w, h, c, px }
}

/// `ImageOps.expand(image, border, 255)` for a gray picture.
pub fn expand(im: &Img, border: usize) -> Img {
    let mut out = blank(im.w + 2 * border, im.h + 2 * border);
    paste(&mut out, im, border, border);
    out
}
/// A white gray picture.
pub fn blank(w: usize, h: usize) -> Img {
    Img { w, h, c: 1, px: vec![255; w * h] }
}
/// Puts a gray picture into a larger one that has room for it.
pub fn paste(onto: &mut Img, im: &Img, x: usize, y: usize) {
    for (row, line) in im.px.chunks_exact(im.w).enumerate() {
        let start = (y + row) * onto.w + x;
        onto.px[start..start + im.w].copy_from_slice(line);
    }
}
/// `Image.point`: every value replaced.
pub fn point(mut im: Img, value: impl Fn(u8) -> u8) -> Img {
    im.px.iter_mut().for_each(|p| *p = value(*p));
    im
}

#[inline(always)]
fn cubic(v1: f64, v2: f64, v3: f64, v4: f64, d: f64) -> f64 {
    let (p1, p2, p3, p4) = (v2, -v1 + v3, 2.0 * (v1 - v2) + v3 - v4, -v1 + v2 - v3 + v4);
    p4.mul_add(d, p3).mul_add(d, p2).mul_add(d, p1)
}
/// `Image.transform(size, AFFINE, a, BICUBIC, fillcolor=fill)`. Pillow on the Mac rounds once
/// for `a * b + c`, so this uses `mul_add` too.
pub fn affine_bicubic(im: &Img, a: [f64; 6], fill: u8) -> Img {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: the processor has both.
        return unsafe { affine_avx2(im, a, fill) };
    }
    affine_body(im, a, fill)
}
/// The same code, compiled with fused instructions. Without them `mul_add` is a slow library call.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn affine_avx2(im: &Img, a: [f64; 6], fill: u8) -> Img {
    affine_body(im, a, fill)
}
#[inline(always)]
fn affine_body(im: &Img, a: [f64; 6], fill: u8) -> Img {
    let (w, h, c) = (im.w as i64, im.h as i64, im.c);
    let mut px = vec![fill; im.px.len()];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as f64 + 0.5, y as f64 + 0.5);
            let xin = a[0].mul_add(xi, a[1] * yi) + a[2];
            let yin = a[3].mul_add(xi, a[4] * yi) + a[5];
            if xin < 0.0 || xin >= w as f64 || yin < 0.0 || yin >= h as f64 {
                continue;
            }
            let (xin, yin) = (xin - 0.5, yin - 0.5);
            let (fx, fy) = (xin.floor(), yin.floor());
            let (dx, dy) = (xin - fx, yin - fy);
            let (bx, by) = (fx as i64 - 1, fy as i64 - 1);
            for b in 0..c {
                let at = |r: i64, i: i64| im.px[(r * w + (bx + i).clamp(0, w - 1)) as usize * c + b] as f64;
                let line = |r: i64| cubic(at(r, 0), at(r, 1), at(r, 2), at(r, 3), dx);
                let mut v = [0.0; 4];
                v[0] = line(by.clamp(0, h - 1));
                for i in 1..4 {
                    let r = by + i as i64;
                    v[i] = if r >= 0 && r < h { line(r) } else { v[i - 1] }
                }
                let o = cubic(v[0], v[1], v[2], v[3], dy);
                px[(y * w + x) as usize * c + b] = if o <= 0.0 {
                    0
                } else if o >= 255.0 {
                    255
                } else {
                    o as u8
                };
            }
        }
    }
    Img { px, ..im.clone() }
}
fn round15(v: f64) -> f64 {
    format!("{v:.15}").parse().unwrap()
}
pub fn rotate_bicubic(im: &Img, degrees: f64) -> Img {
    let t = -(degrees.rem_euclid(360.0)).to_radians();
    let (cx, cy) = (im.w as f64 / 2.0, im.h as f64 / 2.0);
    let (a, b, d, e) = (round15(t.cos()), round15(t.sin()), round15(-t.sin()), round15(t.cos()));
    affine_bicubic(im, [a, b, a * -cx + b * -cy + 0.0 + cx, d, e, d * -cx + e * -cy + 0.0 + cy], 0)
}

fn box_radius(r: f32) -> f32 {
    let s2 = r * r / 3.0;
    let l = (((12.0 * s2 as f64 + 1.0).sqrt() as f32 as f64 - 1.0) / 2.0).floor() as f32;
    let mut a = (2.0 * l + 1.0) * (l * (l + 1.0) - 3.0 * s2);
    a /= 6.0 * (s2 - (l + 1.0) * (l + 1.0));
    l + a
}
fn box_line(line: &mut [u8], tmp: &mut [u8], fr: f32) {
    let r = fr as i64;
    let ww = ((1u32 << 24) as f32 / (fr * 2.0 + 1.0)) as u32;
    let fw = ((1u32 << 24) - (r as u32 * 2 + 1) * ww) / 2;
    let last = line.len() as i64 - 1;
    let at = |i: i64| line[i.clamp(0, last) as usize] as u32;
    let mut acc: u32 = (-r - 1..r).map(at).sum();
    for x in 0..=last {
        acc = acc + at(x + r) - at(x - r - 1);
        tmp[x as usize] = ((acc * ww + (at(x - r - 1) + at(x + r + 1)) * fw + (1 << 23)) >> 24) as u8;
    }
    line.copy_from_slice(tmp);
}
pub fn gaussian_blur_l(im: &Img, radius: f32) -> Img {
    let r = box_radius(radius);
    let mut out = im.clone();
    let mut t = vec![0; im.w];
    for row in out.px.chunks_exact_mut(im.w) {
        for _ in 0..3 {
            box_line(row, &mut t, r)
        }
    }
    let mut t = vec![0; im.h];
    for x in 0..im.w {
        let mut col: Vec<u8> = (0..im.h).map(|y| out.px[y * im.w + x]).collect();
        for _ in 0..3 {
            box_line(&mut col, &mut t, r)
        }
        for (y, v) in col.iter().enumerate() {
            out.px[y * im.w + x] = *v
        }
    }
    out
}
