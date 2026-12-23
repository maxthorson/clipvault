//! `media.py`: everything done with ffmpeg and ffprobe.

use std::path::{Path, PathBuf};

use cv_core::{ProbeResult, Result};

/// Seconds between the frames of a clip.
pub const TIMELINE_SAMPLE_INTERVAL_SECONDS: f64 = 0.5;

/// Failures are `MediaError`, with what the tool printed in `detail`.
pub struct Media {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    /// Part of stored versions. Python's default is 512.
    pub frame_width: u32,
}

impl Media {
    /// The tools beside the engine, or those on PATH.
    pub fn new() -> Self {
        todo!()
    }

    pub fn probe(&self, path: &Path) -> Result<ProbeResult> {
        todo!()
    }

    pub fn extract_frames(&self, path: &Path, folder: &Path, duration: f64) -> Result<Vec<PathBuf>> {
        todo!()
    }

    pub fn extract_audio(&self, path: &Path, folder: &Path, streams: usize) -> Result<Vec<PathBuf>> {
        todo!()
    }

    pub fn extract_thumbnail(&self, path: &Path, output: &Path, duration: f64) -> Result<PathBuf> {
        todo!()
    }

    pub fn plays_as_is(&self, path: &Path) -> Result<bool> {
        todo!()
    }

    /// A copy the player can open, with the same streams.
    pub fn rewrap(&self, path: &Path, output: &Path) -> Result<PathBuf> {
        todo!()
    }
}

impl Default for Media {
    fn default() -> Self {
        Self::new()
    }
}
