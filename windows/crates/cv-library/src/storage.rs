//! `storage.py`: the SQLite library, schema 5. Both engines must be able to open the same file.

use std::path::{Path, PathBuf};

use cv_core::{EngineError, JobState, Json, Object, ProviderIdentity, Result};

pub const SCHEMA_VERSION: i64 = 5;

/// Each call opens its own connection, as in Python, so any thread may call any method.
pub struct Storage {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    /// Clips whose jobs were running when the engine last stopped: id, filename, filepath.
    pub recovered: Vec<Object>,
}

/// `create_folder` and `update_folder`: None keeps the present value or takes the default.
#[derive(Clone, Copy, Debug, Default)]
pub struct FolderChange<'a> {
    pub name: Option<&'a str>,
    pub icon: Option<&'a str>,
    pub color: Option<&'a str>,
}

/// The error Python's sqlite3 module raises.
pub fn sqlite_error(error: rusqlite::Error) -> EngineError {
    use rusqlite::ErrorCode::*;
    let code = match error.sqlite_error_code() {
        Some(ConstraintViolation | TypeMismatch) => "IntegrityError",
        Some(NotADatabase | DatabaseCorrupt) => "DatabaseError",
        Some(ApiMisuse | ParameterOutOfRange) => "InterfaceError",
        _ => "OperationalError",
    };
    let message = match &error {
        rusqlite::Error::SqliteFailure(_, Some(text)) => text.clone(),
        other => other.to_string(),
    };
    EngineError::new(code, message)
}

impl Storage {
    /// Creates or upgrades the library in this folder and puts interrupted jobs back in the queue.
    pub fn open(data_dir: &Path) -> Result<Self> {
        todo!()
    }

    /// Timeout 30 seconds, foreign keys on, WAL journal, synchronous NORMAL.
    pub fn connect(&self) -> Result<rusqlite::Connection> {
        todo!()
    }

    // Settings

    pub fn set_setting(&self, key: &str, value: &Json) -> Result<()> {
        todo!()
    }

    /// None if it was never set. Python's `default` is the caller's `unwrap_or`.
    pub fn get_setting(&self, key: &str) -> Result<Option<Json>> {
        todo!()
    }

    pub fn all_settings(&self) -> Result<Object> {
        todo!()
    }

    // Jobs

    /// (clip id, job id, whether the job is new). Python does not requeue unavailable clips by default.
    pub fn discover_clip(&self, path: &Path, fingerprint: &str, requeue_unavailable: bool) -> Result<(i64, i64, bool)> {
        todo!()
    }

    pub fn get_job(&self, job: i64) -> Result<Option<Object>> {
        todo!()
    }

    /// No states means every state.
    pub fn list_jobs(&self, states: &[JobState], job: Option<i64>) -> Result<Vec<Object>> {
        todo!()
    }

    pub fn transition_job(
        &self,
        job: i64,
        state: JobState,
        error_code: &str,
        error_message: &str,
        increment_attempt: bool,
    ) -> Result<()> {
        todo!()
    }

    // Results

    #[allow(clippy::too_many_arguments)]
    pub fn put_artifact(
        &self,
        clip: i64,
        stage: &str,
        fingerprint: &str,
        identity: &ProviderIdentity,
        payload: &Json,
        prompt_version: &str,
        vector: Option<&[f64]>,
    ) -> Result<()> {
        todo!()
    }

    /// The row, with `payload` in place of `payload_json` and without the vector's bytes.
    pub fn get_artifact(&self, clip: i64, stage: &str) -> Result<Option<Object>> {
        todo!()
    }

    pub fn complete_clip(&self, clip: i64, metadata: &Object, vector: &[f64]) -> Result<()> {
        todo!()
    }

    pub fn register_taxonomy(&self, version: &str, definition: &Json) -> Result<()> {
        todo!()
    }

    pub fn replace_tag_assignments(&self, clip: i64, version: &str, assignments: &[Json]) -> Result<()> {
        todo!()
    }

    pub fn list_tag_assignments(&self, clip: i64, version: &str) -> Result<Vec<Object>> {
        todo!()
    }

    pub fn record_tag_proposals(&self, clip: i64, version: &str, proposals: &[Json]) -> Result<()> {
        todo!()
    }

    pub fn update_clip_tags(&self, clip: i64, tags: &[String]) -> Result<()> {
        todo!()
    }

    // Folders

    pub fn list_folders(&self) -> Result<Vec<Object>> {
        todo!()
    }

    pub fn create_folder(&self, values: FolderChange) -> Result<Object> {
        todo!()
    }

    pub fn update_folder(&self, folder: i64, values: FolderChange) -> Result<Object> {
        todo!()
    }

    pub fn rename_folder(&self, folder: i64, name: &str) -> Result<Object> {
        todo!()
    }

    pub fn delete_folder(&self, folder: i64) -> Result<()> {
        todo!()
    }

    /// How many of these were automatic folders and are now gone. Anything but a positive id is skipped.
    pub fn remove_auto_folders(&self, folders: &[Json]) -> Result<usize> {
        todo!()
    }

    pub fn assign_clip_to_folder(&self, clip: i64, folder: i64) -> Result<()> {
        todo!()
    }

    pub fn remove_clip_from_folder(&self, clip: i64, folder: i64) -> Result<()> {
        todo!()
    }

    pub fn set_favorite(&self, clip: i64, favorite: bool) -> Result<()> {
        todo!()
    }

    // Clips

    pub fn library_stats(&self) -> Result<Object> {
        todo!()
    }

    /// Python's default limit is 100.
    pub fn list_clips(&self, limit: i64, offset: i64, folder: Option<i64>) -> Result<Vec<Object>> {
        todo!()
    }

    pub fn get_clip(&self, clip: i64) -> Result<Option<Object>> {
        todo!()
    }

    /// `get_clip` with everything the detail pane shows.
    pub fn get_clip_detail(&self, clip: i64) -> Result<Option<Object>> {
        todo!()
    }

    pub fn clips_by_ids(&self, clips: &[i64]) -> Result<Vec<Object>> {
        todo!()
    }

    pub fn with_highlights(&self, rows: Vec<Object>) -> Result<Vec<Object>> {
        todo!()
    }

    // Search

    /// (clip id, game, facts) of every indexed clip.
    pub fn indexed_facts(&self) -> Result<Vec<(i64, String, Object)>> {
        todo!()
    }

    /// Python's default limit is 50 and `phrase` is off.
    pub fn fts_search(&self, query: &str, limit: i64, phrase: bool) -> Result<Vec<Object>> {
        todo!()
    }

    pub fn embeddings(&self) -> Result<Vec<(i64, Vec<f64>)>> {
        todo!()
    }
}
