//! `fingerprint.py`: names a file by its size and edges, so a moved clip is still known.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use cv_core::{EngineError, Result};
use sha2::{Digest, Sha256};

pub const FINGERPRINT_VERSION: &str = "sha256-edge-1m-v1";
const CHUNK: u64 = 1024 * 1024;

/// `sha256-edge-1m-v1:<hex>`
pub fn fingerprint_file(path: &Path) -> Result<String> {
    read(path).map_err(|error| EngineError::file(&error, path))
}

fn read(path: &Path) -> std::io::Result<String> {
    let size = std::fs::metadata(path)?.len();
    let mut digest = Sha256::new();
    digest.update(FINGERPRINT_VERSION);
    digest.update(size.to_string());
    let mut source = File::open(path)?;
    let mut edge = Vec::new();
    source.by_ref().take(CHUNK).read_to_end(&mut edge)?;
    digest.update(&edge);
    if size > CHUNK * 2 {
        source.seek(SeekFrom::End(-(CHUNK as i64)))?;
        edge.clear();
        source.take(CHUNK).read_to_end(&mut edge)?;
        digest.update(&edge);
    }
    let hex: String = digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{FINGERPRINT_VERSION}:{hex}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_size_and_the_edges_count() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("clip.mp4");
        let mut content = vec![7u8; 3 * CHUNK as usize];
        std::fs::write(&path, &content).unwrap();
        let first = fingerprint_file(&path).unwrap();
        content[CHUNK as usize + 10] = 8;
        std::fs::write(&path, &content).unwrap();
        assert_eq!(fingerprint_file(&path).unwrap(), first);
        *content.last_mut().unwrap() = 8;
        std::fs::write(&path, &content).unwrap();
        assert_ne!(fingerprint_file(&path).unwrap(), first);
    }

    #[test]
    fn a_missing_file_reads_like_python() {
        let error = fingerprint_file(Path::new("/no such folder/a.mp4")).unwrap_err();
        assert_eq!(error.code, "FileNotFoundError");
    }
}
