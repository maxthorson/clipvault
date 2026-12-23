//! `fingerprint.py`: names a file by its size and edges, so a moved clip is still known.

use std::path::Path;

use cv_core::Result;

/// `sha256-edge-1m-v1:<hex>`
pub fn fingerprint_file(path: &Path) -> Result<String> {
    todo!()
}
