//! What Python's `pathlib` does and Rust's `std::path` does differently.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// `Path.resolve()`: follows links and works for a path that does not exist yet.
pub fn resolve(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut missing = Vec::new();
    let mut known = path.as_path();
    loop {
        if let Ok(found) = known.canonicalize() {
            let mut found = plain(found);
            for name in missing.iter().rev() {
                // Below a folder that is not there, `..` can only be taken literally.
                if *name == ".." { found.pop(); } else { found.push(name); }
            }
            return found;
        }
        let Some(parent) = known.parent() else { return path };
        missing.push(known.components().next_back().map_or_else(Default::default, |c| c.as_os_str()));
        known = parent;
    }
}

/// Windows answers `\\?\C:\Clips`. Python stores and shows `C:\Clips`, and so must every row here.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(without_prefix) {
        Some(text) => text.into(),
        None => path,
    }
}

fn without_prefix(text: &str) -> Option<String> {
    let rest = text.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    // A longer path needs the prefix to be opened at all.
    (rest.as_bytes().get(1) == Some(&b':') && rest.encode_utf16().count() < 260).then(|| rest.to_string())
}

/// `Path.expanduser()` for the current user.
pub fn expand(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), std::env::home_dir()) {
        (Ok(rest), Some(home)) if rest.as_os_str().is_empty() => home,
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

/// `path.name`
pub fn name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `path.suffix.lower()`: `.mp4`, or nothing.
pub fn suffix(path: &Path) -> String {
    path.extension().filter(|e| !e.is_empty()).map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

/// `stat.st_mtime`. The last digit matters: a different time marks a clip as changed.
pub fn seconds(time: SystemTime) -> f64 {
    let (whole, nanos) = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => (after.as_secs() as i64, after.subsec_nanos()),
        Err(before) => match before.duration() {
            d if d.subsec_nanos() == 0 => (-(d.as_secs() as i64), 0),
            d => (-(d.as_secs() as i64) - 1, 1_000_000_000 - d.subsec_nanos()),
        },
    };
    whole as f64 + 1e-9 * f64::from(nanos)
}

pub fn modified(data: &std::fs::Metadata) -> f64 {
    data.modified().map(seconds).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_prefixes_never_reach_the_database() {
        for (long, short) in [
            (r"\\?\C:\Clips\a.mp4", Some(r"C:\Clips\a.mp4")),
            (r"\\?\UNC\server\share\a.mp4", Some(r"\\server\share\a.mp4")),
            (r"\\?\Volume{0}\a.mp4", None),
            (r"C:\Clips\a.mp4", None),
        ] {
            assert_eq!(without_prefix(long).as_deref(), short, "{long}");
        }
        assert_eq!(without_prefix(&format!(r"\\?\C:\{}", "a".repeat(300))), None);
    }

    #[test]
    fn a_path_that_is_not_there_still_resolves() {
        let folder = tempfile::tempdir().unwrap();
        let real = resolve(folder.path());
        assert_eq!(resolve(&folder.path().join("a").join("b.mp4")), real.join("a").join("b.mp4"));
        assert_eq!(resolve(&real), real);
    }

    #[test]
    fn names_and_suffixes() {
        assert_eq!(suffix(Path::new("a/B.MP4")), ".mp4");
        assert_eq!(suffix(Path::new(".mp4")), "");
        assert_eq!(name(Path::new("a/B.MP4")), "B.MP4");
    }
}
