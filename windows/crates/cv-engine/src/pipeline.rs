//! `pipeline.py`: takes one clip through every stage and keeps each stage's result.

use cv_core::{Cancel, Json, Object, Result};
use cv_library::{Logbook, Storage};

use crate::media::Media;
use crate::providers::Providers;

/// Frames in one question to the vision model.
pub const VISION_CHUNK_SIZE: usize = 6;
pub const SYNTHESIS_VERSION: &str = "synthesis-v7-context";
pub const PROBE_VERSION: &str = "media-v3:";

pub struct IndexEngine<'a> {
    pub storage: &'a Storage,
    pub media: &'a Media,
    pub providers: &'a Providers,
    pub progress: &'a (dyn Fn(Json) + Sync),
    pub cancel: &'a dyn Cancel,
    pub log: &'a Logbook,
}

impl IndexEngine<'_> {
    /// Returns the job as stored. A clip that fails is reported in the job, not as an error.
    pub fn run_job(&self, job: i64) -> Result<Object> {
        todo!()
    }

    /// Every queued job, and those whose failure may pass.
    pub fn run_queued(&self) -> Result<Vec<Object>> {
        todo!()
    }
}
