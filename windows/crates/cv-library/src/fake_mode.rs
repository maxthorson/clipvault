//! `fake_mode.py`: keeps the made-up answers of the test models out of real libraries.
//!
//! `CLIPVAULT_FAKE_PROVIDERS=1` is for tests and interface work. Only a library that was
//! started with the test models may use them, and a real engine throws their results away.

use std::path::Path;

use cv_core::{Result, pytext};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::json;

use crate::logbook::Entry;
use crate::storage::{execute, rows, sqlite_error};
use crate::{Logbook, Storage, paths, speech};

/// The setting of a library that was started with the test models.
pub const MARK: &str = "testModels";
const MODEL_STAGES: &str = "('transcript','vision','game-identification','embedding')";

fn any(db: &Connection, sql: &str) -> Result<bool> {
    let found: Option<i64> = db.query_row(sql, [], |row| row.get(0)).optional().map_err(sqlite_error)?;
    Ok(found.is_some())
}

pub fn marked(storage: &Storage) -> Result<bool> {
    Ok(storage.get_setting(MARK)?.is_some_and(|mark| pytext::truthy(&mark)))
}

/// Why the test models may not be used here, or nothing. `standard` is where the app
/// keeps the library.
pub fn refusal(storage: &Storage, standard: Option<&Path>) -> Result<&'static str> {
    // Windows does not tell capitals apart here.
    let same = |folder: &Path| paths::order(&paths::resolve(folder)) == paths::order(&storage.data_dir);
    if standard.is_some_and(same) {
        return Ok("This is the app's own library. Set CLIPVAULT_DATA_DIR to a temporary folder to use test models.");
    }
    let db = storage.connect()?;
    let real = format!("SELECT 1 FROM artifacts WHERE stage IN {MODEL_STAGES} AND provider<>'fake' LIMIT 1");
    if any(&db, &real)? {
        return Ok("This library holds results from the real models.");
    }
    if !marked(storage)? && any(&db, "SELECT 1 FROM clips LIMIT 1")? {
        return Ok("This library was not started with test models.");
    }
    Ok("")
}

/// Removes everything the test models made, and queues the clips that showed it.
///
/// Files, folders, favorites and names stay. Results the real models made earlier come
/// back into use. Returns how many clips have to be analyzed again.
pub fn discard_results(storage: &Storage) -> Result<usize> {
    if !any(&storage.connect()?, "SELECT 1 FROM artifacts WHERE provider='fake' LIMIT 1")? {
        return Ok(0);
    }
    storage.write(|db| {
        let shown = format!(
            "SELECT DISTINCT clip_id FROM artifacts WHERE provider='fake' AND id IN
            (SELECT MAX(id) FROM artifacts WHERE stage IN {MODEL_STAGES} GROUP BY clip_id,stage)"
        );
        let clips: Vec<i64> = rows(db, &shown, [], |row| row.get(0))?;
        execute(db, "DELETE FROM artifacts WHERE provider='fake'", [])?;
        // The summary and tags name the models they were made from.
        execute(db, "DELETE FROM artifacts WHERE stage='synthesis' AND instr(prompt_version,'|fake|')", [])?;
        for clip in &clips {
            for change in [
                "DELETE FROM artifacts WHERE clip_id=? AND stage IN ('taxonomy','taxonomy-shadow')",
                "DELETE FROM tag_assignments WHERE clip_id=?",
                "UPDATE clips SET transcript='',summary='',tags='',onscreen_text='',
                    characters='',locations='',notable='' WHERE id=?",
                "DELETE FROM clips_fts WHERE clip_id=?",
                "UPDATE jobs SET state='queued',error_code='',error_message='',
                    updated_at=CURRENT_TIMESTAMP WHERE clip_id=? AND state='complete'",
            ] {
                execute(db, change, [clip])?;
            }
        }
        Ok(clips.len())
    })
}

/// Queues silent clips whose mix was never listened to. See `speech::unheard`.
///
/// A clip whose file is away stays as it is, and is looked at again next time.
pub fn queue_unheard(storage: &Storage) -> Result<usize> {
    type Found = (i64, String, Option<String>, Option<String>);
    let sql = "SELECT j.id,c.filepath,json_extract(t.payload_json,'$.text'),
            json_extract(p.payload_json,'$.recording.tracks')
        FROM jobs j JOIN clips c ON c.id=j.clip_id
        JOIN artifacts t ON t.id=(SELECT MAX(id) FROM artifacts WHERE clip_id=c.id AND stage='transcript')
        JOIN artifacts p ON p.id=(SELECT MAX(id) FROM artifacts WHERE clip_id=c.id AND stage='probe')
        WHERE j.state='complete' AND t.prompt_version=?";
    let read = |row: &Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
    let mut found: Vec<Found> = rows(&storage.connect()?, sql, [speech::EARLIER], read)?;
    found.retain(|(_, path, text, tracks)| {
        !speech::has_words(text.as_deref().unwrap_or(""))
            && !speech::mixes(&speech::track_names(tracks.as_deref())).is_empty()
            && Path::new(path).is_file()
    });
    if found.is_empty() {
        return Ok(0);
    }
    storage.write(|db| {
        for (job, ..) in &found {
            let change = "UPDATE jobs SET state='queued',updated_at=CURRENT_TIMESTAMP WHERE id=? AND state='complete'";
            execute(db, change, [job])?;
        }
        Ok(found.len())
    })
}

/// Called when an engine with real models opens a library.
pub fn repair(storage: &Storage, log: &Logbook) -> Result<()> {
    let clips = |count: usize| format!("{count} clip{}", if count == 1 { "" } else { "s" });
    let discarded = discard_results(storage)?;
    if discarded > 0 {
        let message = format!(
            "The transcript and description of {} came from test models, so they were removed. \
             Scan the library to analyze them again.",
            clips(discarded)
        );
        log.add(Entry {
            level: "warning",
            source: "library",
            code: "test_results_removed",
            message: &message,
            detail: "Clip files, folders and favorites were not changed.",
            action: "rescan",
            ..Entry::default()
        });
    }
    if marked(storage)? {
        storage.set_setting(MARK, &json!(false))?;
    }
    let unheard = queue_unheard(storage)?;
    if unheard > 0 {
        let message = format!(
            "{} had no transcript, and part of the sound was never listened to. Scan the library to listen again.",
            clips(unheard)
        );
        log.add(Entry {
            level: "info",
            source: "library",
            code: "mix_unheard",
            message: &message,
            action: "rescan",
            ..Entry::default()
        });
    }
    Ok(())
}
