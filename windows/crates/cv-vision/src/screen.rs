//! `screen.py`, the part that looks at pictures. `interpret` is in `cv_rules::screen`.

use cv_core::{Object, Result};

use crate::ocr::Ocr;
use crate::pillow::Img;

/// Extra signals from one 1920 by 1080 frame. Empty for games without a reader.
pub fn observe(frame: &Img, game: &str, ocr: &dyn Ocr) -> Result<Object> {
    todo!()
}
