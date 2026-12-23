//! `hud.py`, the part that looks at pictures. The rules are in `cv_rules::hud`.

use std::path::{Path, PathBuf};

use cv_core::pytext::Counter;
use cv_core::{Cancel, ClipEvidence, Object, Result, Sample};
use cv_rules::hud;

use crate::ocr::Ocr;
use crate::pillow::Img;

/// `_load`: a frame as 1920 by 1080 RGB.
pub fn load_frame(path: &Path) -> Result<Img> {
    todo!()
}

/// `_observe`: what one frame shows. The picture is the 675 by 54 location label in Valorant.
/// `panel` is true for the frames whose side panels are read too.
pub fn observe(frame: &Img, game: &str, ocr: &dyn Ocr, panel: bool) -> Result<(Vec<String>, Object, Option<Img>)> {
    todo!()
}

/// Reads all frames, which are half a second apart. The counter holds the location
/// labels in the order they were first seen.
pub fn collect(frames: &[PathBuf], game: &str, cancel: &dyn Cancel) -> Result<(Vec<Sample>, Counter<String>)> {
    todo!()
}

/// `hud.scan`: collect, interpret, and keep the lines that were read as `raw`.
/// Python's default interval is 3.
pub fn scan(
    frames: &[PathBuf],
    game: &str,
    cancel: &dyn Cancel,
    segments: &[ClipEvidence],
    interval: f64,
) -> Result<Object> {
    let (samples, callouts) = collect(frames, game, cancel)?;
    let mut facts = hud::analyze(&samples, game, Some(&callouts), segments, interval);
    facts.insert("raw".into(), hud::pack(&samples));
    Ok(facts)
}
