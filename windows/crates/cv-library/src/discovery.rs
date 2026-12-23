//! `discovery.py`: finds clips on disk once they have stopped growing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cv_core::Result;

use crate::Storage;

/// Shared by the monitor and the server, so it does its own locking.
pub struct DiscoveryService;

impl DiscoveryService {
    /// Python's default is 30 stable seconds.
    pub fn new(storage: Arc<Storage>, stable_seconds: f64) -> Self {
        todo!()
    }

    /// Sorted as Python sorts paths, by their parts.
    pub fn find_videos(&self, root: &Path) -> Result<Vec<PathBuf>> {
        todo!()
    }

    /// Job ids of new clips. `now` is in seconds from any fixed moment, None for the clock.
    pub fn scan(&self, root: &Path, assume_stable: bool, now: Option<f64>) -> Result<Vec<i64>> {
        todo!()
    }

    /// Job ids of exactly these files, including ones already known.
    pub fn scan_files(&self, paths: &[PathBuf], assume_stable: bool, now: Option<f64>) -> Result<Vec<i64>> {
        todo!()
    }

    /// What the last folder scan could not add.
    pub fn notices(&self) -> Vec<String> {
        todo!()
    }
}

/// The formats the app may offer, for `handshake`.
pub fn formats() -> Vec<String> {
    todo!()
}
