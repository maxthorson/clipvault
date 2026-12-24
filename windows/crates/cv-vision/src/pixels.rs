//! The numpy steps that several readers share.

use crate::pillow::Img;

/// The colors of a picture, row by row.
pub fn colors(im: &Img) -> impl ExactSizeIterator<Item = [i32; 3]> + '_ {
    im.px.as_chunks::<3>().0.iter().map(|p| p.map(i32::from))
}

pub fn lowest(p: [i32; 3]) -> i32 {
    p[0].min(p[1]).min(p[2])
}

pub fn highest(p: [i32; 3]) -> i32 {
    p[0].max(p[1]).max(p[2])
}

/// A yes or no for every pixel of a crop.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub on: Vec<bool>,
}

impl Mask {
    pub fn new(im: &Img, test: impl Fn([i32; 3]) -> bool) -> Self {
        Self { w: im.w, h: im.h, on: colors(im).map(test).collect() }
    }

    pub fn row(&self, y: usize) -> &[bool] {
        &self.on[y * self.w..(y + 1) * self.w]
    }

    /// How many pixels are set in these rows and columns.
    pub fn count(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> usize {
        (y0..y1).map(|y| self.row(y)[x0..x1].iter().filter(|v| **v).count()).sum()
    }

    /// `mask[y0:y1, x0:x1].mean()`
    pub fn share(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
        self.count(x0, y0, x1, y1) as f64 / ((x1 - x0) * (y1 - y0)) as f64
    }

    pub fn total(&self) -> usize {
        self.on.iter().filter(|v| **v).count()
    }

    /// `mask[y0:y1].sum(axis=0)`
    pub fn columns(&self, y0: usize, y1: usize) -> Vec<i32> {
        let mut sums = vec![0; self.w];
        for y in y0..y1 {
            self.row(y).iter().zip(&mut sums).for_each(|(v, sum)| *sum += i32::from(*v));
        }
        sums
    }

    /// Set pixels as black on white.
    pub fn page(&self) -> Img {
        Img { w: self.w, h: self.h, c: 1, px: self.on.iter().map(|v| if *v { 0 } else { 255 }).collect() }
    }
}

/// How many pixels are set in each column of every window of one height.
pub struct Windows {
    pub w: usize,
    /// How many windows there are, one for each line at which one can start.
    pub h: usize,
    pub n: Vec<i32>,
}

impl Windows {
    pub fn new(mask: &Mask, height: usize) -> Self {
        let mut sums = mask.columns(0, height);
        let h = mask.h + 1 - height;
        let mut n = Vec::with_capacity(h * mask.w);
        n.extend(&sums);
        for y in 1..h {
            for ((sum, old), new) in sums.iter_mut().zip(mask.row(y - 1)).zip(mask.row(y + height - 1)) {
                *sum += i32::from(*new) - i32::from(*old);
            }
            n.extend(&sums);
        }
        Self { w: mask.w, h, n }
    }

    pub fn row(&self, y: usize) -> &[i32] {
        &self.n[y * self.w..(y + 1) * self.w]
    }

    /// The sum of every window.
    pub fn totals(&self) -> Vec<i32> {
        self.n.chunks_exact(self.w).map(|row| row.iter().sum()).collect()
    }
}

/// `np.flatnonzero`
pub fn places<T>(items: &[T], test: impl Fn(&T) -> bool) -> Vec<usize> {
    items.iter().enumerate().filter(|(_, v)| test(v)).map(|(i, _)| i).collect()
}

/// Splits rising numbers wherever the next is more than `gap` away.
pub fn runs(places: &[usize], gap: usize) -> impl Iterator<Item = &[usize]> {
    places.chunk_by(move |a, b| b - a <= gap)
}

/// `argmax`: the first of equals.
pub fn argmax<T: PartialOrd + Copy>(items: impl IntoIterator<Item = T>) -> Option<(usize, T)> {
    items.into_iter().enumerate().reduce(|best, next| if next.1 > best.1 { next } else { best })
}

/// `np.median` of whole numbers, which is the mean of the two in the middle.
pub fn median<T: Ord + Copy + Into<i64>>(mut items: Vec<T>) -> f64 {
    let middle = items.len() / 2;
    let odd = items.len() % 2 == 1;
    let (below, high, _) = items.select_nth_unstable(middle);
    let high: i64 = (*high).into();
    if odd {
        return high as f64;
    }
    let low: i64 = (*below.iter().max().expect("a median needs values")).into();
    (low + high) as f64 / 2.0
}

/// `std()` of whole numbers.
pub fn deviation(items: impl ExactSizeIterator<Item = i32>) -> f64 {
    let n = items.len() as f64;
    let (sum, squares) = items.fold((0i64, 0i64), |(s, q), v| (s + i64::from(v), q + i64::from(v) * i64::from(v)));
    let mean = sum as f64 / n;
    (squares as f64 / n - mean * mean).max(0.0).sqrt()
}

/// Shapes of one size to look for, each with mean 0.
pub struct Marks {
    pub w: usize,
    pub h: usize,
    pub shapes: Vec<Vec<f32>>,
}

impl Marks {
    /// Takes away the mean, so that only the pattern counts and not the brightness.
    pub fn centered(w: usize, h: usize, shapes: impl IntoIterator<Item = Vec<f32>>) -> Self {
        let shapes = shapes.into_iter().map(|shape| {
            let mean = shape.iter().map(|v| f64::from(*v)).sum::<f64>() / shape.len() as f64;
            shape.iter().map(|v| (f64::from(*v) - mean) as f32).collect()
        });
        Self { w, h, shapes: shapes.collect() }
    }

    /// Also gives every shape the length 1.
    pub fn normalized(w: usize, h: usize, shapes: impl IntoIterator<Item = Vec<f32>>) -> Self {
        let mut marks = Self::centered(w, h, shapes);
        for shape in &mut marks.shapes {
            let length = shape.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
            shape.iter_mut().for_each(|v| *v = (f64::from(*v) / length) as f32);
        }
        marks
    }
}

/// The score of every shape at every position, ordered by shape, row and column.
pub struct Scores {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Scores {
    pub fn at(&self, shape: usize, y: usize, x: usize) -> f32 {
        self.v[(shape * self.h + y) * self.w + x]
    }
}

/// Compares the shapes with each patch of a gray picture. `score` gets the product of
/// the two, with the patch's mean removed, and the length of the patch.
pub fn compare(panel: &Img, marks: &Marks, score: impl Fn(f32, f32) -> f32) -> Scores {
    let (w, h) = (panel.w + 1 - marks.w, panel.h + 1 - marks.h);
    let row = |y: usize| &panel.px[y * panel.w..(y + 1) * panel.w];
    // Whole numbers, so the length of a patch is exact until its root is taken.
    let mut lengths = Vec::with_capacity(w * h);
    let mut sums = vec![[0u32; 2]; panel.w];
    for y in 0..panel.h {
        for (sum, p) in sums.iter_mut().zip(row(y)) {
            sum[0] += u32::from(*p);
            sum[1] += u32::from(*p) * u32::from(*p);
        }
        if y + 1 < marks.h {
            continue;
        }
        let mut patch = [0i64; 2];
        for (x, sum) in sums.iter().enumerate() {
            patch = [patch[0] + i64::from(sum[0]), patch[1] + i64::from(sum[1])];
            if x + 1 >= marks.w {
                let area = (marks.w * marks.h) as i64;
                lengths.push(((area * patch[1] - patch[0] * patch[0]) as f64 / area as f64).sqrt() as f32);
                let left = sums[x + 1 - marks.w];
                patch = [patch[0] - i64::from(left[0]), patch[1] - i64::from(left[1])];
            }
        }
        for (sum, p) in sums.iter_mut().zip(row(y + 1 - marks.h)) {
            sum[0] -= u32::from(*p);
            sum[1] -= u32::from(*p) * u32::from(*p);
        }
    }
    let values: Vec<f32> = panel.px.iter().map(|p| f32::from(*p)).collect();
    let mut v = vec![0f32; marks.shapes.len() * w * h];
    for (shape, out) in marks.shapes.iter().zip(v.chunks_exact_mut(w * h)) {
        for (y, out) in out.chunks_exact_mut(w).enumerate() {
            for (j, line) in shape.chunks_exact(marks.w).enumerate() {
                let values = &values[(y + j) * panel.w..(y + j + 1) * panel.w];
                for (i, mark) in line.iter().enumerate() {
                    out.iter_mut().zip(&values[i..]).for_each(|(sum, value)| *sum += mark * value);
                }
            }
        }
        out.iter_mut().zip(&lengths).for_each(|(sum, length)| *sum = score(*sum, *length));
    }
    Scores { w, h, v }
}
