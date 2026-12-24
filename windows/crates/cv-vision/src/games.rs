//! `games.py`, the part that looks at pictures. The rules are in `cv_rules::games`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread;

use cv_core::Result;
use cv_core::pytext::strip;

use crate::hud::{open, bright};
use crate::npz;
use crate::ocr::{self, Program, Tesseract};
use crate::pillow::{Filter, Img, resize, to_l};

const SAMPLES: usize = 15;
const MIN_FRAMES: usize = 9;
/// Frames are compared at this size, in cells of 6 by 6 pixels.
const W: usize = 384;
const H: usize = 216;
const CELL: usize = 6;
/// Values in one row: the horizontal and the vertical edges of each cell.
pub const VALUES: usize = 2 * (W / CELL) * (H / CELL);

struct Layouts {
    labels: Vec<String>,
    mean: Vec<f32>,
    /// One row for each label.
    weights: Vec<f32>,
    thresholds: Vec<f32>,
}

static LAYOUTS: LazyLock<Layouts> = LazyLock::new(|| {
    let file = npz::read(include_bytes!("../../../../src/clipvault/game_layouts.npz")).expect("shipped file");
    let find = |name| npz::find(&file, name).expect("shipped file");
    Layouts {
        labels: find("labels").text().to_vec(),
        mean: find("mean").floats().to_vec(),
        weights: find("weights").floats().to_vec(),
        thresholds: find("thresholds").floats().to_vec(),
    }
});

/// `feature`: edges that hold still while the picture moves, which is mostly interface.
///
/// Averaging signed gradients over time cancels the moving scene and keeps the HUD.
/// Row 0 covers the whole clip. Rows 1 to 3 cover each third, so a menu or loading
/// screen in one part cannot speak for the rest.
pub fn feature(frames: &[PathBuf]) -> Result<[Vec<f32>; 4]> {
    let count = frames.len().min(SAMPLES);
    let step = (frames.len() - 1) as f64 / (count - 1) as f64;
    // The first thirds take what is left over, as in numpy's array_split.
    let sizes: [usize; 3] = std::array::from_fn(|part| count / 3 + usize::from(part < count % 3));
    let mut sums = vec![vec![0f32; 2 * W * H]; 3];
    let (mut part, mut in_part) = (0, 0);
    for i in 0..count {
        let at = if i + 1 == count { frames.len() - 1 } else { (i as f64 * step) as usize };
        let gray = resize(&to_l(&open(&frames[at])?), W, H, Filter::Bicubic).px;
        let edge = |from: usize, to: usize| ((f32::from(gray[to]) - f32::from(gray[from])) / 64.0).clamp(-1.0, 1.0);
        if in_part == sizes[part] {
            (part, in_part) = (part + 1, 0);
        }
        in_part += 1;
        let (across, down) = sums[part].split_at_mut(W * H);
        for y in 0..H {
            for x in 0..W {
                let here = y * W + x;
                across[here] += edge(here, if x + 1 < W { here + 1 } else { here });
                down[here] += edge(here, if y + 1 < H { here + W } else { here });
            }
        }
    }
    let row = |still: &dyn Fn(usize) -> f32| -> Vec<f32> {
        let mut cells = vec![0f32; VALUES];
        for i in 0..2 * W * H {
            let (side, y, x) = (i / (W * H), i / W % H, i % W);
            cells[(side * (H / CELL) + y / CELL) * (W / CELL) + x / CELL] += still(i);
        }
        cells.iter().map(|sum| (sum / (CELL * CELL) as f32).sqrt()).collect()
    };
    let third = |part: usize| row(&|i| (sums[part][i] / sizes[part] as f32).abs());
    let whole = row(&|i| ((sums[0][i] + sums[1][i] + sums[2][i]) / count as f32).abs());
    Ok([whole, third(0), third(1), third(2)])
}

/// `decide`: the winning label's index and its score, or None if the evidence is weak.
///
/// The score is the lower of the absolute score and the lead over the runner-up.
/// Each title has its own threshold, set above every false vote seen in training.
pub fn decide(rows: &[Vec<f32>; 4]) -> Option<(usize, f32)> {
    if rows[0].iter().sum::<f32>() / (VALUES as f32) < 0.03 {
        return None; // Black or nearly blank footage has no layout.
    }
    let model = &*LAYOUTS;
    let scores = rows.each_ref().map(|row| -> Vec<f32> {
        let q: Vec<f32> = row.iter().zip(&model.mean).map(|(v, mean)| v - mean).collect();
        let length = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        let score = |weights: &[f32]| q.iter().zip(weights).map(|(v, weight)| v / length * weight).sum();
        model.weights.as_chunks::<VALUES>().0.iter().map(|weights| score(weights)).collect()
    });
    let total: Vec<f32> =
        (0..model.labels.len()).map(|i| scores[0][i] + (scores[1][i] + scores[2][i] + scores[3][i]) / 3.0).collect();
    let (top, best) = crate::pixels::argmax(total.iter().copied())?;
    let second = total.iter().enumerate().filter(|(i, _)| *i != top).map(|(_, v)| *v).fold(f32::MIN, f32::max);
    let agreeing = scores[1..].iter().filter(|s| crate::pixels::argmax(s.iter().copied()).is_some_and(|v| v.0 == top));
    (agreeing.count() >= 2).then_some((top, best.min(best - second)))
}

/// The game whose interface these frames show, or "" below its threshold or with
/// fewer than 9 frames. Always one of `cv_rules::games::LAYOUT_TITLES`.
pub fn visual_vote(frames: &[PathBuf]) -> Result<String> {
    if frames.len() < MIN_FRAMES {
        return Ok(String::new());
    }
    Ok(match decide(&feature(frames)?) {
        Some((top, score)) if score >= LAYOUTS.thresholds[top] => LAYOUTS.labels[top].clone(),
        _ => String::new(),
    })
}

/// Frames compared at most, so a long clip costs no more.
const LOOKED_AT: usize = 60;

/// Frames worth asking about: no blank ones, and a picture that stands still only once.
///
/// The same picture gives the same answer, so asking twice would count it twice.
pub fn distinct_frames(frames: &[PathBuf]) -> Vec<PathBuf> {
    let count = frames.len().min(LOOKED_AT);
    let (mut kept, mut last) = (vec![], None);
    for path in (0..count).map(|i| &frames[i * frames.len() / count]) {
        let Ok(small) = glance(path) else {
            kept.push(path.clone());
            continue;
        };
        let size = small.len() as f32;
        let mean = small.iter().sum::<f32>() / size;
        let spread = (small.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / size).sqrt();
        let moved = |last: &Vec<f32>| small.iter().zip(last).map(|(a, b)| (a - b).abs()).sum::<f32>() / size;
        if spread < 3.0 || last.as_ref().is_some_and(|last| moved(last) < 1.0) {
            continue;
        }
        kept.push(path.clone());
        last = Some(small);
    }
    kept
}

/// A frame as 64 by 36 grays. Pillow's `draft` reads a JPEG at a half, a quarter or an eighth first.
fn glance(path: &Path) -> Result<Vec<f32>> {
    let gray = to_l(&open(path)?);
    let part = [8, 4, 2, 1].into_iter().find(|part| gray.w / part >= 128 && gray.h / part >= 72).unwrap_or(1);
    let small = resize(&shrunk(gray, part), 64, 36, Filter::Bicubic);
    Ok(small.px.into_iter().map(f32::from).collect())
}

/// Each square of `part` by `part` pixels as one.
fn shrunk(gray: Img, part: usize) -> Img {
    if part == 1 {
        return gray;
    }
    let (w, h) = (gray.w / part, gray.h / part);
    let square = |i: usize| {
        let (x, y) = (i % w * part, i / w * part);
        let rows = (y..y + part).flat_map(|y| &gray.px[y * gray.w + x..][..part]);
        (rows.map(|v| usize::from(*v)).sum::<usize>() + part * part / 2) / (part * part)
    };
    Img { w, h, c: 1, px: (0..w * h).map(|i| square(i) as u8).collect() }
}

/// `_read_pages`: the text on full-size frames, as found and with only the bright lettering kept.
pub fn read_pages(stills: &[PathBuf]) -> Result<Vec<Vec<String>>> {
    if stills.is_empty() || ocr::path().is_none() {
        return Ok(vec![]);
    }
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, Vec<String>)>> {
        let mut pages = vec![];
        while let Some((i, still)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, stills.get(i)?))) {
            pages.push((i, read_page(still)?));
        }
        Ok(pages)
    };
    let found: Result<Vec<_>> = thread::scope(|scope| {
        let workers: Vec<_> = (0..stills.len().min(ocr::WORKERS)).map(|_| scope.spawn(work)).collect();
        workers.into_iter().map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    });
    match found {
        Ok(pages) => {
            let mut pages = pages.concat();
            pages.sort_by_key(|(i, _)| *i);
            Ok(pages.into_iter().map(|(_, page)| page).collect())
        }
        // The game stays unknown without them.
        Err(error) if error.is("SubprocessError") || error.is("OSError") => Ok(vec![]),
        Err(error) => Err(error),
    }
}

fn read_page(still: &Path) -> Result<Vec<String>> {
    let gray = to_l(&open(still)?);
    let reader = Tesseract { folder: still.parent().map(Path::to_path_buf) };
    let mut lines = vec![];
    for view in [gray.clone(), bright(gray)] {
        lines.extend(reader.pages(&[Arc::new(view)], 11)?.concat());
    }
    lines.retain(|line| !strip(line).is_empty());
    Ok(lines)
}
