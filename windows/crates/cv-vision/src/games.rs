//! `games.py`, the part that looks at pictures. The rules are in `cv_rules::games`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use cv_core::Result;
use cv_core::pytext::strip;

use crate::hud::{bright, open};
use crate::ocr::{self, Program, Tesseract};
use crate::pillow::{Filter, Img, resize, to_l};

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

/// Below this a picture shows about one shade.
pub const CLEAR_PICTURE: f64 = 8.0;

/// `picture_detail`: how much a picture shows, or 0 if it cannot be read.
pub fn picture_detail(path: &Path) -> f64 {
    let Ok(picture) = open(path) else { return 0.0 };
    let small = resize(&to_l(&picture), 64, 36, Filter::Bicubic);
    let size = small.px.len() as f64;
    let sum = |value: fn(f64) -> f64| small.px.iter().map(|v| value(f64::from(*v))).sum::<f64>();
    let spread = (sum(|v| v * v) - sum(|v| v).powi(2) / size) / size;
    spread.max(0.0).sqrt().max(0.01)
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
        while let Some((i, still)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, stills.get(i)?)))
        {
            pages.push((i, read_page(still)?));
        }
        Ok(pages)
    };
    let found: Result<Vec<_>> = thread::scope(|scope| {
        let workers: Vec<_> = (0..stills.len().min(ocr::WORKERS)).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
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
