//! `discovery.py`: finds clips on disk once they have stopped growing.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

use cv_core::{EngineError, Result};

use crate::fingerprint::{FINGERPRINT_VERSION, fingerprint_file};
use crate::storage::rows;
use crate::{Storage, paths, recorders};

const SKIP_DIRECTORIES: [&str; 6] =
    ["thumbs", "thumbnail", "thumbnails", ".recycle", "$recycle.bin", "system volume information"];
const FORMATS: [&str; 7] = ["MP4", "MOV", "M4V", "MKV", "WebM", "FLV", "TS"];
/// These can be read while they are still being written, so half a clip looks whole.
const STREAMED: [&str; 4] = [".mkv", ".webm", ".flv", ".ts"];
const STEAM_PIECES: [&str; 2] = [".mpd", ".m4s"];

/// The formats the app may offer, for `handshake`.
pub fn formats() -> Vec<String> {
    FORMATS.map(String::from).to_vec()
}

fn supported(suffix: &str) -> bool {
    FORMATS.iter().any(|name| suffix.strip_prefix('.') == Some(&name.to_lowercase()))
}

fn is_video(path: &Path) -> bool {
    let suffix = paths::suffix(path);
    if suffix != ".ts" {
        return supported(&suffix);
    }
    // TypeScript shares this extension. A transport stream repeats 0x47 every 188 bytes.
    let mut head = Vec::new();
    File::open(path).and_then(|source| source.take(189).read_to_end(&mut head)).is_ok()
        && head.len() == 189
        && head[0] == 0x47
        && head[188] == 0x47
}

fn in_skipped_folder(path: &Path) -> bool {
    path.components().any(|part| SKIP_DIRECTORIES.contains(&part.as_os_str().to_string_lossy().to_lowercase().as_str()))
}

fn is_clip(path: &Path) -> bool {
    supported(&paths::suffix(path)) && path.is_file() && !recorders::skipped(path) && is_video(path)
}

/// `root.rglob("*")` until `visit` returns false. Links to folders are listed but not entered,
/// and a folder that cannot be read is passed over.
fn walk(root: &Path, visit: &mut impl FnMut(PathBuf) -> bool) -> bool {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let path = entry.path();
        if !visit(path.clone()) || (folder && !walk(&path, visit)) {
            return false;
        }
    }
    true
}

/// Whether a folder scan would find anything. It stops at the first clip.
pub(crate) fn holds_video(root: &Path) -> bool {
    !walk(root, &mut |path| in_skipped_folder(&path) || !is_clip(&path))
}

struct Observation {
    size: u64,
    mtime: f64,
    unchanged_since: f64,
}

/// Shared by the monitor and the server, so it does its own locking.
pub struct DiscoveryService {
    storage: Arc<Storage>,
    stable_seconds: f64,
    started: Instant,
    observations: Mutex<HashMap<PathBuf, Observation>>,
    notices: Mutex<Vec<String>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl DiscoveryService {
    /// Python's default is 30 stable seconds.
    pub fn new(storage: Arc<Storage>, stable_seconds: f64) -> Self {
        let (observations, notices) = Default::default();
        Self { storage, stable_seconds, started: Instant::now(), observations, notices }
    }

    /// Sorted as Python sorts paths, by their parts.
    pub fn find_videos(&self, root: &Path) -> Result<Vec<PathBuf>> {
        if !root.is_dir() {
            return Err(EngineError::value(format!("clip folder does not exist: {}", root.display())));
        }
        let mut results = Vec::new();
        let mut steam = 0;
        walk(root, &mut |path| {
            if in_skipped_folder(&path) {
            } else if paths::name(&path) == "session.mpd" {
                steam += 1;
            } else if is_clip(&path) {
                results.push(path);
            }
            true
        });
        *lock(&self.notices) = if steam > 0 { vec![recorders::steam_notice(steam)] } else { vec![] };
        results.sort_by_cached_key(|path| paths::order(path));
        Ok(results)
    }

    /// Job ids of new clips. `now` is in seconds from any fixed moment, None for the clock.
    pub fn scan(&self, root: &Path, assume_stable: bool, now: Option<f64>) -> Result<Vec<i64>> {
        let present = self.find_videos(root)?;
        let known = self.known_files(root)?;
        let new: Vec<PathBuf> = present.iter().filter(|path| !known.contains(*path)).cloned().collect();
        let jobs = self.scan_paths(&new, assume_stable, now, false)?;
        let present: HashSet<PathBuf> = present.into_iter().collect();
        lock(&self.observations).retain(|path, _| present.contains(path));
        Ok(jobs)
    }

    /// Files the library already holds exactly as they are now.
    ///
    /// The folder is checked every few seconds. Fingerprinting every clip each time
    /// keeps an external drive busy, and the app waits behind it.
    fn known_files(&self, root: &Path) -> Result<HashSet<PathBuf>> {
        let base = paths::resolve(root);
        let sql = "SELECT c.filepath,c.size,c.mtime FROM clips c JOIN jobs j ON j.clip_id=c.id
            WHERE c.availability='available' AND j.state!='unavailable' AND c.fingerprint LIKE ?";
        let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
        let current = format!("{FINGERPRINT_VERSION}:%");
        let stored: Vec<(String, Option<i64>, Option<f64>)> = rows(&self.storage.connect()?, sql, [current], read)?;
        let same = |(name, size, mtime): (String, Option<i64>, Option<f64>)| {
            let path = root.join(Path::new(&name).strip_prefix(&base).ok()?);
            let data = std::fs::metadata(&path).ok()?;
            (size == Some(data.len() as i64) && mtime == Some(paths::modified(&data))).then_some(path)
        };
        Ok(stored.into_iter().filter_map(same).collect())
    }

    /// Job ids of exactly these files, including ones already known, so that a
    /// selection can run through the resumable pipeline again.
    pub fn scan_files(&self, files: &[PathBuf], assume_stable: bool, now: Option<f64>) -> Result<Vec<i64>> {
        let mut unique: Vec<PathBuf> = files.iter().map(|path| paths::resolve(&paths::expand(path))).collect();
        unique.sort_by_cached_key(|path| paths::order(path));
        unique.dedup();
        if unique.is_empty() {
            return Err(EngineError::value("choose at least one video clip"));
        }
        for path in &unique {
            let shown = path.display();
            if !path.is_file() {
                return Err(EngineError::value(format!("clip does not exist: {shown}")));
            }
            if STEAM_PIECES.contains(&paths::suffix(path).as_str()) {
                let help = recorders::STEAM_HELP;
                return Err(EngineError::value(format!("Steam recordings come in pieces. {help}")));
            }
            if !is_video(path) {
                let mut known = FORMATS.map(|name| format!(".{}", name.to_lowercase()));
                known.sort();
                let known = known.join(", ");
                return Err(EngineError::value(format!("clip format is not supported ({known}): {shown}")));
            }
            if in_skipped_folder(path) {
                return Err(EngineError::value(format!("clip is inside a skipped directory: {shown}")));
            }
        }
        // A whole Medal folder can be selected at once, sound files included.
        unique.retain(|path| !recorders::sound_only(path));
        if unique.is_empty() {
            return Err(EngineError::value("these files only hold a clip's sound. Choose the clip itself"));
        }
        self.scan_paths(&unique, assume_stable, now, true)
    }

    fn scan_paths(&self, files: &[PathBuf], assume_stable: bool, now: Option<f64>, chosen: bool) -> Result<Vec<i64>> {
        let now = now.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let mut jobs = Vec::new();
        let (mut growing, mut unread) = (0, 0);
        for path in files {
            let data = match std::fs::metadata(path) {
                Ok(data) => data,
                Err(error) if chosen => return Err(EngineError::file(&error, path)),
                Err(_) => {
                    unread += 1;
                    continue;
                }
            };
            let (size, mtime) = (data.len(), paths::modified(&data));
            let age = paths::seconds(SystemTime::now()) - mtime;
            if !chosen && STREAMED.contains(&paths::suffix(path).as_str()) && (0.0..self.stable_seconds).contains(&age) {
                growing += 1;
                continue;
            }
            let since = {
                let mut observations = lock(&self.observations);
                match observations.get(path) {
                    Some(seen) if seen.size == size && seen.mtime == mtime => Some(seen.unchanged_since),
                    _ => {
                        observations.insert(path.clone(), Observation { size, mtime, unchanged_since: now });
                        None
                    }
                }
            };
            if !assume_stable && since.is_none_or(|since| now - since < self.stable_seconds) {
                continue;
            }
            let found = fingerprint_file(path).and_then(|print| self.storage.discover_clip(path, &print, true));
            match found {
                Ok((_, job, fresh)) if fresh || chosen => jobs.push(job),
                Ok(_) => {}
                // One bad file must not hide the others.
                Err(error) if !chosen && (error.is("OSError") || error.is("IntegrityError")) => unread += 1,
                Err(error) => return Err(error),
            }
        }
        if growing > 0 {
            let kind = if growing == 1 { "1 recording is".into() } else { format!("{growing} recordings are") };
            lock(&self.notices).push(format!("{kind} still being saved. Scan again in a minute."));
        }
        if unread > 0 {
            let kind = if unread == 1 { "1 file".into() } else { format!("{unread} files") };
            lock(&self.notices).push(format!("{kind} could not be read. Check the drive, then scan again."));
        }
        Ok(jobs)
    }

    /// What the last folder scan could not add.
    pub fn notices(&self) -> Vec<String> {
        lock(&self.notices).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    type Entry = (i64, String, String, String);

    /// A clip that is already in the library, and a later copy of the same file.
    struct Copies {
        _folder: tempfile::TempDir,
        library: PathBuf,
        original: PathBuf,
        copy: PathBuf,
        discovery: DiscoveryService,
    }

    impl Copies {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let library = paths::resolve(folder.path()).join("library");
            fs::create_dir(&library).unwrap();
            let (original, copy) = (library.join("original.mp4"), library.join("a-copy.mp4"));
            fs::write(&original, b"made-up video").unwrap();
            let storage = Arc::new(Storage::open(&folder.path().join("data")).unwrap());
            let discovery = DiscoveryService::new(storage, 30.0);
            assert_eq!(discovery.scan(&library, true, None).unwrap().len(), 1);
            fs::write(&copy, b"made-up video").unwrap();
            let earlier = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
            fs::File::options().write(true).open(&copy).unwrap().set_modified(earlier).unwrap();
            Self { _folder: folder, library, original, copy, discovery }
        }

        fn scan(&self) {
            assert!(self.discovery.scan(&self.library, true, None).unwrap().is_empty());
        }

        fn entry(&self) -> Entry {
            let sql = "SELECT id,filepath,filename,availability FROM clips";
            let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
            let mut found: Vec<Entry> = rows(&self.discovery.storage.connect().unwrap(), sql, [], read).unwrap();
            assert_eq!(found.len(), 1); // Two copies of one file are still one clip.
            found.remove(0)
        }
    }

    fn at(clip: i64, path: &Path) -> Entry {
        (clip, path.to_string_lossy().into_owned(), paths::name(path), "available".into())
    }

    #[test]
    fn repeated_scans_keep_the_first_of_two_identical_files() {
        let copies = Copies::new();
        let before = copies.entry();
        assert_eq!(before, at(before.0, &copies.original));
        for _ in 0..4 {
            copies.scan();
            assert_eq!(copies.entry().2, "original.mp4");
        }
        assert_eq!(copies.entry(), before);
    }

    #[test]
    fn choosing_the_copy_by_hand_keeps_the_original() {
        let copies = Copies::new();
        let before = copies.entry();
        assert_eq!(copies.discovery.scan_files(std::slice::from_ref(&copies.copy), true, None).unwrap().len(), 1);
        assert_eq!(copies.entry(), before);
    }

    #[test]
    fn a_copy_takes_over_when_the_original_is_deleted() {
        let copies = Copies::new();
        let clip = copies.entry().0;
        fs::remove_file(&copies.original).unwrap();
        for _ in 0..3 {
            copies.scan();
            assert_eq!(copies.entry(), at(clip, &copies.copy));
        }
    }

    #[test]
    fn a_moved_original_is_followed() {
        let copies = Copies::new();
        let clip = copies.entry().0;
        fs::remove_file(&copies.copy).unwrap();
        let moved = copies.library.join("folder").join("renamed.mp4");
        fs::create_dir(moved.parent().unwrap()).unwrap();
        fs::rename(&copies.original, &moved).unwrap();
        for _ in 0..3 {
            copies.scan();
            assert_eq!(copies.entry(), at(clip, &moved));
        }
    }
}
