//! `activity.py`: what happened to each clip, in words and times.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use cv_core::pytext::{self, commas, round, round_int, truthy};
use cv_core::{EngineError, JobState, Json, Object, Result, pyjson};
use cv_rules::data::{number, objects, text, texts};
use cv_rules::places;
use indexmap::IndexMap;
use rusqlite::{params, params_from_iter, types::Value};
use serde_json::json;

use crate::logbook::{self, Entry, QUOTED, now, private_text, redact};
use crate::speech::{Trouble, Troubles};
use crate::storage::{execute, first, object, rows};
use crate::{Clock, Logbook, Storage};

/// (level, source, message, help, action) of a problem code, `PROBLEMS`.
pub type Problem = (&'static str, &'static str, &'static str, &'static str, &'static str);

const STAGES: [(&str, &str); 7] = [
    ("probing", "Read the file"),
    ("game", "Identify the game"),
    ("vision", "Watch the video"),
    ("audio", "Transcribe speech"),
    ("hud", "Read on-screen text"),
    ("synthesis", "Write title and tags"),
    ("embedding", "Prepare search"),
];
/// (stored result, the stage that makes it)
const ARTIFACTS: [(&str, &str); 7] = [
    ("probe", "probing"),
    ("game-identification", "game"),
    ("vision", "vision"),
    ("transcript", "audio"),
    ("hud", "hud"),
    ("synthesis", "synthesis"),
    ("embedding", "embedding"),
];
const IDENTIFIED: &[(&str, &str)] = &[
    ("recorder", "Recorder metadata"),
    ("filename", "File name"),
    ("layout", "Screen layout"),
    ("vision", "Video model"),
    ("recorder + layout", "Recorder metadata and screen layout"),
    ("filename + layout", "File name and screen layout"),
    ("recorder + filename", "Recorder metadata and file name"),
    ("vision + layout", "Video model and screen layout"),
    ("vision + label", "Video model and the clip's label"),
    ("unresolved", "Not enough evidence"),
    ("vision + screen text", "Video model and on-screen text"),
    ("vision + name", "Video model and the file or folder name"),
    ("vision, whole clip", "Video model, across the whole clip"),
    ("filename + screen text", "File name and on-screen text"),
    ("folder + screen text", "Folder name and on-screen text"),
    ("conflict", "The label and the picture disagree"),
];
const KEEP_RUNS: i64 = 10;
const SLOW_FACTOR: f64 = 3.0;
const SLOW_SECONDS: f64 = 60.0;
const SLOW_SAMPLES: usize = 5;
const CANCELLED: &str = "This clip was stopped before it finished. Retry it to continue from the last saved step.";

const PROBLEMS: &[(&str, Problem)] = &[
    (
        "source_missing",
        (
            "warning",
            "library",
            "{clip} could not be found, so it was not indexed. Its drive may be disconnected.",
            "Connect the drive that holds this clip, then scan again.",
            "rescan",
        ),
    ),
    (
        "access_denied",
        (
            "error",
            "library",
            "Clipvault does not have permission to open {clip}.",
            "Choose the clips folder again to give Clipvault access, then retry this clip.",
            "chooseFolder",
        ),
    ),
    (
        "ffmpeg_missing",
        (
            "error",
            "media",
            "{clip} could not be opened because FFmpeg is not installed.",
            "Install FFmpeg, then retry this clip.",
            "installFFmpeg",
        ),
    ),
    (
        "file_unreadable",
        (
            "error",
            "media",
            "{clip} could not be read. The file may be damaged or still being saved.",
            "Check that this clip plays in another app, then retry it.",
            "retryClip",
        ),
    ),
    (
        "audio_unreadable",
        (
            "error",
            "media",
            "The sound in {clip} could not be read, so the clip was not finished.",
            "Check that this clip plays with sound in another app, then retry it.",
            "retryClip",
        ),
    ),
    (
        "media_timeout",
        (
            "error",
            "media",
            "{clip} took too long to read. A slow drive can cause this.",
            "Retry this clip. If it happens again, copy it to a faster drive first.",
            "retryClip",
        ),
    ),
    (
        "disk_full",
        (
            "error",
            "engine",
            "{clip} could not be finished because the disk is full.",
            "Free up some disk space, then retry this clip.",
            "retryClip",
        ),
    ),
    (
        "out_of_memory",
        (
            "error",
            "models",
            "{clip} needed more memory than was free.",
            "Close other large apps or unload the models, then retry this clip.",
            "unloadModels",
        ),
    ),
    (
        "models_missing",
        (
            "error",
            "models",
            "{clip} could not be indexed because a model is not downloaded.",
            "Download the models in Settings, then retry this clip.",
            "downloadModels",
        ),
    ),
    (
        "engine_incomplete",
        (
            "error",
            "engine",
            "{clip} could not be indexed because part of the engine is not installed.",
            "Install the latest Clipvault build, then retry this clip.",
            "retryClip",
        ),
    ),
    (
        "interrupted",
        (
            "warning",
            "pipeline",
            "{clip} was interrupted before it finished. The parts already done were kept.",
            "Retry this clip. It continues from the last saved step.",
            "retryClip",
        ),
    ),
    (
        "vision_failed",
        (
            "error",
            "models",
            "The video model stopped while watching {clip}, so the clip was not finished.",
            "Retry this clip. The parts already done are kept.",
            "retryClip",
        ),
    ),
    (
        "speech_failed",
        (
            "error",
            "models",
            "The speech model stopped while listening to {clip}, so the clip was not finished.",
            "Retry this clip. The parts already done are kept.",
            "retryClip",
        ),
    ),
    (
        "search_failed",
        (
            "error",
            "models",
            "{clip} could not be prepared for search, so it was not finished.",
            "Retry this clip. The parts already done are kept.",
            "retryClip",
        ),
    ),
    (
        "clip_failed",
        (
            "error",
            "pipeline",
            "{clip} could not be finished.",
            "Retry this clip. The parts already done are kept.",
            "retryClip",
        ),
    ),
];

pub fn known_problem(code: &str) -> Option<Problem> {
    find(PROBLEMS, code)
}

fn find<T: Copy>(pairs: &[(&str, T)], key: &str) -> Option<T> {
    pairs.iter().find(|(known, _)| *known == key).map(|(_, value)| *value)
}

fn label(stage: &str) -> &'static str {
    find(&STAGES, stage).unwrap_or_default()
}

/// The records of one attempt at a clip. No method can fail or disturb the work.
pub struct Run<'a> {
    storage: &'a Storage,
    log: &'a Logbook,
    clock: Clock,
    clip: Object,
    id: Option<i64>,
    stages: IndexMap<String, Object>,
    current: String,
    began: f64,
    since: f64,
}

impl<'a> Run<'a> {
    pub fn new(storage: &'a Storage, job: &Object, log: &'a Logbook, clock: Clock) -> Self {
        let clip = [("id", "clip_id"), ("filename", "filename"), ("filepath", "filepath")];
        let clip = clip.map(|(key, from)| (key.to_string(), job.get(from).cloned().unwrap_or_default()));
        let clip: Object = clip.into_iter().collect();
        let began = clock();
        log.attach(Some(&clip));
        let (stages, current) = Default::default();
        Self { storage, log, clock, clip, id: None, stages, current, began, since: began }
    }

    fn save(&mut self, outcome: &str, problem: &str) -> Result<()> {
        let clip = self.clip["id"].as_i64();
        let ended = outcome != "running";
        let known = self.id;
        let stages: Object = self.stages.iter().map(|(key, stage)| (key.clone(), stage.clone().into())).collect();
        let id = self.storage.write(|db| {
            let id = match known {
                Some(id) => id,
                None => {
                    execute(db, "INSERT INTO runs(clip_id,started_at) VALUES(?,?)", params![clip, now()])?;
                    let id = db.last_insert_rowid();
                    let sql = "DELETE FROM runs WHERE clip_id=? AND id NOT IN
                        (SELECT id FROM runs WHERE clip_id=? ORDER BY id DESC LIMIT ?)";
                    execute(db, sql, params![clip, clip, KEEP_RUNS])?;
                    id
                }
            };
            let stages = pyjson::dumps(&Json::Object(stages), pyjson::PLAIN);
            let finished = ended.then(now);
            let seconds = ended.then(|| round((self.clock)() - self.began, 2));
            let sql = "UPDATE runs SET stages=?,outcome=?,problem=?,finished_at=?,seconds=? WHERE id=?";
            execute(db, sql, params![stages, outcome, problem, finished, seconds, id])?;
            Ok(id)
        })?;
        self.id = Some(id);
        Ok(())
    }

    fn leave(&mut self, state: &str) {
        let Some(stage) = self.stages.get_mut(&self.current) else { return };
        let now = (self.clock)();
        stage.insert("seconds".into(), round(number(stage.get("seconds")) + now - self.since, 2).into());
        let mark = if state.is_empty() { stage.shift_remove("mark") } else { None };
        let mark = mark.as_ref().and_then(Json::as_str).unwrap_or(state);
        let worked = if stage.contains_key("worked") { "done" } else { "reused" };
        stage.insert("state".into(), if mark.is_empty() { worked } else { mark }.into());
        self.current.clear();
        self.since = now;
    }

    fn mark(&mut self, key: &str, value: Json) -> bool {
        let stage = self.stages.get_mut(&self.current);
        stage.map(|stage| stage.insert(key.into(), value)).is_some()
    }

    /// Begins a stage: probing, game, vision, audio, hud, synthesis or embedding.
    pub fn enter(&mut self, key: &str) {
        let paused = self.current.clone();
        self.leave("");
        let place = |key: &str| STAGES.iter().position(|(stage, _)| *stage == key);
        if place(key) < place(&paused) {
            // Tags are chosen before the on-screen text is read, the title after.
            self.stages[&paused].insert("state".into(), "waiting".into());
        }
        self.stages.entry(key.into()).or_default().insert("state".into(), "running".into());
        self.current = key.into();
        let _ = self.save("running", "");
    }

    /// The saved result did not fit, so this stage really runs.
    pub fn work(&mut self) {
        self.mark("worked", true.into());
    }

    pub fn skip(&mut self) {
        self.mark("mark", "skipped".into());
    }

    /// Says what the transcript leaves out.
    pub fn sound(&mut self, noise: usize, trouble: &Troubles) {
        if noise > 0 {
            let facts = Object::from_iter([("segments".into(), noise.into())]);
            logbook::model_event(self.log, "transcription", "noise", &facts);
        }
        let unread = trouble.iter().filter(|(_, kind)| **kind != Trouble::Silent).map(|(track, kind)| {
            let how = if *kind == Trouble::Partial { "read in part" } else { "not read" };
            format!("Track {}: {how}", track + 1)
        });
        let unread: Vec<String> = unread.collect();
        if !unread.is_empty() {
            self.log.add(Entry {
                level: "warning",
                source: "media",
                code: "audio_incomplete",
                message: "Some of the sound in {clip} could not be read, so its transcript may be incomplete.",
                detail: &unread.join(" · "),
                clip: Some(&self.clip),
                action: "retryClip",
                ..Entry::default()
            });
        }
    }

    pub fn hud_failed(&mut self, error: &EngineError) {
        if self.mark("mark", "failed".into()) {
            self.log.add(Entry {
                level: "warning",
                source: "pipeline",
                code: "hud_failed",
                message: "On-screen text in {clip} could not be read, so its kills, deaths or map may be missing.",
                clip: Some(&self.clip),
                action: "retryClip",
                error: Some(error),
                ..Entry::default()
            });
        }
    }

    pub fn no_picture(&mut self, error: &EngineError) {
        self.log.add(Entry {
            level: "warning",
            source: "media",
            code: "no_picture",
            message: "No picture could be made for {clip}. The clip itself is not affected.",
            clip: Some(&self.clip),
            action: "retryClip",
            error: Some(error),
            ..Entry::default()
        });
    }

    pub fn missing(&mut self) {
        let folder = Path::new(text(&self.clip, "filepath")).parent().unwrap_or(Path::new(""));
        if folder.as_os_str().is_empty() || folder.is_dir() {
            return self.report("source_missing", None);
        }
        // An unplugged drive takes every clip with it. Say so once, with a count.
        self.log.attach(None);
        self.log.add(Entry {
            level: "warning",
            source: "library",
            code: "clips_unavailable",
            message: "Clips were skipped because the drive or folder that holds them is not connected.",
            action: "rescan",
            ..Entry::default()
        });
    }

    fn report(&self, code: &str, error: Option<&EngineError>) {
        let Some((level, source, message, _, action)) = known_problem(code) else { return };
        let stage = if self.current.is_empty() { String::new() } else { format!("Stage: {}", label(&self.current)) };
        self.log.add(Entry { level, source, code, message, detail: &stage, clip: Some(&self.clip), action, error });
    }

    pub fn cancelled(&mut self) {
        // The stage did not finish. It waits for the next run.
        self.leave("waiting");
        let _ = self.save("cancelled", "");
    }

    pub fn failed(&mut self, error: &EngineError) {
        let code = problem(error, &self.current, Some(Path::new(text(&self.clip, "filepath"))));
        self.report(code, Some(error));
        self.leave("failed");
        let _ = self.save("failed", code);
    }

    pub fn complete(&mut self, metadata: &Object) {
        self.leave("");
        if self.save("complete", "").is_err() {
            return;
        }
        let seconds = (self.clock)() - self.began;
        let empty = Object::new();
        let facts = metadata.get("highlights").and_then(Json::as_object).unwrap_or(&empty);
        let moments = moments(facts).len() as i64;
        let worked: Vec<(&str, f64)> = STAGES
            .iter()
            .filter_map(|(key, label)| Some((*label, self.stages.get(*key)?)))
            .filter(|(_, stage)| text(stage, "state") == "done")
            .map(|(label, stage)| (label, number(stage.get("seconds"))))
            .collect();
        let found = if moments > 0 { format!(" with {}", count(moments, "moment")) } else { String::new() };
        let took = if worked.is_empty() {
            "Every step was already saved.".into()
        } else {
            format!("It took {}.", length(seconds))
        };
        let duration = number(metadata.get("duration"));
        let mut parts = vec![format!("{seconds:.1} s for a {duration:.0} s clip")];
        parts.extend(
            worked.iter().filter(|(_, spent)| *spent >= 0.05).map(|(label, spent)| format!("{label} {spent:.1} s")),
        );
        self.log.add(Entry {
            level: "info",
            source: "pipeline",
            code: "clip_finished",
            message: &format!("{{clip}} is ready{found}. {took}"),
            detail: &parts.join(" · "),
            clip: Some(&self.clip),
            ..Entry::default()
        });
        if !worked.is_empty() && metadata.get("game").is_none_or(|game| game == "Unknown") {
            let why = if text(facts, "game_source") == "conflict" {
                "the clip's label and its picture point to different games"
            } else {
                "neither the file nor the picture gave enough evidence"
            };
            self.log.add(Entry {
                level: "warning",
                source: "pipeline",
                code: "game_unknown",
                message: &format!(
                    "The game in {{clip}} is unknown because {why}. Game-specific moments may be missing."
                ),
                clip: Some(&self.clip),
                action: "openClip",
                ..Entry::default()
            });
        }
        let _ = self.slow();
    }

    fn slow(&self) -> Result<()> {
        let done = |stage: &Object| text(stage, "state") == "done";
        let spent = |stage: &Object| number(stage.get("seconds"));
        let long: Vec<(&String, f64)> = self
            .stages
            .iter()
            .filter(|(_, stage)| done(stage) && spent(stage) > SLOW_SECONDS)
            .map(|(key, stage)| (key, spent(stage)))
            .collect();
        if long.is_empty() {
            return Ok(());
        }
        let sql = "SELECT stages FROM runs WHERE outcome='complete' AND id<>? ORDER BY id DESC LIMIT 30";
        let recent = rows(&self.storage.connect()?, sql, [self.id], |row| row.get::<_, String>(0))?;
        let recent: Vec<Object> = recent.iter().map(|stages| pyjson::loads_object(stages)).collect::<Result<_>>()?;
        for (key, seconds) in long {
            let past = recent.iter().filter_map(|stages| stages.get(key)?.as_object());
            let mut usual: Vec<f64> = past.filter(|stage| done(stage)).map(spent).collect();
            if usual.len() < SLOW_SAMPLES {
                continue;
            }
            usual.sort_by(f64::total_cmp);
            let middle = usual.len() / 2;
            let median = if usual.len() % 2 == 1 { usual[middle] } else { (usual[middle - 1] + usual[middle]) / 2.0 };
            if seconds > SLOW_FACTOR * median {
                let computer = if cfg!(windows) { "PC" } else { "Mac" };
                self.log.add(Entry {
                    level: "warning",
                    source: "pipeline",
                    code: "stage_slow",
                    message: &format!(
                        "“{}” was much slower than usual for {{clip}}. \
                        A long clip, a busy {computer} or a slow drive can cause this.",
                        label(key)
                    ),
                    detail: &format!("{seconds:.0} s, recent median {median:.0} s"),
                    clip: Some(&self.clip),
                    ..Entry::default()
                });
            }
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.log.attach(None);
    }
}

// What an error says, on a Mac and on a PC.
const TOOL: &str =
    r#"(?:No such file or directory|\[WinError [23]\][^'"\n]*): ['"](?:[^'"]*[/\\])?ff(?:mpeg|probe)(?:\.exe)?['"]"#;
const FULL: &str = r"no space left|disk is full|disk full|not enough disk|not enough space|\[WinError (?:39|112)\]";
const MEMORY: &str = r"out ?of ?(?:(?:device|host|video) ?)?memory|insufficient memory|(?:failed|unable) to allocate|attempting to allocate|\[WinError (?:8|14|1455)\]";
const DENIED: &str = r"operation not permitted|permission denied|access is denied|\[WinError 5\]";

/// A problem code for an error. `extra` is what a tool printed.
///
/// Windows words its errors in the language of the PC, so its error numbers count as well.
pub fn diagnose(name: &str, message: &str, stage: &str, extra: &str) -> &'static str {
    let said = format!("{message} {extra}");
    match name {
        "source_missing" => return "source_missing",
        "interrupted" => return "interrupted",
        _ => {}
    }
    if re!(search, TOOL).matches(&said) {
        return "ffmpeg_missing";
    }
    // File names are quoted. They must not decide what went wrong.
    let said = QUOTED.replace_all(&said, " ").into_owned();
    if re!(search_any_case, FULL).matches(&said) {
        "disk_full"
    } else if name == "MemoryError" || re!(search_any_case, MEMORY).matches(&said) {
        "out_of_memory"
    } else if ["ModelDownloadError", "OfflineModelError", "LocalEntryNotFoundError"].contains(&name)
        || said.contains("is not downloaded")
    {
        "models_missing"
    } else if ["ImportError", "ModuleNotFoundError"].contains(&name) {
        "engine_incomplete"
    } else if name == "PermissionError" || re!(search_any_case, DENIED).matches(&said) {
        "access_denied"
    } else if said.contains("timed out after") {
        "media_timeout"
    } else if stage == "audio" && name == "MediaError" || re!(search_any_case, "audio track").matches(&said) {
        "audio_unreadable"
    } else if name == "MediaError" {
        "file_unreadable"
    } else {
        match stage {
            "game" | "vision" => "vision_failed",
            "audio" => "speech_failed",
            "embedding" => "search_failed",
            _ => "clip_failed",
        }
    }
}

/// `diagnose` for an error, or "source_missing" if the clip's file is gone.
pub fn problem(error: &EngineError, stage: &str, source: Option<&Path>) -> &'static str {
    if source.is_some_and(|source| !source.as_os_str().is_empty() && !source.exists()) {
        return "source_missing";
    }
    diagnose(error.code, &error.message, stage, &error.detail)
}

/// `{text, action}` for a job that needs the person.
pub fn help_for(state: JobState, code: &str, message: &str, known: &str) -> Option<Object> {
    let known = match state {
        JobState::Cancelled => "",
        JobState::Unavailable => "source_missing",
        JobState::FailedRetryable | JobState::FailedTerminal if code == "interrupted" => code,
        JobState::FailedRetryable | JobState::FailedTerminal => known,
        _ => return None,
    };
    let (text, action) = if state == JobState::Cancelled {
        (CANCELLED, "retryClip")
    } else {
        let (_, _, _, text, action) =
            known_problem(known).or_else(|| known_problem(diagnose(code, message, "", "")))?;
        (text, action)
    };
    Some([("text", text), ("action", action)].map(|(key, value)| (key.into(), value.into())).into_iter().collect())
}

/// A duration in words.
pub fn length(seconds: f64) -> String {
    if seconds < 1.0 {
        "under 1 s".into()
    } else if seconds < 59.5 {
        format!("{} s", round_int(seconds))
    } else {
        format!("{:.1} min", seconds / 60.0).replace(".0 min", " min")
    }
}

/// `1 clip`, `1,200 clips`
pub fn count(n: i64, noun: &str) -> String {
    let noun = match noun {
        _ if n == 1 => noun.into(),
        "victory" => "victories".into(),
        "clutch" => "clutches".into(),
        _ => format!("{noun}s"),
    };
    format!("{} {noun}", commas(n))
}

/// The events worth counting.
fn moments(facts: &Object) -> Vec<&Object> {
    let kind = |event: &Object| event.get("kind").or(event.get("type")).cloned();
    objects(facts, "events").into_iter().filter(|event| kind(event) != Some("buy phase".into())).collect()
}

/// A map heading in a game without a catalog is free text from the screen.
fn map<'a>(game: &str, facts: &'a Object) -> &'a str {
    let name = text(facts, "map_name");
    let listed = || places::maps().get(&pytext::casefold(game)).is_some_and(|names| names.iter().any(|n| n == name));
    if text(facts, "map_source") != "HUD" || listed() { name } else { "" }
}

/// The title and the number of moments, from the facts that `job_rows` reads.
fn headline(game: &str, facts: Option<&str>) -> Result<(String, i64)> {
    let Some(facts) = facts else { return Ok(Default::default()) };
    let values = pyjson::loads(facts)?;
    let keys = ["title", "events", "map_name", "map_source"];
    let part = |(index, key): (usize, &str)| (key.to_string(), values.get(index).cloned().unwrap_or_default());
    let facts: Object = keys.into_iter().enumerate().map(part).collect();
    let (mut title, name) = (text(&facts, "title").to_string(), text(&facts, "map_name"));
    if !name.is_empty() && map(game, &facts).is_empty() {
        title = title.replace(&format!(" on {name}"), "").replace(&format!(" · {name}"), "");
    }
    Ok((title, moments(&facts).len() as i64))
}

/// Jobs with what a list needs. No states means every state.
pub fn job_rows(storage: &Storage, states: &[JobState], job: Option<i64>) -> Result<Vec<Object>> {
    let (mut tests, mut values) = (vec![], Vec::<Value>::new());
    if !states.is_empty() {
        tests.push(format!("j.state IN ({})", vec!["?"; states.len()].join(",")));
        values.extend(states.iter().map(|state| state.as_str().to_string().into()));
    }
    if let Some(job) = job {
        tests.push("j.id=?".into());
        values.push(job.into());
    }
    let only = if tests.is_empty() { String::new() } else { format!("WHERE {}", tests.join(" AND ")) };
    let sql = format!(
        "SELECT j.*,c.filepath,c.filename,c.game,c.duration,c.thumbnail_path,
            json_extract(h.facts,'$.title','$.events','$.map_name','$.map_source') AS facts,
            EXISTS(SELECT 1 FROM clip_folders cf JOIN folders f ON f.id=cf.folder_id
                   WHERE cf.clip_id=c.id AND f.kind='favorites') AS favorite,
            r.started_at,r.finished_at,r.problem,
            (SELECT seconds FROM runs WHERE clip_id=c.id AND seconds IS NOT NULL ORDER BY id DESC LIMIT 1) AS seconds
        FROM jobs j JOIN clips c ON c.id=j.clip_id LEFT JOIN highlights h ON h.clip_id=c.id
        LEFT JOIN runs r ON r.id=(SELECT MAX(id) FROM runs WHERE clip_id=c.id)
        {only} ORDER BY j.created_at,j.id"
    );
    let found = rows(&storage.connect()?, &sql, params_from_iter(values), object)?;
    let mut found = storage.with_pictures(found, "clip_id")?;
    for row in &mut found {
        let facts = row.shift_remove("facts");
        let (title, moments) = headline(text(row, "game"), facts.as_ref().and_then(Json::as_str))?;
        let known = row.shift_remove("problem").unwrap_or_default();
        let (code, message) = (text(row, "error_code"), text(row, "error_message"));
        let state = JobState::parse(text(row, "state"));
        let help = state.and_then(|state| help_for(state, code, message, known.as_str().unwrap_or_default()));
        let message = if message.is_empty() {
            None
        } else {
            // The engine's own notes hold no speech, and a lost drive can hold thousands of clips.
            let plain = ["source_missing", "interrupted"].contains(&code);
            let clip = number(row.get("clip_id")) as i64;
            let private = if plain { Default::default() } else { private_text(storage, clip)? };
            Some(redact(message, Some(row), &private))
        };
        let favorite = row.get("favorite").is_some_and(truthy);
        for (key, value) in [
            ("title", title.into()),
            ("moment_count", moments.into()),
            ("favorite", favorite.into()),
            ("help", help.map_or(Json::Null, Json::Object)),
        ] {
            row.insert(key.into(), value);
        }
        if let Some(message) = message {
            row.insert("error_message".into(), message.into());
        }
    }
    Ok(found)
}

/// How many words were said, on how many tracks.
fn speech(segments: &Json) -> (i64, i64) {
    let mut spoken: HashMap<String, i64> = HashMap::new();
    for segment in segments.as_array().into_iter().flatten() {
        let said = segment.get("text").map(pytext::str).unwrap_or_default();
        let track = segment.get("track").map_or("0".into(), Json::to_string);
        *spoken.entry(track).or_default() += pytext::split(&said).len() as i64;
    }
    (spoken.values().sum(), spoken.values().filter(|words| **words > 0).count() as i64)
}

fn tally<'a>(events: impl Iterator<Item = &'a &'a Object>) -> String {
    // A won round and a won match share a type. Their titles tell them apart.
    let mut counts: IndexMap<String, i64> = IndexMap::new();
    for event in events {
        let known = |key: &str| event.get(key).filter(|value| truthy(value));
        let title = known("result").or(known("level")).and(known("title"));
        let kind = || known("kind").or(event.get("type")).map(pytext::str).unwrap_or_default();
        *counts.entry(title.map_or_else(kind, |title| pytext::str(title).to_lowercase())).or_default() += 1;
    }
    let word = |(kind, n): (&String, &i64)| match kind.contains(' ') {
        false => count(*n, kind),
        true if *n > 1 => format!("{kind} ×{n}"),
        true => kind.clone(),
    };
    counts.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// Everything the activity pane shows about one clip. `models` holds (id, name to show),
/// which Python takes from `model_names`. Older results call the search model `bge-small`.
pub fn job_activity(storage: &Storage, log: &Logbook, job: i64, models: &[(&str, &str)]) -> Result<Object> {
    let unknown = || EngineError::key(&format!("unknown job {job}"));
    let job = job_rows(storage, &[], Some(job))?.into_iter().next().ok_or_else(unknown)?;
    let clip = number(job.get("clip_id")) as i64;
    let db = storage.connect()?;
    // Whole payloads can be large. Read only the fields shown here.
    let sql = format!(
        "SELECT stage,model_id,created_at,json_extract(payload_json,'$.sample_count') AS frames,
            json_extract(payload_json,'$.audio_streams') AS streams,
            json_extract(payload_json,'$.duration') AS duration,
            json_extract(payload_json,'$.game') AS game,json_extract(payload_json,'$.source') AS source,
            CASE stage WHEN 'transcript' THEN json_extract(payload_json,'$.segments') END AS segments
        FROM artifacts WHERE clip_id=? AND stage IN ({}) ORDER BY id",
        ARTIFACTS.map(|(stage, _)| format!("'{stage}'")).join(",")
    );
    let found: HashMap<String, Object> =
        rows(&db, &sql, [clip], object)?.into_iter().map(|row| (text(&row, "stage").to_string(), row)).collect();
    let sql = "SELECT created_at,json_extract(payload_json,'$.segment_index') AS part,
        json_extract(payload_json,'$.segment_count') AS parts FROM artifacts
        WHERE clip_id=? AND stage LIKE 'vision-segment-%' ORDER BY id DESC LIMIT 1";
    let segment = first(&db, sql, [clip], object)?;
    let runs = rows(&db, "SELECT * FROM runs WHERE clip_id=? ORDER BY id DESC LIMIT ?", [clip, KEEP_RUNS], object)?;
    let facts = first(&db, "SELECT facts FROM highlights WHERE clip_id=?", [clip], |row| row.get::<_, String>(0))?;
    let facts = facts.map(|facts| pyjson::loads_object(&facts)).transpose()?.unwrap_or_default();
    let tags = first(&db, "SELECT tags FROM clips WHERE id=?", [clip], |row| row.get::<_, String>(0))?;
    let tags = tags.unwrap_or_default();
    let tags = pytext::unique(tags.split(',').map(pytext::strip).filter(|tag| !tag.is_empty()));

    let value = |stage: &str, key: &str| found.get(stage).and_then(|row| row.get(key)).filter(|value| !value.is_null());
    let whole = |value: &Json| value.as_i64().unwrap_or_default();
    let events = moments(&facts);
    let said = value("transcript", "segments").and_then(Json::as_str).unwrap_or("[]");
    let (words, voices) = speech(&pyjson::loads(said)?);
    let streams = value("probe", "streams").map(whole);
    let source = match text(&facts, "game_source") {
        "" => value("game-identification", "source").and_then(Json::as_str).unwrap_or_default(),
        source => source,
    };
    let identified = find(IDENTIFIED, source).map_or_else(|| pytext::capitalize(source), String::from);
    let place = map(text(&job, "game"), &facts);

    let latest = runs.first();
    let outcome = latest.map_or("", |run| text(run, "outcome"));
    let timed = latest.map(|run| pyjson::loads_object(text(run, "stages"))).transpose()?.unwrap_or_default();
    let present: HashSet<&str> =
        ARTIFACTS.iter().filter(|(stage, _)| found.contains_key(*stage)).map(|(_, key)| *key).collect();
    let mut stages = vec![];
    for (key, label) in STAGES {
        let mut note = match key {
            "probing" if present.contains(key) => {
                let mut parts = vec![format!("{:.0} s", number(value("probe", "duration")))];
                parts.extend(streams.map(|streams| count(streams, "audio track")));
                parts.join(", ")
            }
            "game" => identified.clone(),
            "vision" => {
                let frames = value("vision", "frames").map_or(0, whole);
                if frames != 0 { count(frames, "frame") } else { String::new() }
            }
            "audio" if present.contains(key) => {
                let mut parts: Vec<String> = vec![];
                parts.extend(streams.filter(|n| *n != 0).map(|streams| count(streams, "audio track")));
                parts.push(count(words, "word"));
                parts.join(", ")
            }
            "hud" if !facts.is_empty() => {
                let shown = if place.is_empty() { String::new() } else { format!(", map {place}") };
                count(events.len() as i64, "moment") + &shown
            }
            "synthesis" if !tags.is_empty() => count(tags.len() as i64, "tag"),
            _ => String::new(),
        };
        let saved = timed.get(key).and_then(Json::as_object).filter(|saved| !saved.is_empty());
        let mut state =
            match saved.map(|saved| text(saved, "state")) {
                Some("running") if outcome != "running" => "waiting",
                Some(state) => state,
                None if latest.is_some() && outcome != "complete" => "waiting",
                None if text(&job, "state") == JobState::Complete.as_str() => {
                    if key == "hud" && !present.contains("hud") { "skipped" } else { "done" }
                }
                None if present.contains(key) => "done",
                None => "waiting",
            };
        if key == "audio" && streams == Some(0) && ["done", "reused"].contains(&state) {
            (state, note) = ("skipped", "No audio tracks".into());
        } else if key == "hud" && state == "skipped" {
            note = "On-screen text was not read".into();
        } else if ["running", "waiting", "failed"].contains(&state) {
            note.clear();
            if let ("vision", Some(segment), Some(run)) = (key, &segment, latest)
                && segment.get("parts").is_some_and(truthy)
                && text(segment, "created_at").replace(' ', "T").as_str()
                    >= text(run, "started_at").trim_end_matches('Z')
            {
                let [part, parts] = ["part", "parts"].map(|key| segment.get(key).map(pytext::str).unwrap_or_default());
                note = format!("Part {part} of {parts}");
            }
        }
        let seconds = saved.and_then(|saved| saved.get("seconds"));
        let seconds = seconds.filter(|_| ["done", "reused", "failed"].contains(&state));
        stages.push(json!({"key": key, "label": label, "state": state, "seconds": seconds, "note": note}));
    }

    let game = match text(&job, "game") {
        "Unknown" => value("game-identification", "game").and_then(Json::as_str).filter(|game| !game.is_empty()),
        game => Some(game),
    };
    let game = game.unwrap_or("Unknown");
    let mut letters = identified.chars();
    let how = letters.next().map(|letter| format!(" ({}{})", letter.to_lowercase(), letters.as_str()));
    let mine = |event: &&&Object| text(event, "scope") == "player";
    let values = [
        (
            "Game",
            if game == "Unknown" && how.is_none() {
                String::new()
            } else {
                format!("{game}{}", how.unwrap_or_default())
            },
        ),
        ("Map", place.into()),
        ("Mode", texts(&facts, "modes").join(" · ")),
        ("Moments", tally(events.iter().filter(mine))),
        ("Match", tally(events.iter().filter(|event| !mine(event)))),
        (
            "Speech",
            if words != 0 {
                format!("{} on {}", count(words, "word"), count(voices, "track"))
            } else if present.contains("audio") && streams.is_some_and(|streams| streams != 0) {
                "None found".into()
            } else {
                String::new()
            },
        ),
        ("Tags", tags.join(", ")),
    ];
    let shown = values.iter().filter(|(_, value)| !value.is_empty());
    let shown: Vec<Json> = shown.map(|(label, value)| json!({"label": label, "value": value})).collect();
    let roles = [("vision", "Video"), ("transcript", "Speech"), ("embedding", "Search")];
    let mut used: Vec<Json> = roles
        .iter()
        .filter_map(|(stage, role)| Some((role, text(found.get(*stage)?, "model_id"))))
        .map(|(role, id)| json!({"role": role, "name": find(models, id).unwrap_or(id)}))
        .collect();
    if present.contains("hud") {
        used.push(json!({"role": "On-screen text", "name": "Tesseract"}));
    }
    let run = |run: &Object| {
        let keys = ["started_at", "seconds", "outcome"];
        Json::Object(keys.map(|key| (key.to_string(), run.get(key).cloned().unwrap_or_default())).into_iter().collect())
    };
    let runs: Vec<Json> = runs.iter().map(run).collect();
    let logs = log.entries("", "", Some(clip), None, 30)?.remove("entries");
    let answer = [
        ("job", Json::Object(job)),
        ("stages", stages.into()),
        ("found", shown.into()),
        ("models", used.into()),
        ("runs", runs.into()),
        ("logs", logs.unwrap_or_default()),
    ];
    Ok(answer.map(|(key, value)| (key.to_string(), value)).into_iter().collect())
}
