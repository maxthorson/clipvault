//! `ocr.py`: local Tesseract calls. Starting the program costs more than reading a small crop.

use std::path::{Path, PathBuf};

use cv_core::Result;

use crate::pillow::Img;

/// Tesseract processes at a time.
pub const WORKERS: usize = 4;
/// Frames in flight. While all wait for text, their crops share processes.
pub const FRAMES: usize = 24;
/// Crops in one process.
pub const PAGES: usize = 8;

/// Anything that turns a crop into lines. `mode` is Tesseract's page mode, 6 in Python by default.
pub trait Ocr: Sync {
    fn read(&self, image: &Img, mode: u8) -> Result<Vec<String>>;
}

/// The program, or None if it is missing: `CLIPVAULT_TESSERACT`, then beside the engine, then PATH.
pub fn path() -> Option<PathBuf> {
    todo!()
}

/// `Reader`: reads crops for many threads at once, and an identical crop only once.
pub struct Reader;

impl Reader {
    /// Crops wait in `folder`, so they are removed with the frames.
    pub fn new(folder: Option<&Path>) -> Self {
        todo!()
    }

    /// Does the pixel work of a few frames at a time, which needs much memory.
    pub fn run<T>(&self, job: impl FnOnce() -> T) -> T {
        todo!()
    }
}

impl Ocr for Reader {
    fn read(&self, image: &Img, mode: u8) -> Result<Vec<String>> {
        todo!()
    }
}

/// One text for each label stacked on a sheet, including blank rows.
pub fn read_rows(sheet: &Img, height: usize, folder: Option<&Path>) -> Result<Vec<String>> {
    todo!()
}
