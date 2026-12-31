//! `storage.py`: the SQLite library, schema 5. Both engines must be able to open the same file.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cv_core::{EngineError, JobState, Json, Object, PIPELINE_VERSION, ProviderIdentity, Result, pyjson, pytext};
use cv_rules::data::text;
use cv_rules::{details, organize::COLORS};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, Params, Row, params, params_from_iter};
use unicode_general_category::{GeneralCategory, get_general_category};

use crate::{activity, organize, paths, speech};

pub const SCHEMA_VERSION: i64 = 5;
/// One script for each version, copied from Python to the letter so both engines store the same text.
const SCHEMA: [&str; SCHEMA_VERSION as usize] = [
    include_str!("schema/1.sql"),
    include_str!("schema/2.sql"),
    include_str!("schema/3.sql"),
    include_str!("schema/4.sql"),
    include_str!("schema/5.sql"),
];
const FAVORITES: &str = "(SELECT id FROM folders WHERE kind='favorites')";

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

// Small helpers, so that a query is one line and every error reads like sqlite3's.

pub(crate) fn execute(db: &Connection, sql: &str, values: impl Params) -> Result<usize> {
    db.execute(sql, values).map_err(sqlite_error)
}

pub(crate) fn rows<T>(
    db: &Connection,
    sql: &str,
    values: impl Params,
    read: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut statement = db.prepare(sql).map_err(sqlite_error)?;
    let found = statement.query_map(values, read).map_err(sqlite_error)?;
    found.collect::<rusqlite::Result<_>>().map_err(sqlite_error)
}

pub(crate) fn first<T>(
    db: &Connection,
    sql: &str,
    values: impl Params,
    read: impl FnOnce(&Row) -> rusqlite::Result<T>,
) -> Result<Option<T>> {
    match db.query_row(sql, values, read) {
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        found => found.map(Some).map_err(sqlite_error),
    }
}

/// `dict(row)`. A stored vector is left out.
pub(crate) fn object(row: &Row) -> rusqlite::Result<Object> {
    let mut found = Object::new();
    for (index, name) in row.as_ref().column_names().enumerate() {
        let value = match row.get_ref(index)? {
            ValueRef::Null => Json::Null,
            ValueRef::Integer(number) => number.into(),
            ValueRef::Real(number) => number.into(),
            ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
            ValueRef::Blob(_) => continue,
        };
        found.insert(name.to_string(), value);
    }
    Ok(found)
}

/// Binds a JSON value the way sqlite3 binds the Python one.
fn bind(value: &Json) -> Result<Value> {
    Ok(match value {
        Json::Null => Value::Null,
        Json::Bool(flag) => Value::Integer((*flag).into()),
        Json::Number(number) => match number.as_i64() {
            Some(whole) => Value::Integer(whole),
            None => Value::Real(number.as_f64().unwrap_or_default()),
        },
        Json::String(text) => Value::Text(text.clone()),
        other => {
            let kind = pytext::type_name(other);
            return Err(EngineError::new(
                "ProgrammingError",
                format!("Error binding parameter: type '{kind}' is not supported"),
            ));
        }
    })
}

/// `value[key]`
fn need<'a>(value: &'a Json, key: &str) -> Result<&'a Json> {
    value.get(key).ok_or_else(|| EngineError::key(key))
}

fn listed(value: &Json, key: &str) -> String {
    value.get(key).map_or_else(|| "[]".into(), |list| pyjson::dumps(list, pyjson::PLAIN))
}

fn marks(count: usize) -> String {
    vec!["?"; count].join(",")
}

/// Applies one schema version completely, or not at all if another engine just did.
fn step(db: &Connection, version: i64, script: &str) -> Result<()> {
    let run = |sql: &str| db.execute_batch(sql).map_err(sqlite_error);
    run("BEGIN IMMEDIATE")?;
    if schema_version(db)? < version {
        for statement in script.split(';').filter(|text| !text.trim().is_empty()) {
            run(statement)?;
        }
    }
    run("COMMIT")
}

fn schema_version(db: &Connection) -> Result<i64> {
    db.query_row("PRAGMA user_version", [], |row| row.get(0)).map_err(sqlite_error)
}

fn migrate(db: &Connection, schema: &[&str]) -> Result<()> {
    let version = schema_version(db)?;
    if version > SCHEMA_VERSION {
        return Err(EngineError::runtime(format!(
            "database schema {version} is newer than supported {SCHEMA_VERSION}"
        )));
    }
    for (target, script) in (1..).zip(schema) {
        if target > version {
            step(db, target, script)?;
        }
    }
    Ok(())
}

/// Checked folder columns, in the order Python writes them.
fn folder_values(change: FolderChange) -> Result<Vec<(&'static str, String)>> {
    let mut values = Vec::new();
    if let Some(name) = change.name {
        // Pasted control characters would break the sidebar. Joiners in emoji stay.
        let shown: String =
            pytext::squeeze(name).chars().filter(|c| get_general_category(*c) != GeneralCategory::Control).collect();
        if shown
            .chars()
            .all(|c| matches!(get_general_category(c), GeneralCategory::Format | GeneralCategory::SpaceSeparator))
        {
            return Err(EngineError::value("folder name cannot be empty"));
        }
        let name = pytext::strip(&shown);
        if name.chars().count() > 80 {
            return Err(EngineError::value("folder name cannot exceed 80 characters"));
        }
        values.push(("name", name.to_string()));
    }
    if let Some(icon) = change.icon {
        let icon = if icon.is_empty() { "folder" } else { icon };
        if icon.len() > 60 || !icon.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.')) {
            return Err(EngineError::value("that folder icon cannot be used"));
        }
        values.push(("icon", icon.to_string()));
    }
    if let Some(color) = change.color {
        if !COLORS.contains(&color) {
            return Err(EngineError::value("that folder color is not available"));
        }
        values.push(("color", color.to_string()));
    }
    Ok(values)
}

/// The only unique column a person can fill is the name.
fn name_taken(error: rusqlite::Error, values: &[(&str, String)]) -> EngineError {
    let error = sqlite_error(error);
    match values.iter().find(|(key, _)| *key == "name") {
        Some((_, name)) if error.is("IntegrityError") => {
            EngineError::value(format!("a folder named \"{name}\" already exists"))
        }
        _ => error,
    }
}

fn folder_kind(db: &Connection, folder: i64) -> Result<String> {
    first(db, "SELECT kind FROM folders WHERE id=?", [folder], |row| row.get(0))?
        .ok_or_else(|| EngineError::key(&format!("unknown folder {folder}")))
}

fn known_clip(db: &Connection, clip: i64) -> Result<()> {
    first(db, "SELECT 1 FROM clips WHERE id=?", [clip], |_| Ok(()))?
        .ok_or_else(|| EngineError::key(&format!("unknown clip {clip}")))
}

/// Copies what the clip row now says into the words search looks through.
fn index_words(db: &Connection, clip: i64) -> Result<()> {
    execute(db, "DELETE FROM clips_fts WHERE clip_id=?", [clip])?;
    let copied = execute(
        db,
        "INSERT INTO clips_fts SELECT id,filename,game,transcript,summary,tags,onscreen_text,characters,locations,notable
        FROM clips WHERE id=?",
        [clip],
    )?;
    if copied == 0 {
        return Err(EngineError::new("TypeError", "'NoneType' object is not subscriptable"));
    }
    Ok(())
}

impl Storage {
    /// Creates or upgrades the library in this folder and puts interrupted jobs back in the queue.
    pub fn open(data_dir: &Path) -> Result<Self> {
        let data_dir = paths::resolve(&paths::expand(data_dir));
        for folder in [data_dir.clone(), data_dir.join("thumbnails"), data_dir.join("temp"), data_dir.join("logs")] {
            std::fs::create_dir_all(&folder).map_err(|error| EngineError::file(&error, &folder))?;
        }
        let db_path = data_dir.join("clipvault.sqlite3");
        let mut storage = Self { data_dir, db_path, recovered: vec![] };
        migrate(&storage.connect()?, &SCHEMA)?;
        storage.recovered = storage.recover_interrupted_jobs()?;
        Ok(storage)
    }

    /// Timeout 30 seconds, foreign keys on, WAL journal, synchronous NORMAL.
    pub fn connect(&self) -> Result<Connection> {
        let db = Connection::open(&self.db_path).map_err(sqlite_error)?;
        db.busy_timeout(Duration::from_secs(30)).map_err(sqlite_error)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL")
            .map_err(sqlite_error)?;
        Ok(db)
    }

    /// `with self.connect()` around changes: all of them, or none after an error.
    /// It takes the write lock at once, because a transaction that starts by reading
    /// fails without waiting if the other engine writes first.
    pub(crate) fn write<T>(&self, change: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let db = self.connect()?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(sqlite_error)?;
        let result = change(&db)?;
        db.execute_batch("COMMIT").map_err(sqlite_error)?;
        Ok(result)
    }

    // Pictures

    pub fn thumbnail_file(&self, clip: i64) -> PathBuf {
        self.data_dir.join("thumbnails").join(format!("{clip}.jpg"))
    }

    /// Points each row at its picture as it is on disk now, or at nothing. `key` holds the clip's id.
    ///
    /// The stored path goes stale when the library's folder is moved or renamed.
    pub fn with_pictures(&self, mut rows: Vec<Object>, key: &str) -> Result<Vec<Object>> {
        let clip = |row: &Object| row[key].as_i64().unwrap_or_default();
        let there: HashSet<i64> = if rows.len() < 20 {
            rows.iter().map(clip).filter(|clip| filled(&self.thumbnail_file(*clip))).collect()
        } else {
            let mut found = HashSet::new();
            for entry in std::fs::read_dir(self.data_dir.join("thumbnails"))? {
                let entry = entry?;
                let name = entry.file_name();
                let number = name.to_str().and_then(|name| name.strip_suffix(".jpg"));
                let number = number.filter(|number| number.bytes().all(|byte| byte.is_ascii_digit()));
                if let Some(clip) = number.and_then(|number| number.parse().ok())
                    && entry.metadata().is_ok_and(|file| file.len() > 0)
                {
                    found.insert(clip);
                }
            }
            found
        };
        for row in &mut rows {
            let clip = clip(row);
            let stored = text(row, "thumbnail_path");
            let path = if there.contains(&clip) {
                self.thumbnail_file(clip).to_string_lossy().into_owned()
            } else if !stored.is_empty() && !filled(Path::new(stored)) {
                String::new()
            } else {
                continue;
            };
            row.insert("thumbnail_path".into(), path.into());
        }
        Ok(rows)
    }

    fn pictured(&self) -> Result<Vec<Object>> {
        let sql = "SELECT id,filepath,fingerprint,duration,thumbnail_path FROM clips ORDER BY updated_at DESC,id DESC";
        self.with_pictures(rows(&self.connect()?, sql, [], object)?, "id")
    }

    pub fn clips_without_picture(&self) -> Result<Vec<Object>> {
        Ok(self.pictured()?.into_iter().filter(|row| text(row, "thumbnail_path").is_empty()).collect())
    }

    /// Clips whose picture shows one shade, such as a black loading screen. `clear` judges a file.
    pub fn dark_pictures(&self, clear: impl Fn(&Path) -> bool) -> Result<Vec<Object>> {
        let dark = |row: &Object| {
            let path = text(row, "thumbnail_path");
            !path.is_empty() && !clear(Path::new(path))
        };
        Ok(self.pictured()?.into_iter().filter(dark).collect())
    }

    fn recover_interrupted_jobs(&self) -> Result<Vec<Object>> {
        let running: Vec<&str> = JobState::ALL.iter().filter(|s| s.is_running()).map(|s| s.as_str()).collect();
        let marks = marks(running.len());
        self.write(|db| {
            let found = rows(
                db,
                &format!(
                    "SELECT c.id,c.filename,c.filepath FROM jobs j JOIN clips c ON c.id=j.clip_id
                    WHERE j.state IN ({marks}) ORDER BY j.id"
                ),
                params_from_iter(&running),
                object,
            )?;
            execute(db, "UPDATE runs SET outcome='interrupted' WHERE outcome='running'", [])?;
            // A clip that was being read again keeps its earlier result. Only finished clips are searchable.
            execute(
                db,
                &format!(
                    "UPDATE jobs SET state='{}',updated_at=CURRENT_TIMESTAMP WHERE state IN ({marks})
                    AND clip_id IN (SELECT clip_id FROM clips_fts)",
                    JobState::Complete
                ),
                params_from_iter(&running),
            )?;
            execute(
                db,
                &format!(
                    "UPDATE jobs SET state='{}',error_code='interrupted',
                    error_message='Indexing was interrupted; retry will resume from saved checkpoints.',
                    updated_at=CURRENT_TIMESTAMP WHERE state IN ({marks})",
                    JobState::FailedRetryable
                ),
                params_from_iter(&running),
            )?;
            Ok(found)
        })
    }

    // Settings

    pub fn set_setting(&self, key: &str, value: &Json) -> Result<()> {
        self.write(|db| {
            execute(
                db,
                "INSERT INTO settings(key,value_json) VALUES(?,?)
                ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
                (key, pyjson::dumps(value, pyjson::PLAIN)),
            )
        })?;
        Ok(())
    }

    /// None if it was never set. Python's `default` is the caller's `unwrap_or`.
    pub fn get_setting(&self, key: &str) -> Result<Option<Json>> {
        let sql = "SELECT value_json FROM settings WHERE key=?";
        let text: Option<String> = first(&self.connect()?, sql, [key], |row| row.get(0))?;
        text.map(|text| pyjson::loads(&text)).transpose()
    }

    pub fn all_settings(&self) -> Result<Object> {
        let sql = "SELECT key,value_json FROM settings ORDER BY key";
        let found = rows(&self.connect()?, sql, [], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
        found.into_iter().map(|(key, text)| Ok((key, pyjson::loads(&text)?))).collect()
    }

    // Jobs

    /// (clip id, job id, whether the job is new). Python does not requeue unavailable clips by default.
    pub fn discover_clip(&self, path: &Path, fingerprint: &str, requeue_unavailable: bool) -> Result<(i64, i64, bool)> {
        let data = std::fs::metadata(path).map_err(|error| EngineError::file(&error, path))?;
        let (size, mtime, filename) = (data.len() as i64, paths::modified(&data), paths::name(path));
        let resolved = paths::resolve(path).to_string_lossy().into_owned();
        self.write(|db| {
            let known = first(
                db,
                "SELECT id,filepath,size,mtime,availability FROM clips WHERE fingerprint=?",
                [fingerprint],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )?;
            let known: Option<(i64, String, Option<i64>, f64, String)> = known;
            let there: Option<(i64, Option<String>)> = first(
                db,
                "SELECT c.id,j.state FROM clips c LEFT JOIN jobs j ON j.clip_id=c.id
                WHERE c.filepath=? AND c.fingerprint!=?",
                (&resolved, fingerprint),
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let mut fresh = false;
            if let (Some((there, _)), Some(_)) = (&there, &known) {
                // Another known clip took this name. Its old owner is found again by
                // fingerprint if it turns up elsewhere.
                let aside = format!("{resolved}#replaced-{there}");
                execute(db, "UPDATE clips SET filepath=? WHERE id=?", (aside, there))?;
            }
            let clip = match (known, there) {
                (Some((clip, old_path, old_size, old_mtime, availability)), _) => {
                    let own = Path::new(&old_path);
                    let unchanged = std::fs::metadata(own)
                        .is_ok_and(|data| Some(data.len() as i64) == old_size && paths::modified(&data) == old_mtime);
                    // This is a second copy. The clip stays with the file it already has. Windows still
                    // opens Clip.mp4 after it was renamed to clip.mp4, and then it resolves to the new name.
                    let copy = old_path != resolved && unchanged && paths::resolve(own) != Path::new(&resolved);
                    let (resolved, filename, size, mtime) = if copy {
                        (old_path.clone(), paths::name(own), old_size.unwrap_or(size), old_mtime)
                    } else {
                        (resolved, filename, size, mtime)
                    };
                    // Polling a stable folder should not move old clips ahead of a fresh import.
                    if old_path != resolved || old_mtime != mtime || availability != "available" {
                        execute(
                            db,
                            "UPDATE clips SET filepath=?,filename=?,size=?,mtime=?,availability='available',
                            updated_at=CURRENT_TIMESTAMP WHERE id=?",
                            params![resolved, filename, size, mtime, clip],
                        )?;
                    }
                    clip
                }
                (None, Some((clip, state))) => {
                    // The file grew or was saved again. The clip keeps its folders, and old
                    // results no longer match its fingerprint, so it is analyzed again.
                    if state.as_deref().and_then(JobState::parse).is_some_and(JobState::is_running) {
                        let job = db.query_row("SELECT id FROM jobs WHERE clip_id=?", [clip], |row| row.get(0));
                        return Ok((clip, job.map_err(sqlite_error)?, false));
                    }
                    fresh = true;
                    execute(
                        db,
                        "UPDATE clips SET fingerprint=?,size=?,mtime=?,availability='available',
                        updated_at=CURRENT_TIMESTAMP WHERE id=?",
                        params![fingerprint, size, mtime, clip],
                    )?;
                    execute(
                        db,
                        "UPDATE jobs SET state=?,error_code='',error_message='',
                        updated_at=CURRENT_TIMESTAMP WHERE clip_id=?",
                        (JobState::Queued.as_str(), clip),
                    )?;
                    let thumbnail = self.thumbnail_file(clip);
                    match std::fs::remove_file(&thumbnail) {
                        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                            return Err(EngineError::file(&error, &thumbnail));
                        }
                        _ => clip,
                    }
                }
                (None, None) => {
                    fresh = true;
                    execute(
                        db,
                        "INSERT INTO clips(fingerprint,filepath,filename,size,mtime) VALUES(?,?,?,?,?)",
                        params![fingerprint, resolved, filename, size, mtime],
                    )?;
                    db.last_insert_rowid()
                }
            };
            let job: Option<(i64, String)> =
                first(db, "SELECT id,state FROM jobs WHERE clip_id=?", [clip], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let job = match job {
                Some((job, state)) => {
                    if requeue_unavailable && state == JobState::Unavailable.as_str() {
                        execute(
                            db,
                            "UPDATE jobs SET state=?,error_code='',error_message='',
                            updated_at=CURRENT_TIMESTAMP WHERE id=?",
                            (JobState::Queued.as_str(), job),
                        )?;
                        fresh = true;
                    }
                    job
                }
                None => {
                    execute(
                        db,
                        "INSERT INTO jobs(clip_id,state,pipeline_version) VALUES(?,?,?)",
                        (clip, JobState::Queued.as_str(), PIPELINE_VERSION),
                    )?;
                    db.last_insert_rowid()
                }
            };
            Ok((clip, job, fresh))
        })
    }

    pub fn get_job(&self, job: i64) -> Result<Option<Object>> {
        first(
            &self.connect()?,
            "SELECT j.*,c.filepath,c.filename,c.fingerprint FROM jobs j JOIN clips c ON c.id=j.clip_id WHERE j.id=?",
            [job],
            object,
        )
    }

    /// No states means every state.
    pub fn list_jobs(&self, states: &[JobState], job: Option<i64>) -> Result<Vec<Object>> {
        activity::job_rows(self, states, job)
    }

    /// Finished clips that were read with other rules, those with the least to show first.
    ///
    /// They stay finished, and so stay in the library, until their turn comes. One whose
    /// file is away is left out, because running it would only hide the clip.
    pub fn outdated_jobs(&self, rules: &str) -> Result<Vec<i64>> {
        let sql = "SELECT j.id,c.filepath,(SELECT prompt_version FROM artifacts WHERE clip_id=c.id AND stage='rules'
                AND input_fingerprint=c.fingerprint ORDER BY id DESC LIMIT 1) AS used
            FROM jobs j JOIN clips c ON c.id=j.clip_id LEFT JOIN highlights h ON h.clip_id=c.id
            WHERE j.state='complete' ORDER BY c.game<>'Unknown',
                COALESCE(json_array_length(h.facts,'$.events'),0)>0, c.id DESC";
        let read = |row: &Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
        let found: Vec<(i64, String, Option<String>)> = rows(&self.connect()?, sql, [], read)?;
        let due = |(_, path, used): &(i64, String, Option<String>)| {
            used.as_deref() != Some(rules) && Path::new(path).exists()
        };
        Ok(found.into_iter().filter(due).map(|(job, ..)| job).collect())
    }

    pub fn transition_job(
        &self,
        job: i64,
        state: JobState,
        error_code: &str,
        error_message: &str,
        increment_attempt: bool,
    ) -> Result<()> {
        self.write(|db| {
            let changed = execute(
                db,
                "UPDATE jobs SET state=?,error_code=?,error_message=?,updated_at=CURRENT_TIMESTAMP,
                attempt_count=attempt_count+? WHERE id=?",
                params![state.as_str(), error_code, error_message, i64::from(increment_attempt), job],
            )?;
            if changed == 1 { Ok(()) } else { Err(EngineError::key(&format!("unknown job {job}"))) }
        })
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
        let vector = vector.unwrap_or_default();
        let bytes: Vec<u8> = vector.iter().flat_map(|value| (*value as f32).to_le_bytes()).collect();
        let bytes = (!vector.is_empty()).then_some(bytes);
        self.write(|db| {
            execute(
                db,
                "INSERT OR REPLACE INTO artifacts
                (clip_id,stage,input_fingerprint,provider,model_id,model_revision,quantization,prompt_version,payload_json,vector,dimension)
                VALUES(?,?,?,?,?,?,?,?,?,?,?)",
                params![
                    clip,
                    stage,
                    fingerprint,
                    identity.provider,
                    identity.model_id,
                    identity.model_revision,
                    identity.quantization,
                    prompt_version,
                    pyjson::dumps(payload, pyjson::PLAIN),
                    bytes,
                    vector.len() as i64,
                ],
            )
        })?;
        Ok(())
    }

    /// The row, with `payload` in place of `payload_json` and without the vector's bytes.
    pub fn get_artifact(&self, clip: i64, stage: &str) -> Result<Option<Object>> {
        let sql = "SELECT * FROM artifacts WHERE clip_id=? AND stage=? ORDER BY id DESC LIMIT 1";
        let Some(mut row) = first(&self.connect()?, sql, (clip, stage), object)? else { return Ok(None) };
        unpack(&mut row, "payload_json", "payload")?;
        Ok(Some(row))
    }

    pub fn complete_clip(&self, clip: i64, metadata: &Object, _vector: &[f64]) -> Result<()> {
        let read = |key: &str, default: Json| bind(metadata.get(key).unwrap_or(&default));
        let mut values = vec![read("game", "Unknown".into())?, read("duration", 0.into())?];
        for key in
            ["transcript", "summary", "tags", "onscreen_text", "characters", "locations", "notable", "thumbnail_path"]
        {
            values.push(read(key, "".into())?);
        }
        values.push(Value::Integer(clip));
        self.write(|db| {
            execute(
                db,
                "UPDATE clips SET game=?,duration=?,transcript=?,summary=?,tags=?,onscreen_text=?,characters=?,
                locations=?,notable=?,thumbnail_path=?,updated_at=CURRENT_TIMESTAMP WHERE id=?",
                params_from_iter(values),
            )?;
            if let Some(facts) = metadata.get("highlights") {
                let facts = pyjson::dumps(facts, pyjson::PLAIN);
                execute(db, "INSERT OR REPLACE INTO highlights VALUES(?,?)", (clip, facts))?;
            }
            index_words(db, clip)
        })
    }

    pub fn register_taxonomy(&self, version: &str, definition: &Json) -> Result<()> {
        self.write(|db| {
            execute(
                db,
                "INSERT INTO taxonomy_versions(version,definition_json) VALUES(?,?)
                ON CONFLICT(version) DO UPDATE SET definition_json=excluded.definition_json",
                (version, pyjson::dumps(definition, pyjson::SORTED)),
            )
        })?;
        Ok(())
    }

    pub fn replace_tag_assignments(&self, clip: i64, version: &str, assignments: &[Json]) -> Result<()> {
        self.write(|db| {
            execute(db, "DELETE FROM tag_assignments WHERE clip_id=? AND taxonomy_version=?", (clip, version))?;
            for value in assignments {
                execute(
                    db,
                    "INSERT INTO tag_assignments
                    (clip_id,taxonomy_version,tag_path,confidence,evidence_json,provider) VALUES(?,?,?,?,?,?)",
                    params![
                        clip,
                        version,
                        bind(need(value, "path")?)?,
                        bind(need(value, "confidence")?)?,
                        listed(value, "evidence"),
                        bind(need(value, "provider")?)?,
                    ],
                )?;
            }
            Ok(())
        })
    }

    pub fn list_tag_assignments(&self, clip: i64, version: &str) -> Result<Vec<Object>> {
        let sql = "SELECT * FROM tag_assignments WHERE clip_id=? AND taxonomy_version=? ORDER BY tag_path";
        let mut found = rows(&self.connect()?, sql, (clip, version), object)?;
        for row in &mut found {
            unpack(row, "evidence_json", "evidence")?;
        }
        Ok(found)
    }

    pub fn record_tag_proposals(&self, clip: i64, version: &str, proposals: &[Json]) -> Result<()> {
        self.write(|db| {
            for value in proposals {
                let (name, parent) = (bind(need(value, "normalized_name")?)?, bind(need(value, "parent_path")?)?);
                execute(
                    db,
                    "INSERT INTO tag_proposals
                    (taxonomy_version,normalized_name,parent_path,definition,aliases_json,state)
                    VALUES(?,?,?,?,?,'proposed')
                    ON CONFLICT(taxonomy_version,parent_path,normalized_name) DO UPDATE SET
                    definition=excluded.definition,aliases_json=excluded.aliases_json,
                    updated_at=CURRENT_TIMESTAMP",
                    params![version, name, parent, bind(need(value, "definition")?)?, listed(value, "aliases")],
                )?;
                let proposal: i64 = db
                    .query_row(
                        "SELECT id FROM tag_proposals
                        WHERE taxonomy_version=? AND parent_path=? AND normalized_name=?",
                        params![version, parent, name],
                        |row| row.get(0),
                    )
                    .map_err(sqlite_error)?;
                execute(
                    db,
                    "INSERT OR IGNORE INTO tag_proposal_support(proposal_id,clip_id,evidence_json) VALUES(?,?,?)",
                    params![proposal, clip, listed(value, "evidence")],
                )?;
                execute(
                    db,
                    "UPDATE tag_proposals SET support_count=(
                    SELECT COUNT(*) FROM tag_proposal_support WHERE proposal_id=?1
                    ),updated_at=CURRENT_TIMESTAMP WHERE id=?1",
                    [proposal],
                )?;
            }
            Ok(())
        })
    }

    pub fn update_clip_tags(&self, clip: i64, tags: &[String]) -> Result<()> {
        let rendered = pytext::unique(tags.iter().map(String::as_str)).join(", ");
        self.write(|db| {
            execute(db, "UPDATE clips SET tags=?,updated_at=CURRENT_TIMESTAMP WHERE id=?", (rendered, clip))?;
            index_words(db, clip)
        })
    }

    // Folders

    pub fn list_folders(&self) -> Result<Vec<Object>> {
        let db = self.connect()?;
        let mut folders = rows(
            &db,
            "SELECT f.*,(SELECT COUNT(*) FROM clip_folders cf
                JOIN jobs j ON j.clip_id=cf.clip_id AND j.state='complete'
                WHERE cf.folder_id=f.id) AS clip_count
            FROM folders f ORDER BY f.kind<>'favorites',f.position,LOWER(f.name),f.id",
            [],
            object,
        )?;
        let automatic = folders.iter().any(|folder| folder["kind"] == "auto");
        let mut counts = pytext::Counter::new();
        if automatic {
            organize::finished(&db)?.into_iter().flat_map(|(_, _, rules)| rules).for_each(|rule| counts.add(rule, 1));
        }
        for folder in &mut folders {
            let rule = folder.shift_remove("rule").map(|rule| pytext::str(&rule)).unwrap_or_default();
            let group = if folder["kind"] != "auto" {
                "mine"
            } else {
                folder.insert("clip_count".into(), counts.get(&rule).into());
                if rule.starts_with("game:") { "games" } else { "moments" }
            };
            folder.insert("group".into(), group.into());
        }
        Ok(folders)
    }

    fn folder(&self, folder: i64) -> Result<Object> {
        let found = self.list_folders()?.into_iter().find(|row| row["id"] == folder);
        found.ok_or_else(|| EngineError::key(&format!("unknown folder {folder}")))
    }

    pub fn create_folder(&self, values: FolderChange) -> Result<Object> {
        let values = folder_values(FolderChange { name: Some(values.name.unwrap_or_default()), ..values })?;
        let folder = self.write(|db| {
            let sql = "SELECT COALESCE(MAX(position),-1)+1 FROM folders";
            let position: i64 = db.query_row(sql, [], |row| row.get(0)).map_err(sqlite_error)?;
            let columns: String = values.iter().map(|(key, _)| format!("{key},")).collect();
            let sql = format!("INSERT INTO folders({columns}position) VALUES({},{position})", marks(values.len()));
            db.execute(&sql, params_from_iter(values.iter().map(|(_, value)| value)))
                .map_err(|error| name_taken(error, &values))?;
            Ok(db.last_insert_rowid())
        })?;
        self.folder(folder)
    }

    pub fn update_folder(&self, folder: i64, values: FolderChange) -> Result<Object> {
        let values = folder_values(values)?;
        self.write(|db| {
            folder_kind(db, folder)?;
            let columns: String = values.iter().map(|(key, _)| format!("{key}=?,")).collect();
            let sql = format!("UPDATE folders SET {columns}updated_at=CURRENT_TIMESTAMP WHERE id={folder}");
            db.execute(&sql, params_from_iter(values.iter().map(|(_, value)| value)))
                .map_err(|error| name_taken(error, &values))
        })?;
        self.folder(folder)
    }

    pub fn rename_folder(&self, folder: i64, name: &str) -> Result<Object> {
        self.update_folder(folder, FolderChange { name: Some(name), ..Default::default() })
    }

    pub fn delete_folder(&self, folder: i64) -> Result<()> {
        self.write(|db| {
            if folder_kind(db, folder)? == "favorites" {
                return Err(EngineError::value("Favorites is built in and cannot be deleted."));
            }
            execute(db, "DELETE FROM folders WHERE id=?", [folder])?;
            Ok(())
        })
    }

    /// How many of these were automatic folders and are now gone. Anything but a positive id is skipped.
    pub fn remove_auto_folders(&self, folders: &[Json]) -> Result<usize> {
        let ids: BTreeSet<i64> = folders.iter().filter_map(Json::as_i64).filter(|id| *id > 0).collect();
        self.write(|db| ids.iter().map(|id| execute(db, "DELETE FROM folders WHERE id=? AND kind='auto'", [id])).sum())
    }

    fn file_clip(&self, clip: i64, folder: i64, member: bool) -> Result<()> {
        self.write(|db| {
            if member {
                known_clip(db, clip)?;
            }
            let kind = match folder_kind(db, folder) {
                Err(error) if !member && error.code == "KeyError" => String::new(),
                kind => kind?,
            };
            if kind == "auto" {
                return Err(EngineError::value(
                    "This folder fills itself, so clips cannot be added or removed by hand.",
                ));
            }
            let sql = if member {
                "INSERT OR IGNORE INTO clip_folders(folder_id,clip_id) VALUES(?,?)"
            } else {
                "DELETE FROM clip_folders WHERE folder_id=? AND clip_id=?"
            };
            execute(db, sql, (folder, clip))?;
            Ok(())
        })
    }

    pub fn assign_clip_to_folder(&self, clip: i64, folder: i64) -> Result<()> {
        self.file_clip(clip, folder, true)
    }

    pub fn remove_clip_from_folder(&self, clip: i64, folder: i64) -> Result<()> {
        self.file_clip(clip, folder, false)
    }

    pub fn set_favorite(&self, clip: i64, favorite: bool) -> Result<()> {
        self.write(|db| {
            known_clip(db, clip)?;
            let sql = if favorite {
                format!("INSERT OR IGNORE INTO clip_folders(folder_id,clip_id) VALUES({FAVORITES},?)")
            } else {
                format!("DELETE FROM clip_folders WHERE folder_id={FAVORITES} AND clip_id=?")
            };
            execute(db, &sql, [clip])?;
            Ok(())
        })
    }

    // Clips

    pub fn library_stats(&self) -> Result<Object> {
        let sql = "SELECT COUNT(*) FROM clips c JOIN jobs j ON j.clip_id=c.id WHERE j.state='complete'";
        let count: i64 = self.connect()?.query_row(sql, [], |row| row.get(0)).map_err(sqlite_error)?;
        let last = self.get_setting("lastScanAt")?.unwrap_or_else(|| "".into());
        Ok([("clipCount".to_string(), count.into()), ("lastScanAt".to_string(), last)].into_iter().collect())
    }

    /// Python's default limit is 100.
    pub fn list_clips(&self, limit: i64, offset: i64, folder: Option<i64>) -> Result<Vec<Object>> {
        let db = self.connect()?;
        let sql = "SELECT kind,rule FROM folders WHERE id=?";
        let found: Option<(String, String)> = first(&db, sql, [folder], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut join = "";
        let mut values: Vec<Value> = vec![];
        if let Some((_, rule)) = found.filter(|(kind, _)| kind == "auto") {
            let members: Vec<Json> = organize::finished(&db)?
                .into_iter()
                .filter(|(_, _, rules)| rules.contains(&rule))
                .map(|(clip, _, _)| clip.into())
                .collect();
            join = "JOIN json_each(?) member ON member.value=c.id";
            values.push(Value::Text(pyjson::dumps(&members.into(), pyjson::PLAIN)));
        } else if let Some(folder) = folder {
            join = "JOIN clip_folders cf ON cf.clip_id=c.id AND cf.folder_id=?";
            values.push(Value::Integer(folder));
        }
        values.extend([Value::Integer(limit), Value::Integer(offset)]);
        let sql = format!(
            "SELECT c.*,j.state FROM clips c JOIN jobs j ON j.clip_id=c.id {join}
            WHERE j.state='complete' ORDER BY c.updated_at DESC,c.id DESC LIMIT ? OFFSET ?"
        );
        self.with_highlights(self.with_pictures(rows(&db, &sql, params_from_iter(values), object)?, "id")?)
    }

    pub fn get_clip(&self, clip: i64) -> Result<Option<Object>> {
        let found = first(&self.connect()?, "SELECT * FROM clips WHERE id=?", [clip], object)?;
        Ok(self.with_pictures(found.into_iter().collect(), "id")?.pop())
    }

    /// `get_clip` with everything the detail pane shows.
    pub fn get_clip_detail(&self, clip: i64) -> Result<Option<Object>> {
        let Some(mut row) = self.get_clip(clip)? else { return Ok(None) };
        let stored = |stage: &str, key: &str| -> Result<Json> {
            let artifact = self.get_artifact(clip, stage)?;
            Ok(artifact.and_then(|a| a["payload"].get(key).cloned()).unwrap_or_else(|| Json::Array(vec![])))
        };
        let transcript = self.get_artifact(clip, "transcript")?;
        let payload = transcript.as_ref().and_then(|found| found["payload"].as_object());
        row.insert("transcript_segments".into(), payload.map_or_else(Vec::new, speech::segments).into());
        if !speech::has_words(text(&row, "transcript")) {
            row.insert("transcript".into(), "".into());
        }
        let job: Option<String> =
            first(&self.connect()?, "SELECT state FROM jobs WHERE clip_id=?", [clip], |row| row.get(0))?;
        let status = speech::status(transcript.as_ref(), text(&row, "fingerprint"), &job.unwrap_or_default());
        row.insert("transcript_status".into(), status.into());
        let mut row = self.with_highlights(vec![row])?.remove(0);
        let moments = match row.get("events") {
            Some(events) => events.clone(),
            None => stored("vision", "moments")?,
        };
        row.insert("moments".into(), moments);
        let labels = row.get("audio_tracks").and_then(Json::as_array).cloned().unwrap_or_default();
        for segment in row.get_mut("transcript_segments").and_then(Json::as_array_mut).into_iter().flatten() {
            let track = segment.get("track").map_or(Some(0), Json::as_u64);
            let label = track.and_then(|track| labels.get(track as usize));
            if let (Some(label), Some(segment)) = (label, segment.as_object_mut()) {
                segment.insert("channel".into(), label.clone());
            }
        }
        let sections = details::sections(&row);
        row.insert("detail_sections".into(), sections.into());
        Ok(Some(row))
    }

    pub fn clips_by_ids(&self, clips: &[i64]) -> Result<Vec<Object>> {
        if clips.is_empty() {
            return Ok(vec![]);
        }
        let sql = format!("SELECT * FROM clips WHERE id IN ({})", marks(clips.len()));
        let found = rows(&self.connect()?, &sql, params_from_iter(clips), object)?;
        let known: HashMap<i64, Object> = found.into_iter().map(|row| (id(&row), row)).collect();
        self.with_pictures(clips.iter().filter_map(|clip| known.get(clip).cloned()).collect(), "id")
    }

    pub fn with_highlights(&self, mut rows_: Vec<Object>) -> Result<Vec<Object>> {
        if rows_.is_empty() {
            return Ok(rows_);
        }
        let places: HashMap<i64, usize> = rows_.iter().enumerate().map(|(index, row)| (id(row), index)).collect();
        let ids: Vec<i64> = rows_.iter().map(id).collect();
        let db = self.connect()?;
        for batch in ids.chunks(750) {
            let sql = format!("SELECT clip_id,facts FROM highlights WHERE clip_id IN ({})", marks(batch.len()));
            let found: Vec<(i64, String)> =
                rows(&db, &sql, params_from_iter(batch), |row| Ok((row.get(0)?, row.get(1)?)))?;
            for (clip, facts) in found {
                rows_[places[&clip]].extend(pyjson::loads_object(&facts)?);
            }
        }
        let sql = format!("SELECT clip_id FROM clip_folders WHERE folder_id={FAVORITES}");
        let favorites: HashSet<i64> = rows(&db, &sql, [], |row| row.get(0))?.into_iter().collect();
        for (row, clip) in rows_.iter_mut().zip(ids) {
            row.insert("favorite".into(), favorites.contains(&clip).into());
        }
        Ok(rows_)
    }

    // Search

    /// (clip id, game, facts) of every indexed clip.
    pub fn indexed_facts(&self) -> Result<Vec<(i64, String, Object)>> {
        let found: Vec<(i64, String, String)> = rows(
            &self.connect()?,
            "SELECT c.id,c.game,h.facts FROM highlights h JOIN clips c ON c.id=h.clip_id
            JOIN jobs j ON j.clip_id=c.id WHERE j.state='complete'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        found.into_iter().map(|(clip, game, facts)| Ok((clip, game, pyjson::loads_object(&facts)?))).collect()
    }

    /// Python's default limit is 50 and `phrase` is off.
    pub fn fts_search(&self, query: &str, limit: i64, phrase: bool) -> Result<Vec<Object>> {
        let words: Vec<String> = pytext::split(query).iter().map(|word| word.replace('"', "\"\"")).collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        let quoted = |text: &str| format!("\"{text}\"");
        let wanted = if phrase {
            quoted(&words.join(" "))
        } else {
            words.iter().map(|word| quoted(word)).collect::<Vec<_>>().join(" OR ")
        };
        let found = rows(
            &self.connect()?,
            "SELECT c.*,bm25(clips_fts) AS fts_score FROM clips_fts
            JOIN clips c ON c.id=clips_fts.clip_id
            JOIN jobs j ON j.clip_id=c.id AND j.state='complete' WHERE clips_fts MATCH ?
            ORDER BY fts_score LIMIT ?",
            (wanted, limit),
            object,
        )?;
        self.with_pictures(found, "id")
    }

    pub fn embeddings(&self) -> Result<Vec<(i64, Vec<f64>)>> {
        let found: Vec<(i64, Vec<u8>, i64)> = rows(
            &self.connect()?,
            "SELECT a.clip_id,a.vector,a.dimension FROM artifacts a JOIN jobs j ON j.clip_id=a.clip_id
            WHERE a.stage='embedding' AND a.vector IS NOT NULL AND j.state='complete' ORDER BY a.id DESC",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for (clip, bytes, dimension) in found {
            if !seen.insert(clip) {
                continue;
            }
            if bytes.len() as i64 != dimension * 4 {
                let message = format!("unpack requires a buffer of {} bytes", dimension * 4);
                return Err(EngineError::new("error", message));
            }
            let (values, _) = bytes.as_chunks::<4>();
            result.push((clip, values.iter().map(|value| f64::from(f32::from_le_bytes(*value))).collect()));
        }
        Ok(result)
    }
}

fn filled(path: &Path) -> bool {
    path.metadata().is_ok_and(|file| file.len() > 0)
}

fn id(row: &Object) -> i64 {
    row["id"].as_i64().unwrap_or_default()
}

/// `row[new] = json.loads(row.pop(old))`
fn unpack(row: &mut Object, old: &str, new: &str) -> Result<()> {
    let text = row.shift_remove(old);
    row.insert(new.into(), pyjson::loads(text.as_ref().and_then(Json::as_str).unwrap_or_default())?);
    Ok(())
}
