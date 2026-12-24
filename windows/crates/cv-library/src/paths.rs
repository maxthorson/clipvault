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
    parts(path).pop().filter(|name| name != "/").unwrap_or_default()
}

/// `path.stem` and `path.suffix`: `clip` and `.MP4`. Leading dots belong to the name.
pub fn split(path: &Path) -> (String, String) {
    let name = name(path);
    match name.rfind('.') {
        Some(at) if name[..at].contains(|c| c != '.') => (name[..at].into(), name[at..].into()),
        _ => (name, String::new()),
    }
}

/// `path.suffix.lower()`
pub fn suffix(path: &Path) -> String {
    split(path).1.to_lowercase()
}

/// `path.parts` with one kind of slash and "/" for the drive, so the folder rules
/// written for a Mac also read `C:\Users\...`, `\\server\share\...` and `C:/Users/...`.
pub fn parts(path: &Path) -> Vec<String> {
    let mut text = path.to_string_lossy().into_owned();
    let bytes = text.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    if drive || text.starts_with(r"\\") || cfg!(windows) {
        text = text.replace('\\', "/");
        if let Some(rest) = text.strip_prefix("//?/").or_else(|| text.strip_prefix("//./")) {
            text = rest.strip_prefix("UNC/").map_or(rest.into(), |share| format!("//{share}"));
        }
        if let Some(rest) = text.strip_prefix("//") {
            text = rest.split_once('/').map_or_else(|| "/".into(), |(_, share)| format!("/{share}"));
        } else if text.get(1..2) == Some(":") {
            text = text[2..].into();
        }
    }
    let root = text.starts_with('/').then(|| "/".to_string());
    root.into_iter().chain(text.split('/').filter(|part| !matches!(*part, "" | ".")).map(Into::into)).collect()
}

/// Sorts paths as Python does: by their parts, and on Windows without regard to case.
pub fn order(path: &Path) -> Vec<String> {
    let parts = path.components().map(|part| part.as_os_str().to_string_lossy());
    parts.map(|part| if cfg!(windows) { part.to_lowercase() } else { part.into_owned() }).collect()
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
    fn folders_read_the_same_on_every_system() {
        for path in [
            r"/Clips/Medal/a.mp4",
            r"C:\Clips\Medal\a.mp4",
            r"d:/Clips/Medal/a.mp4",
            r"\\?\C:\Clips\Medal\a.mp4",
            r"\\server\Clips\Medal\a.mp4",
            r"\\?\UNC\server\Clips\Medal\a.mp4",
        ] {
            assert_eq!(parts(Path::new(path)), ["/", "Clips", "Medal", "a.mp4"], "{path}");
        }
        assert_eq!(parts(Path::new("Clips/./a.mp4")), ["Clips", "a.mp4"]);
    }

    #[test]
    fn names_and_suffixes() {
        assert_eq!(suffix(Path::new("a/B.MP4")), ".mp4");
        assert_eq!(suffix(Path::new(".mp4")), "");
        assert_eq!(split(Path::new("a.b.")), ("a.b".into(), ".".into()));
        assert_eq!(name(Path::new("a/B.MP4")), "B.MP4");
    }
}
