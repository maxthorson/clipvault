//! Asks Rust. See `parity::check`, and `cases.py` for what each kind means.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cv_core::{
    EmbeddingBatch, EmbeddingProvider, EngineError, JobState, Object, ProviderIdentity, Result, Transcript,
};
use cv_library::discovery::DiscoveryService;
use cv_library::speech::{self, Heard, Trouble, Troubles};
use cv_library::storage::FolderChange;
use cv_library::{Clock, Logbook, Storage, activity, fake_mode, filters, logbook, organize, recorders, recording, search};
use rusqlite::params_from_iter;
use rusqlite::types::{Value as Stored, ValueRef};
use serde_json::{Value, json};

#[test]
fn matches_python() {
    parity::check("cv-library", answer);
}

fn answer(kind: &str, input: &Value) -> Value {
    match kind {
        "library" => ask_library(input),
        "script" => ask_script(input),
        "redact" => {
            let private: BTreeSet<String> = strings(&input[2]).into_iter().collect();
            logbook::redact(text(&input[0]), input[1].as_object(), &private).into()
        }
        "diagnose" => activity::diagnose(text(&input[0]), text(&input[1]), text(&input[2]), text(&input[3])).into(),
        "help" => {
            let state = JobState::parse(text(&input[0])).unwrap();
            json!(activity::help_for(state, text(&input[1]), text(&input[2]), text(&input[3])))
        }
        "length" => activity::length(input[0].as_f64().unwrap()).into(),
        "count" => activity::count(whole(&input[0]), text(&input[1])).into(),
        "role" => recorders::role(text(&input[0])).into(),
        "recording" => recording::recording_info(Path::new(text(&input[0])), &input[1]).into(),
        "has words" => speech::has_words(input[0].as_str().unwrap_or("")).into(),
        "listen" => listen(input),
        "usable" => {
            let names = speech::texts(Some(&input[3]));
            speech::usable(input[0].as_object().unwrap(), text(&input[1]), whole(&input[2]) as usize, &names).into()
        }
        "transcript status" => speech::status(input[0].as_object(), text(&input[1]), text(&input[2])).into(),
        "nearest folders" => recorders::nearest_folders(Path::new(text(&input[0]))).into(),
        _ => panic!("no answer for {kind}"),
    }
}

fn listen(input: &Value) -> Value {
    let tracks = list(&input[0]);
    let paths: Vec<String> = (0..tracks.len()).map(|index| index.to_string()).collect();
    let order = Mutex::new(vec![]);
    let transcribe = |path: &Path, language: &str| {
        let index: usize = path.to_str().unwrap().parse().unwrap();
        order.lock().unwrap().push(json!([index, language]));
        let segments = list(&tracks[index][1]).clone();
        Ok(Transcript { text: text(&tracks[index][0]).into(), language: language.into(), segments })
    };
    let (found, noise) = speech::listen(
        &paths,
        &strings(&input[1]),
        input[2].as_f64().unwrap(),
        &troubles(&input[3]),
        transcribe,
        || Ok(()),
    )
    .unwrap();
    let heard = |track: &Heard| {
        let segments = track.segments.iter().map(|part| json!({"start": part.start, "end": part.end, "text": part.text}));
        json!([track.text, segments.collect::<Vec<_>>()])
    };
    json!([found.iter().map(heard).collect::<Vec<_>>(), noise, order.into_inner().unwrap()])
}

fn troubles(value: &Value) -> Troubles {
    let kind = |kind: &Value| match text(kind) {
        "silent" => Trouble::Silent,
        "unread" => Trouble::Unread,
        "partial" => Trouble::Partial,
        kind => panic!("no trouble {kind}"),
    };
    value.as_object().unwrap().iter().map(|(track, found)| (track.parse().unwrap(), kind(found))).collect()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn whole(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

fn strings(value: &Value) -> Vec<String> {
    list(value).iter().map(|value| text(value).into()).collect()
}

fn numbers(value: &Value) -> Option<Vec<f64>> {
    Some(value.as_array()?.iter().map(|value| value.as_f64().unwrap()).collect())
}

fn error(name: &str, message: &str) -> EngineError {
    EngineError::new(name.to_string().leak(), message)
}

/// The answer, or `{"error": [class, message]}`.
fn told(found: Result<Value>) -> Value {
    found.unwrap_or_else(|error| json!({"error": [error.code, error.message]}))
}

struct Embedder<'a>(&'a Value);

impl EmbeddingProvider for Embedder<'_> {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity::new("fake", "fake")
    }

    fn embed(&self, _: &[String]) -> Result<EmbeddingBatch> {
        match numbers(self.0) {
            Some(vector) => Ok(EmbeddingBatch { dimension: vector.len(), vectors: vec![vector] }),
            None => Err(error(text(&self.0["error"][0]), text(&self.0["error"][1]))),
        }
    }
}

/// `DEFAULT_MODELS`, with the older name of the last one.
const MODELS: &[(&str, &str)] = &[
    ("mlx-community/Qwen2.5-VL-7B-Instruct-4bit", "Qwen2.5-VL 7B 4-bit"),
    ("mlx-community/whisper-large-v3-turbo", "Whisper large-v3-turbo"),
    ("BAAI/bge-small-en-v1.5", "BGE Small English v1.5"),
    ("bge-small", "BGE Small English v1.5"),
    ("aac6fef/laya-mlx", "Laya typed decisions (MLX)"),
    ("knowledgator/gliclass-edge-v3.0", "GLiClass Edge v3"),
];

fn ask(db: &Arc<Storage>, asked: &Value) -> Result<Value> {
    let id = |index: usize| whole(&asked[index]);
    Ok(match text(&asked[0]) {
        kind @ ("search" | "brief search") => {
            let embedder = (!asked[3].is_null()).then(|| Embedder(&asked[3]));
            let embedder = embedder.as_ref().map(|embedder| embedder as &dyn EmbeddingProvider);
            let (rows, warning) = search::search(db, embedder, text(&asked[1]), id(2) as usize)?;
            if kind == "search" {
                json!([rows, warning])
            } else {
                json!([rows.iter().map(brief).collect::<Vec<_>>(), warning])
            }
        }
        "filtered" => json!(filters::filtered(db, text(&asked[1]), id(2) as usize)?),
        "jobs" => {
            let states: Vec<JobState> =
                strings(&asked[1]).iter().map(|state| JobState::parse(state).unwrap()).collect();
            json!(activity::job_rows(db, &states, asked[2].as_i64())?)
        }
        "activity" => activity::job_activity(db, &log(db), id(1), MODELS)?.into(),
        "clips" => json!(db.list_clips(id(1), id(2), asked[3].as_i64())?),
        "detail" => json!(db.get_clip_detail(id(1))?),
        "job" => json!(db.get_job(id(1))?),
        "folders" => json!(db.list_folders()?),
        "stats" => json!(db.library_stats()?),
        "facts" => json!(db.indexed_facts()?),
        "private" => json!(logbook::private_text(db, id(1))?),
        kind => panic!("no answer for {kind}"),
    })
}

fn brief(row: &Object) -> Value {
    let keys = ["id", "search_score", "matched_by", "matched_speech", "match_start", "match_title"];
    json!(keys.map(|key| row.get(key)))
}

fn log(db: &Arc<Storage>) -> Logbook {
    Logbook::new(db.clone(), Arc::new(|_, _| {}))
}

fn stored(value: &Value) -> Stored {
    match value {
        Value::Null => Stored::Null,
        Value::String(text) => text.clone().into(),
        Value::Number(number) => number.as_i64().map_or_else(|| number.as_f64().unwrap().into(), Stored::from),
        Value::Object(blob) => {
            let hex = text(&blob["hex"]);
            let byte = |at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
            Stored::Blob((0..hex.len()).step_by(2).map(byte).collect())
        }
        _ => panic!("not a stored value"),
    }
}

fn ask_library(input: &Value) -> Value {
    let folder = tempfile::tempdir().unwrap();
    let storage = Arc::new(Storage::open(folder.path()).unwrap());
    let db = storage.connect().unwrap();
    db.execute_batch("PRAGMA foreign_keys=OFF; BEGIN; DELETE FROM folders").unwrap();
    for (table, content) in input["tables"].as_object().unwrap() {
        let columns = strings(&content[0]);
        let marks = vec!["?"; columns.len()].join(",");
        let mut insert = db.prepare(&format!("INSERT INTO {table}({}) VALUES({marks})", columns.join(","))).unwrap();
        for row in list(&content[1]) {
            insert.execute(params_from_iter(list(row).iter().map(stored))).unwrap();
        }
    }
    db.execute_batch("COMMIT").unwrap();
    list(&input["asks"]).iter().map(|asked| told(ask(&storage, asked))).collect()
}

const TABLES: [&str; 14] = [
    "settings",
    "clips",
    "jobs",
    "artifacts",
    "clips_fts",
    "taxonomy_versions",
    "tag_assignments",
    "tag_proposals",
    "tag_proposal_support",
    "folders",
    "clip_folders",
    "highlights",
    "runs",
    "logs",
];

fn rows_of(storage: &Storage) -> Value {
    let db = storage.connect().unwrap();
    let mut tables = Object::new();
    for table in TABLES {
        let key = if table == "clips_fts" { "rowid AS rowid_," } else { "" };
        let mut query = db.prepare(&format!("SELECT {key}* FROM {table} ORDER BY rowid")).unwrap();
        let columns: Vec<String> = query.column_names().map(|name| name.replace("rowid_", "rowid")).collect();
        let read = |row: &rusqlite::Row| {
            let value = |index| match row.get_ref(index).unwrap() {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => number.into(),
                ValueRef::Real(number) => number.into(),
                ValueRef::Text(text) => std::str::from_utf8(text).unwrap().into(),
                ValueRef::Blob(bytes) => json!({"hex": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()}),
            };
            Ok((0..columns.len()).map(value).collect::<Value>())
        };
        let rows: Vec<Value> = query.query_map([], read).unwrap().map(|row| row.unwrap()).collect();
        tables.insert(table.into(), json!([columns, rows]));
    }
    tables.into()
}

/// What the app reads from any library.
fn reads(tables: &Value) -> Vec<Value> {
    let ids = |table: &str, most: usize| -> Vec<Value> {
        list(&tables[table][1]).iter().map(|row| row[0].clone()).take(most).collect()
    };
    let (clips, jobs, folders) = (ids("clips", 6), ids("jobs", 6), ids("folders", 3));
    let mut asks = vec![
        json!(["folders"]),
        json!(["stats"]),
        json!(["facts"]),
        json!(["clips", 50, 0, null]),
        json!(["clips", 2, 1, null]),
        json!(["jobs", [], null]),
        json!(["jobs", ["queued", "failed_retryable", "failed_terminal"], null]),
        json!(["activity", 9999]),
        json!(["job", 9999]),
    ];
    asks.extend(folders.iter().map(|folder| json!(["clips", 50, 0, folder])));
    asks.extend(jobs.iter().take(2).map(|job| json!(["job", job])));
    asks.extend(jobs.iter().map(|job| json!(["activity", job])));
    asks.extend(clips.iter().map(|clip| json!(["detail", clip])));
    asks.extend(clips.iter().take(2).map(|clip| json!(["private", clip])));
    asks
}

struct Script {
    folder: PathBuf,
    db: Arc<Storage>,
    log: Logbook,
}

impl Script {
    fn open(folder: &Path) -> Self {
        let db = Arc::new(Storage::open(&folder.join("data")).unwrap());
        Self { folder: folder.into(), log: log(&db), db }
    }

    fn run(&self, job: i64, steps: Vec<f64>, calls: &[Value]) -> Result<()> {
        let state = Mutex::new((0.0, 0));
        let clock: Clock = Arc::new(move || {
            let mut state = state.lock().unwrap();
            state.0 += steps[state.1 % steps.len()];
            state.1 += 1;
            state.0
        });
        let row = self
            .db
            .list_jobs(&[], Some(job))?
            .into_iter()
            .next()
            .ok_or_else(|| error("IndexError", "list index out of range"))?;
        let mut run = activity::Run::new(&self.db, &row, &self.log, clock);
        let _batch = self.log.batch(&format!("batch {job}"));
        for call in calls {
            let fault = || error(text(&call[1]), &self.told(&call[2])).with_detail(text(&call[3]));
            match text(&call[0]) {
                "enter" => run.enter(text(&call[1])),
                "work" => run.work(),
                "skip" => run.skip(),
                "missing" => run.missing(),
                "cancelled" => run.cancelled(),
                "close" => run.close(),
                "complete" => run.complete(call[1].as_object().unwrap()),
                "sound" => run.sound(whole(&call[1]) as usize, &troubles(&call[2])),
                "failed" => run.failed(&fault()),
                "hud_failed" => run.hud_failed(&fault()),
                name => panic!("no step {name}"),
            }
        }
        Ok(())
    }

    fn told(&self, message: &Value) -> String {
        text(message).replace("{folder}", self.folder.to_str().unwrap())
    }

    fn step(&mut self, step: &Value) -> Result<Value> {
        let id = |index: usize| whole(&step[index]);
        let path = |index: usize| self.folder.join(text(&step[index]));
        let folder = |values: &Value, change: &dyn Fn(FolderChange) -> Result<Object>| {
            let [name, icon, color] = ["name", "icon", "color"].map(|key| values.get(key).map(text));
            change(FolderChange { name, icon, color })
                .map(|row| json!(["id", "name", "icon", "color"].map(|key| &row[key])))
        };
        let db = &self.db;
        match text(&step[0]) {
            "open" => *self = Self::open(&self.folder),
            "write" => {
                std::fs::create_dir_all(path(1).parent().unwrap()).unwrap();
                std::fs::write(path(1), vec![b'x'; id(2) as usize]).unwrap();
            }
            "remove" => std::fs::remove_file(path(1)).map_err(|error| EngineError::file(&error, &path(1)))?,
            "discover" => return Ok(json!(db.discover_clip(&path(1), text(&step[2]), step[3] == true)?)),
            "artifact" => {
                let model = text(&step[4]);
                let model = match model.strip_prefix("real:") {
                    Some(model) => ProviderIdentity::new("real", model),
                    None => ProviderIdentity::new("fake", model),
                };
                let vector = numbers(&step[7]);
                db.put_artifact(
                    id(1),
                    text(&step[2]),
                    text(&step[3]),
                    &model,
                    &step[5],
                    text(&step[6]),
                    vector.as_deref(),
                )?;
            }
            "job" => {
                let state = JobState::parse(text(&step[2])).unwrap();
                db.transition_job(id(1), state, text(&step[3]), &self.told(&step[4]), step[5] == true)?;
            }
            "run" => self.run(id(1), numbers(&step[2]).unwrap(), list(&step[3]))?,
            "complete" => db.complete_clip(id(1), step[2].as_object().unwrap(), &[])?,
            "tags" => db.update_clip_tags(id(1), &strings(&step[2]))?,
            "create" => return folder(&step[1], &|values| db.create_folder(values)),
            "change" => return folder(&step[2], &|values| db.update_folder(id(1), values)),
            "delete" => db.delete_folder(id(1))?,
            "file" => db.assign_clip_to_folder(id(1), id(2))?,
            "unfile" => db.remove_clip_from_folder(id(1), id(2))?,
            "favorite" => db.set_favorite(id(1), step[2] == true)?,
            "setting" => db.set_setting(text(&step[1]), &step[2])?,
            "generate" => return Ok(json!(organize::generate(db)?)),
            "scan" => {
                let mut jobs = DiscoveryService::new(db.clone(), 30.0).scan(&path(1), true, None)?;
                jobs.sort();
                return Ok(json!(jobs));
            }
            "repair" => fake_mode::repair(db, &self.log)?,
            "refusal" => return Ok(fake_mode::refusal(db, None)?.into()),
            "unidentified" => return Ok(json!(db.unidentified_jobs(text(&step[1]))?)),
            name => panic!("no step {name}"),
        }
        Ok(Value::Null)
    }
}

fn ask_script(steps: &Value) -> Value {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let mut script = Script::open(&folder);
    let results: Vec<Value> = list(steps).iter().map(|step| told(script.step(step))).collect();
    // Every moment gets a fixed value, as in cases.py.
    let db = script.db.connect().unwrap();
    let (plain, zoned) = ("%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%SZ");
    for (table, column, form) in [
        ("clips", "created_at", plain),
        ("clips", "updated_at", plain),
        ("jobs", "created_at", plain),
        ("jobs", "updated_at", plain),
        ("artifacts", "created_at", plain),
        ("folders", "created_at", plain),
        ("folders", "updated_at", plain),
        ("clip_folders", "created_at", plain),
        ("runs", "started_at", zoned),
        ("runs", "finished_at", zoned),
        ("logs", "at", zoned),
    ] {
        let moment = format!("strftime('{form}','2026-01-01','+'||rowid||' seconds')");
        db.execute(&format!("UPDATE {table} SET {column}={moment} WHERE {column} IS NOT NULL"), []).unwrap();
    }
    db.execute_batch("UPDATE clips SET mtime=0; UPDATE logs SET batch=''").unwrap();
    let tables = rows_of(&script.db);
    let answers: Vec<Value> = reads(&tables).iter().map(|asked| told(ask(&script.db, asked))).collect();
    let found = json!([results, tables, answers]).to_string();
    serde_json::from_str(&found.replace(folder.to_str().unwrap(), "/clips")).unwrap()
}
