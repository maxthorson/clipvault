//! `model_downloads.py`, for the files the Windows engine uses.

use std::path::{Path, PathBuf};

use cv_core::{Json, Result};

/// Proof that the person agreed to this download. Only the server makes one,
/// from a `downloadModels` message.
pub struct Consent(pub(crate) ());

/// Failures are `ModelDownloadError`, `OfflineModelError` or `InsufficientDiskSpace`.
pub struct Downloads {
    pub folder: PathBuf,
}

impl Downloads {
    pub fn new(folder: &Path) -> Self {
        Self { folder: folder.to_path_buf() }
    }

    /// The state of every model, for `getModelStatus`.
    pub fn status(&self) -> Result<Vec<Json>> {
        todo!()
    }

    /// What a download would fetch, and whether it fits. No keys means every model.
    pub fn plan(&self, keys: &[&str]) -> Result<Vec<Json>> {
        todo!()
    }

    pub fn run(&self, keys: &[&str], consent: Consent, progress: &dyn Fn(Json)) -> Result<Vec<Json>> {
        todo!()
    }

    /// Where a finished model is. Fails if it is not there.
    pub fn local_path(&self, key: &str) -> Result<PathBuf> {
        todo!()
    }
}
