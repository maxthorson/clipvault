//! `logbook.py`: a log for the person using the app. Entries never hold speech, on-screen
//! text, model answers, player names or full paths.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::thread::ThreadId;
use std::time::{Duration, SystemTime};

use chrono::{SecondsFormat, Utc};
use cv_core::pytext::{self, NOT_WORD, WORD};
use cv_core::{EngineError, Json, Object, Result, pyjson};
use fancy_regex::{Captures, Regex};
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};
use serde_json::json;

use crate::storage::{execute, first, object, rows, sqlite_error};
use crate::{Emit, Storage};

/// Entries kept.
pub const KEEP: i64 = 5000;
const FIELDS: &str = "id,at,level,source,code,message,detail,clip_id,filename,action,count";
const PRIVATE_KEYS: [&str; 8] =
    ["text", "onscreen_text", "characters", "notable", "scene", "action", "raw", "detail"];

/// One line of the log. `clip` needs id and filename, and hides filepath.
#[derive(Clone, Copy, Default)]
pub struct Entry<'a> {
    /// error, warning or info
    pub level: &'a str,
    /// models, pipeline, media, library or engine
    pub source: &'a str,
    pub code: &'a str,
    /// `{clip}` becomes the clip's name.
    pub message: &'a str,
    pub detail: &'a str,
    /// The clip attached to this thread if None.
    pub clip: Option<&'a Object>,
    pub action: &'a str,
    pub error: Option<&'a EngineError>,
}

/// Safe to call from any thread. Repeats within one batch raise a count.
pub struct Logbook {
    storage: Arc<Storage>,
    emit: Emit,
    writing: Mutex<()>,
    batch: Mutex<String>,
    clips: Mutex<HashMap<ThreadId, Object>>,
}

/// Ends the batch when it is dropped.
pub struct Batch<'a>(&'a Logbook);

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        lock(&self.0.batch).clear();
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn field<'a>(clip: &'a Object, key: &str) -> &'a str {
    clip.get(key).and_then(Json::as_str).unwrap_or_default()
}

impl Logbook {
    pub fn new(storage: Arc<Storage>, emit: Emit) -> Self {
        let (writing, batch, clips) = Default::default();
        Self { storage, emit, writing, batch, clips }
    }

    /// Groups repeats until the guard is dropped.
    pub fn batch(&self, token: &str) -> Batch<'_> {
        *lock(&self.batch) = token.into();
        Batch(self)
    }

    /// Names the clip this thread works on, so model reports can say which.
    pub fn attach(&self, clip: Option<&Object>) {
        let thread = std::thread::current().id();
        let mut clips = lock(&self.clips);
        match clip {
            Some(clip) => clips.insert(thread, clip.clone()),
            None => clips.remove(&thread),
        };
    }

    pub fn clip(&self) -> Option<Object> {
        lock(&self.clips).get(&std::thread::current().id()).cloned()
    }

    /// Writes one entry and returns it. Never fails: None if it could not be written.
    pub fn add(&self, entry: Entry) -> Option<Object> {
        let written = self.write(entry).ok()?;
        (self.emit)("logAdded", Json::Object(written.clone()));
        Some(written)
    }

    fn write(&self, entry: Entry) -> Result<Object> {
        let attached = self.clip();
        let clip = entry.clip.or(attached.as_ref());
        let id = clip.and_then(|clip| clip.get("id")?.as_i64());
        let filename = clip.map_or("", |clip| field(clip, "filename"));
        let detail = match entry.error {
            Some(error) => {
                let said = [entry.detail.to_string(), describe(error)];
                let said = said.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
                let private = id.map(|id| private_text(&self.storage, id)).transpose()?.unwrap_or_default();
                redact(&said, clip, &private)
            }
            None => redact(entry.detail, clip, &BTreeSet::new()),
        };
        let lines: Vec<String> = pytext::splitlines(&detail).into_iter().map(|line| cut(line, 400)).collect();
        let detail = cut(&lines.join("\n"), 4000);
        let shown = if clip.is_some() { format!("“{filename}”") } else { "A clip".into() };
        let message = redact(entry.message, None, &BTreeSet::new()).replace("{clip}", &shown);

        let _writing = lock(&self.writing);
        // Outside a batch, repeats within the same hour belong together.
        let batch = match lock(&self.batch).as_str() {
            "" => format!("idle:{}", &now()[..13]),
            batch => batch.to_string(),
        };
        let db = self.storage.connect()?;
        db.busy_timeout(Duration::from_secs(3)).map_err(sqlite_error)?;
        db.execute_batch("BEGIN IMMEDIATE").map_err(sqlite_error)?;
        let same = "SELECT id FROM logs WHERE batch=? AND code=? AND clip_id IS ? AND message=?
            ORDER BY id DESC LIMIT 1";
        let id = match first(&db, same, params![batch, entry.code, id, message], |row| row.get::<_, i64>(0))? {
            Some(known) => {
                let sql = "UPDATE logs SET count=count+1,at=?,detail=? WHERE id=?";
                execute(&db, sql, params![now(), detail, known])?;
                known
            }
            None => {
                let Entry { level, source, code, action, .. } = entry;
                execute(
                    &db,
                    "INSERT INTO logs(at,level,source,code,message,detail,clip_id,filename,action,batch)
                    VALUES(?,?,?,?,?,?,?,?,?,?)",
                    params![now(), level, source, code, message, detail, id, filename, action, batch],
                )?;
                let added = db.last_insert_rowid();
                execute(&db, "DELETE FROM logs WHERE id<=?", [added - KEEP])?;
                added
            }
        };
        let sql = format!("SELECT {FIELDS} FROM logs WHERE id=?");
        let written = db.query_row(&sql, [id], object).map_err(sqlite_error)?;
        db.execute_batch("COMMIT").map_err(sqlite_error)?;
        Ok(written)
    }

    /// `{entries, counts}`, newest first. Counts cover the same source and clip, at every level.
    /// `before` is an entry id or a time. Python's default limit is 100.
    pub fn entries(
        &self,
        level: &str,
        source: &str,
        clip: Option<i64>,
        before: Option<&Json>,
        limit: i64,
    ) -> Result<Object> {
        let db = self.storage.connect()?;
        let (mut tests, mut values) = (vec!["1"], Vec::<Value>::new());
        if !source.is_empty() {
            tests.push("source=?");
            values.push(source.to_string().into());
        }
        if let Some(clip) = clip {
            tests.push("clip_id=?");
            values.push(clip.into());
        }
        let mut counts: Object = ["error", "warning", "info"].map(|level| (level.to_string(), 0.into())).into_iter().collect();
        let sql = format!("SELECT level,COUNT(*) FROM logs WHERE {} GROUP BY level", tests.join(" AND "));
        counts.extend(rows(&db, &sql, params_from_iter(&values), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?.into()))
        })?);
        if !level.is_empty() {
            tests.push("level=?");
            values.push(level.to_string().into());
        }
        let before = before.filter(|value| !value.is_null()).map(|value| (pytext::str(value), pytext::truthy(value)));
        match before {
            Some((text, _)) if pytext::is_digit(&text) => {
                let id = pytext::int(&text).ok_or_else(|| EngineError::value("the entry number is not valid"))?;
                // An entry moves up when it repeats, so continue from where it is now.
                match first(&db, "SELECT at FROM logs WHERE id=?", [id], |row| row.get::<_, String>(0))? {
                    Some(at) => {
                        tests.push("(at,id)<(?,?)");
                        values.extend([at.into(), id.into()]);
                    }
                    None => {
                        tests.push("id<?");
                        values.push(id.into());
                    }
                }
            }
            Some((text, true)) => {
                tests.push("at<?");
                values.push(text.into());
            }
            _ => {}
        }
        values.push(limit.clamp(1, 500).into());
        let sql = format!("SELECT {FIELDS} FROM logs WHERE {} ORDER BY at DESC,id DESC LIMIT ?", tests.join(" AND "));
        let found = rows(&db, &sql, params_from_iter(&values), object)?;
        Ok([("entries".to_string(), json!(found)), ("counts".to_string(), counts.into())].into_iter().collect())
    }

    pub fn clear(&self) -> Result<Object> {
        let _writing = lock(&self.writing);
        let db: Connection = self.storage.connect()?;
        let cleared = execute(&db, "DELETE FROM logs", [])?;
        Ok([("cleared".to_string(), cleared.into())].into_iter().collect())
    }
}

fn cut(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn regex(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

/// Text in quotes. Names of files stand there, and so can speech.
pub(crate) static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r#"(?<!{WORD})(?:'([^'\n]*)'|"([^"\n]*)")(?!{WORD})"#)));

/// Paths on a Mac, word for word as Python finds them.
static PATH: LazyLock<Regex> = LazyLock::new(|| {
    let inside = format!("(?<={WORD})'(?={WORD})");
    let start = r"(?<![\p{L}\p{N}_/.~])~?/(?=[^/\s\x1c-\x1f])";
    let end = format!(r#"(?:(?: [^\s\x1c-\x1f/'"]+)*\.{WORD}{{2,4}}(?!{WORD}))?"#);
    regex(&format!(r#"{start}(?:(?:[^/\n'"]|{inside})+/)+(?:[^\s\x1c-\x1f/'"]|{inside})*{end}"#))
});

/// Paths on a PC. Both slashes separate, and an error can show each one twice.
///
/// Python has no counterpart. It needs a drive, a server or a slash in front, and takes
/// folder names with spaces and apostrophes up to the last separator.
static WINDOWS_PATH: LazyLock<Regex> = LazyLock::new(|| {
    let before = r"(?<![\p{L}\p{N}_\\/.~:])";
    let inside = format!("(?<={WORD})'(?={WORD})");
    // An apostrophe also belongs to a folder if a separator still follows.
    let folder = format!(r#"(?:(?:[^\\/\n'"]|'(?=[^\\/\n'"]*[\\/]))+[\\/]+)"#);
    let file = format!(
        r#"(?:[^\s\\/'"]|{inside})*(?:(?: (?:[^\s\\/'"]|{inside})+)*\.{WORD}{{2,4}}(?!{WORD}))?"#
    );
    let drive = format!(r"(?<!{WORD})(?:[A-Za-z]:|%{WORD}+%)[\\/]+(?=[^\\/\s]){folder}*");
    let share = format!(r"{before}(?:\\{{2,}}|//)(?=[^\\/\s]){folder}+");
    let rooted = format!(r"{before}(?:~[\\/]+|\\)(?=[^\\/\s]){folder}+");
    regex(&format!("(?:{drive}|{share}|{rooted}){file}"))
});

/// A person's own folder at the end of a path. Its name is the user's name, which can have spaces.
static PROFILE: LazyLock<Regex> = LazyLock::new(|| {
    let folder = r"(?i:users|documents and settings)";
    let name = r#"[^\s\\/'"]+(?: \p{Lu}[^\s\\/'"]*)*"#;
    regex(&format!(r#"(?<!{WORD})[A-Za-z]:[\\/]+{folder}[\\/]+{name}(?![^\\/\n"]*[\\/])(?=\s|$)"#))
});

fn is_windows(path: &str) -> bool {
    static START: LazyLock<Regex> = LazyLock::new(|| regex(r"\A(?:[A-Za-z]:|\\|%\w+%[\\/]|//[^/])"));
    START.is_match(path).unwrap_or(false)
}

/// The same path with either slash, single or double, in any case.
fn anywhere(path: &str) -> String {
    let start = if path.starts_with(['\\', '/']) { r"[\\/]+" } else { "" };
    let parts = path.split(['\\', '/']).filter(|part| !part.is_empty()).map(|part| fancy_regex::escape(part).into_owned());
    format!("(?i){start}{}", parts.collect::<Vec<_>>().join(r"[\\/]+"))
}

fn replace(text: &str, pattern: &str, with: &str) -> String {
    match Regex::new(pattern) {
        Ok(pattern) => pattern.replace_all(text, fancy_regex::NoExpand(with)).into_owned(),
        Err(_) => text.into(),
    }
}

/// The last name of a path, behind `~/` if it lies in the person's own folder.
fn short(path: &str, home: &str) -> String {
    let windows = is_windows(path) || (path.starts_with('~') && path.contains('\\'));
    let separators: &[char] = if windows { &['\\', '/'] } else { &['/'] };
    let path = path.trim_end_matches(separators);
    let name = path.rsplit(separators).next().unwrap_or_default();
    if path == home || path == "~" {
        return "~".into();
    }
    let folder = path[..path.len() - name.len()].trim_end_matches(separators).rsplit(separators).next();
    if windows && folder.is_some_and(|folder| ["users", "documents and settings"].contains(&&*folder.to_lowercase())) {
        return "~".into(); // The name of a person's folder is the user's name.
    }
    if windows && path.len() == 2 && path.ends_with(':') {
        return path.into(); // Only a drive.
    }
    let own = path.starts_with('~') || (!home.is_empty() && path.starts_with(&format!("{home}/")));
    format!("{}…/{name}", if own { "~/" } else { "" })
}

/// Keeps the technical facts and drops where files live and what was said.
/// `clip` gives filepath and filename. Handles Windows paths as well.
pub fn redact(text: &str, clip: Option<&Object>, private: &BTreeSet<String>) -> String {
    let home = std::env::home_dir().map(|home| home.to_string_lossy().into_owned()).unwrap_or_default();
    redact_for(text, clip, private, &home)
}

fn redact_for(text: &str, clip: Option<&Object>, private: &BTreeSet<String>, home: &str) -> String {
    // `file:///C:/x` is a drive, `file://server/x` a share and `\\?\C:\x` the long form of `C:\x`.
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        regex(&format!(r"(?<!{WORD})(?:file:/{{3}}(?=[A-Za-z]:[\\/])|file://(?=/)|file:(?=//[^/\s]))"))
    });
    static LONG_SHARE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?:\\{2,}|//)[?.][\\/]+UNC[\\/]+"));
    static LONG: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:\\{2,}|//)[?.][\\/]+(?=[A-Za-z]:)"));
    let plain = |text: &str| {
        let text = LONG_SHARE.replace_all(text, fancy_regex::NoExpand(r"\\"));
        LONG.replace_all(&text, "").into_owned()
    };
    let mut text = plain(&LINK.replace_all(text, ""));

    let filename = clip.map(|clip| field(clip, "filename"));
    let source = plain(clip.map_or("", |clip| field(clip, "filepath")));
    if is_windows(&source) {
        let end = format!("(?!{WORD})");
        text = replace(&text, &(anywhere(&source) + &end), filename.unwrap_or_default());
        let parent = source.rsplit_once(['\\', '/']).map_or("", |(parent, _)| parent);
        // A bare drive says nothing, and it would match every path on it.
        if parent.contains(['\\', '/']) {
            text = replace(&text, &format!(r"{}[\\/]+", anywhere(parent)), "…/");
            text = replace(&text, &(anywhere(parent) + &end), "…");
        }
    } else if !source.is_empty() {
        text = text.replace(&source, filename.unwrap_or_default());
        let parent = source.rsplit_once('/').map_or(source.as_str(), |(parent, _)| parent);
        if parent.chars().count() > 1 {
            text = text.replace(parent, "…");
        }
    }
    let windows_home = is_windows(home);
    if windows_home {
        text = replace(&text, &format!("{}(?!{WORD})", anywhere(&plain(home))), "~");
    }

    static SPACE: LazyLock<Regex> = LazyLock::new(|| regex(pytext::SPACE));
    let quoted = |found: &Captures<'_, str>| {
        let whole = found.get(0).map_or("", |found| found.as_str());
        let value = found.get(1).or(found.get(2)).map_or("", |found| found.as_str());
        if value.starts_with(['/', '\\']) || value.starts_with("~/") || value.starts_with(r"~\") || is_windows(value) {
            return format!("'{}'", short(value, home));
        }
        let keep = !SPACE.is_match(value).unwrap_or(true) || filename.is_some_and(|name| name == value);
        if keep { whole.to_string() } else { "'…'".into() }
    };
    let text = QUOTED.replace_all(&text, quoted);
    let text = PROFILE.replace_all(&text, "~"); // Another person's own folder.
    let path = |found: &Captures<'_, str>| short(found.get(0).map_or("", |found| found.as_str()), home);
    let text = WINDOWS_PATH.replace_all(&text, path);
    let mut text = PATH.replace_all(&text, path).into_owned();
    if !windows_home && !home.is_empty() {
        text = text.replace(home, "~");
    }
    if private.is_empty() { text } else { scrub(&text, private) }
}

/// Removes private strings, and any three words in a row that come from one.
fn scrub(text: &str, private: &BTreeSet<String>) -> String {
    static WORDS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(&format!("{WORD}+")).expect("a valid pattern"));
    static AGAIN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(&format!(r"\[private\](?:{NOT_WORD}*\[private\])+")).expect("a valid pattern")
    });
    let folded = pytext::casefold(text);
    let mut text = text.to_string();
    let mut runs: HashSet<[String; 3]> = HashSet::new();
    let values: BTreeSet<&str> = private.iter().map(|value| pytext::strip(value)).collect();
    let mut values: Vec<(usize, &str)> = values.into_iter().map(|value| (value.chars().count(), value)).collect();
    values.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    for (size, value) in values {
        let lower = pytext::casefold(value);
        let words: Vec<&str> = WORDS.find_iter(&lower).map(|word| word.as_str()).collect();
        runs.extend(words.windows(3).map(|run| [run[0].into(), run[1].into(), run[2].into()]));
        if size > 2 && folded.contains(&lower) {
            let pattern = format!("(?i)(?<!{WORD}){}(?!{WORD})", fancy_regex::escape(value));
            text = replace(&text, &pattern, "[private]");
        }
    }
    // Places count characters, because each cut moves the ones after it.
    let words: Vec<(usize, usize, String)> = {
        let mut place = Place::new(&text);
        let found = WORDS.find_iter(&text);
        found.map(|word| (place.of(word.start()), place.of(word.end()), pytext::casefold(word.as_str()))).collect()
    };
    let mut said: Vec<char> = text.chars().collect();
    for run in words.windows(3).rev() {
        if runs.contains(&[run[0].2.clone(), run[1].2.clone(), run[2].2.clone()]) {
            let end = run[2].1.min(said.len()).max(run[0].0);
            said.splice(run[0].0..end, "[private]".chars());
        }
    }
    AGAIN.replace_all(&said.into_iter().collect::<String>(), "[private]").into_owned()
}

/// Turns growing byte offsets into character counts.
struct Place<'a> {
    text: &'a str,
    bytes: usize,
    chars: usize,
}

impl<'a> Place<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, bytes: 0, chars: 0 }
    }

    fn of(&mut self, bytes: usize) -> usize {
        self.chars += self.text[self.bytes..bytes].chars().count();
        self.bytes = bytes;
        self.chars
    }
}

fn strings(value: &Json, private: bool, found: &mut BTreeSet<String>) {
    match value {
        Json::String(text) if private => {
            found.insert(text.clone());
            found.extend(pytext::splitlines(text).into_iter().map(Into::into));
        }
        Json::Object(items) => {
            for (key, item) in items {
                strings(item, private || PRIVATE_KEYS.contains(&key.as_str()), found);
            }
        }
        Json::Array(items) => items.iter().for_each(|item| strings(item, private, found)),
        _ => {}
    }
}

/// Everything heard or read in a clip so far, to keep it out of error text.
pub fn private_text(storage: &Storage, clip: i64) -> Result<BTreeSet<String>> {
    let sql = "SELECT payload_json FROM artifacts WHERE clip_id=? AND
        (stage IN ('transcript','vision','hud') OR stage LIKE 'vision-segment-%')";
    let mut found = BTreeSet::new();
    for text in rows(&storage.connect()?, sql, [clip], |row| row.get::<_, String>(0))? {
        strings(&pyjson::loads(&text)?, false, &mut found);
    }
    Ok(found)
}

/// The error as technical detail, with the first lines a tool printed.
/// Python's `trace` adds its own stack, which has no counterpart here.
pub fn describe(error: &EngineError) -> String {
    // FFmpeg prints these addresses with 0x on a Mac and as 16 plain digits on a PC.
    static ADDRESS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r" @ (?:0x[0-9a-f]+|[0-9a-fA-F]{16}\b)").expect("a valid pattern"));
    let mut lines = vec![format!("{}: {}", error.code, pytext::squeeze(&error.message))];
    // The first lines name the cause. Later ones only repeat that it failed.
    let printed = pytext::splitlines(pytext::strip(&error.detail));
    lines.extend(printed.into_iter().take(2).map(|line| format!("Tool output: {}", ADDRESS.replace_all(line, ""))));
    lines.join("\n")
}

/// Turns a provider's report into an entry. `role` is vision, transcription or embedding.
pub fn model_event(log: &Logbook, role: &str, kind: &str, facts: &Object) {
    let name = match role {
        "vision" => "video",
        "transcription" => "speech",
        "embedding" => "search",
        other => other,
    };
    let known = ["model", "seconds", "memory", "attempts", "tokens", "characters", "finish", "segments"];
    let detail: Vec<String> = known
        .into_iter()
        .filter_map(|key| {
            let value = facts.get(key).filter(|value| !value.is_null())?;
            let text = pytext::str(value);
            Some(match key {
                "model" => text,
                "seconds" => format!("{:.1} s", value.as_f64()?),
                "memory" if pytext::truthy(value) => format!("{:.1} GB in memory", value.as_f64()? / 1e9),
                "memory" => format!("{text} in memory"),
                "finish" => format!("stopped by {text}"),
                _ => format!("{text} {key}"),
            })
        })
        .collect();
    let (level, code, message) = match kind {
        "loaded" => ("info", "model_loaded", format!("The {name} model is loaded and ready.")),
        "unloaded" => ("info", "model_unloaded", format!("The {name} model was unloaded to free memory.")),
        "repaired" => (
            "info",
            "model_output_repaired",
            format!("The {name} model gave an unclear answer about part of {{clip}}, and it was repaired."),
        ),
        "truncated" => (
            "warning",
            "model_output_cut_off",
            format!(
                "The {name} model's answer about part of {{clip}} was cut off, so a detail there may be missing."
            ),
        ),
        "ignored" => (
            "warning",
            "model_output_ignored",
            format!("Part of {{clip}} was left out because the {name} model's answer could not be used."),
        ),
        "noise" => (
            "info",
            "speech_noise",
            "Some sound in {clip} was noise rather than speech, so it was left out of the transcript.".into(),
        ),
        _ => return,
    };
    let detail = detail.join(" · ");
    log.add(Entry { level, source: "models", code, message: &message, detail: &detail, ..Entry::default() });
}

/// `now`: UTC to the second, ending in Z.
pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// `stamp`: a new batch token.
pub fn stamp() -> String {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    format!("batch:{}", since.as_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(filename: &str, filepath: &str) -> Object {
        json!({"id": 1, "filename": filename, "filepath": filepath}).as_object().unwrap().clone()
    }

    fn said(text: &str) -> String {
        redact_for(text, None, &BTreeSet::new(), "/Users/somebody")
    }

    #[test]
    fn paths_shrink_to_a_file_name() {
        let own = clip("a b.mp4", "/Volumes/My Drive/Clips/a b.mp4");
        let own = |text: &str| redact_for(text, Some(&own), &BTreeSet::new(), "/Users/somebody");
        assert_eq!(own("open /Volumes/My Drive/Clips/a b.mp4 failed"), "open a b.mp4 failed");
        for (text, kept) in [
            ("open /Volumes/My Drive/Clips/c d.mov failed", "open …/c d.mov failed"),
            ("in '/Users/somebody/x y/z'", "in '~/…/z'"),
            ("home is /Users/somebody", "home is ~"),
            ("said 'let us go there' now", "said '…' now"),
            (
                "3/4 of https://example.com/a/b at 5 s/frame",
                "3/4 of https://example.com/a/b at 5 s/frame",
            ),
            ("/Volumes/Bob's Drive/a b/c.mp4: Invalid data", "…/c.mp4: Invalid data"),
            ("file:///Users/bob/a/b.mp4", "…/b.mp4"),
            ("cannot open /Users/bob/My Clips/other clip.mp4 now", "cannot open …/other clip.mp4 now"),
            ("https://example.com/org/x.bin 404", "https://example.com/org/x.bin 404"),
            ("ratio 3/4 and/or 1/2", "ratio 3/4 and/or 1/2"),
        ] {
            assert_eq!(said(text), kept);
        }
    }

    #[test]
    fn windows_paths_shrink_the_same_way() {
        for (text, kept) in [
            (r"open C:\Users\Jo Quill\Videos\a.mp4 failed", "open …/a.mp4 failed"),
            (r"open c:/users/jo quill/videos/a b.mp4 failed", "open …/a b.mp4 failed"),
            (r"open C:\Users/Jo Quill\Videos/a.mp4", "open …/a.mp4"),
            (r"[WinError 2] missing: 'C:\\Users\\Jo Quill\\Videos\\a b.mp4'", "[WinError 2] missing: '…/a b.mp4'"),
            (r#"missing: "C:\\Users\\Jo O'Quill\\Videos\\a.mp4""#, "missing: '…/a.mp4'"),
            (r"C:\Users\Jo O'Quill\Videos\a.mp4: bad", "…/a.mp4: bad"),
            (r"C:\Users\Quills' PC\Videos\a.mp4: bad", "…/a.mp4: bad"),
            (r"\\?\C:\Users\Jo Quill\Videos\a.mp4: bad", "…/a.mp4: bad"),
            (r"'\\\\?\\C:\\Users\\Jo Quill\\a.mp4'", "'…/a.mp4'"),
            (r"\\?\UNC\nas-quill\Jo Clips\a.mp4: bad", "…/a.mp4: bad"),
            (r"\\?\Volume{0a1b}\Users\Jo Quill\a.mp4: bad", "…/a.mp4: bad"),
            (r"\\.\D:\Jo Quill\a.mp4: bad", "…/a.mp4: bad"),
            (r"lost \\nas-quill\Jo Clips\sub\a b.mp4 now", "lost …/a b.mp4 now"),
            (r"lost '\\\\nas-quill\\Jo Clips\\a.mp4'", "lost '…/a.mp4'"),
            ("lost //nas-quill/Jo Clips/a.mp4 now", "lost …/a.mp4 now"),
            ("file:///C:/Users/Jo%20Quill/a.mp4 bad", "…/a.mp4 bad"),
            ("file://nas-quill/clips/a.mp4 bad", "…/a.mp4 bad"),
            (r"%USERPROFILE%\Jo Clips\a.mp4 bad", "…/a.mp4 bad"),
            (r"~\Jo Clips\a.mp4 bad", "~/…/a.mp4 bad"),
            (r"cannot make \Users\Jo Quill\Videos\a.mp4", "cannot make …/a.mp4"),
            (r"D:\a.mp4 is broken", "…/a.mp4 is broken"),
            (r"D:\ is full", r"D:\ is full"),
            (r"'D:\' is full", r"'D:' is full"),
            (r"C:\Users\Jo Quill is locked", "~ is locked"),
            (r"C:\Users\quill", "~"),
            (r"'C:\Users\jo quill' is locked", "'~' is locked"),
            (r"C:\Users\JOQUIL~1\AppData\Local\Temp\cv 1\f.png bad", "…/f.png bad"),
            (r#"from "C:\Jo Quill\a.mp4" to "D:\Jo Quill\b.mp4""#, "from '…/a.mp4' to '…/b.mp4'"),
            (r"C:\ProgramData\x\y.dll, D:\Jo Quill\z.dll", "…/z.dll"),
            ("https://example.com/org/x.bin 404", "https://example.com/org/x.bin 404"),
            // Too much goes rather than too little.
            (r"pattern \d+\.\d+ at 3/4", "pattern …/4"),
        ] {
            assert_eq!(said(text), kept, "{text}");
        }
    }

    #[test]
    fn no_windows_folder_or_user_name_survives_any_spelling() {
        let homes = [r"C:\Users\Quill", r"C:\Users\Jo Quill", r"D:\Profiles\Jo Quill", r"\\srv\homes$\quill", r"C:\Users\Ünal Quill"];
        let folders = ["", r"\Videos", r"\My Quill Clips", r"\Videos\NVIDIA\Quill's Game", r"\OneDrive - Quill Ltd\Videos"];
        let files = ["a.mp4", "round one.mp4", "x 2026.01.02 - 10.11.12.13.DVR.mp4"];
        let spellings: [fn(&str) -> String; 8] = [
            |path| path.into(),
            |path| path.replace('\\', "/"),
            |path| path.replace('\\', r"\\"),
            |path| path.to_lowercase(),
            |path| path.to_uppercase(),
            |path| match path.strip_prefix(r"\\") {
                Some(share) => format!(r"\\?\UNC\{share}"),
                None => format!(r"\\?\{path}"),
            },
            |path| match path.strip_prefix(r"\\") {
                Some(share) => format!("file://{}", share.replace('\\', "/")),
                None => format!("file:///{}", path.replace('\\', "/")),
            },
            |path| path.replacen('\\', "/", 3),
        ];
        let frames = ["open {} failed", "'{}'", "\"{}\": denied", "{}: Invalid data", "({})", "a={} b"];
        let mut cases = 0;
        for home in homes {
            for folder in folders {
                for file in files {
                    let path = format!(r"{home}{folder}\{file}");
                    let own = clip(file, &path);
                    let sibling = clip("other.mp4", &format!(r"{home}{folder}\other.mp4"));
                    for spelling in spellings {
                        for frame in frames {
                            let written = spelling(&path);
                            if frame == "'{}'" && written.contains('\'') {
                                continue; // Python and Rust quote such a path with ".
                            }
                            let text = frame.replace("{}", &written);
                            for clip in [None, Some(&own), Some(&sibling)] {
                                let home = ["", home, "/Users/somebody"][cases % 3];
                                let kept = redact_for(&text, clip, &BTreeSet::new(), home);
                                let lower = kept.to_lowercase();
                                let secrets = ["quill", "users", "profiles", "onedrive", "srv"];
                                assert!(!secrets.iter().any(|name| lower.contains(name)), "{text} -> {kept} [{home}] {clip:?}");
                                let stem = file.to_lowercase();
                                let hidden = kept.contains("'…'") && clip == Some(&sibling); // As in Python.
                                assert!(hidden || lower.contains(&stem), "{text} -> {kept}");
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(cases > 10_000, "{cases}");
    }

    #[test]
    fn a_clip_is_named_and_its_folder_dropped_in_any_case() {
        let own = clip("a b.mp4", r"D:\My Clips\Sub\a b.mp4");
        let own = |text: &str| redact_for(text, Some(&own), &BTreeSet::new(), r"C:\Users\Jo Quill");
        assert_eq!(own(r"open d:/my clips/SUB/A B.mp4 failed"), "open a b.mp4 failed");
        assert_eq!(own(r"open D:\\My Clips\\Sub\\a b.mp4 failed"), "open a b.mp4 failed");
        assert_eq!(own(r"open D:\My Clips\Sub\c.mp4 failed"), "open …/c.mp4 failed");
        assert_eq!(own(r"cannot list D:\My Clips\Sub"), "cannot list …");
        assert_eq!(own(r"cache c:/users/jo quill/AppData/x y/model.bin"), "cache ~/…/model.bin");
        assert_eq!(own(r"home is C:\Users\Jo Quill"), "home is ~");
        let root = clip("a.mp4", r"D:\a.mp4");
        assert_eq!(redact_for(r"D:\ is full, D:\a.mp4", Some(&root), &BTreeSet::new(), ""), r"D:\ is full, a.mp4");
    }

    #[test]
    fn what_was_said_is_removed() {
        let private: BTreeSet<String> =
            ["please do not repeat my secret plan", "Zyxxor", "ok"].map(String::from).into_iter().collect();
        let said = |text: &str| redact_for(text, None, &private, "");
        assert_eq!(said("cannot encode please do not repeat my secret plan"), "cannot encode [private]");
        assert_eq!(said("ZYXXOR said do not repeat, ok"), "[private] said [private], ok");
        assert_eq!(said("a secret plan"), "a secret plan");
    }

    #[test]
    fn tool_output_keeps_the_cause_and_no_noise() {
        for address in ["0x750f01", "000001d5c5c0a040"] {
            let printed = format!("[in#0 @ {address}] moov atom not found\nError opening input\nlast\n");
            let error = EngineError::runtime("Command  failed").with_detail(printed);
            let lines = "RuntimeError: Command failed\nTool output: [in#0] moov atom not found\nTool output: Error opening input";
            assert_eq!(describe(&error), lines);
        }
    }

    fn book() -> (tempfile::TempDir, Arc<Mutex<Vec<Json>>>, Logbook) {
        let folder = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(&folder.path().join("data")).unwrap());
        let events = Arc::new(Mutex::new(vec![]));
        let seen = events.clone();
        let emit: Emit = Arc::new(move |event, payload| lock(&seen).push(json!([event, payload])));
        (folder, events, Logbook::new(storage, emit))
    }

    fn entry<'a>(level: &'a str, source: &'a str, code: &'a str, message: &'a str) -> Entry<'a> {
        Entry { level, source, code, message, ..Entry::default() }
    }

    fn listed(log: &Logbook, level: &str, source: &str, clip: Option<i64>, key: &str) -> Vec<Json> {
        let found = log.entries(level, source, clip, None, 500).unwrap();
        found["entries"].as_array().unwrap().iter().map(|row| row[key].clone()).collect()
    }

    #[test]
    fn entries_filter_page_and_count() {
        let (_folder, events, log) = book();
        let own = clip("a.mp4", "");
        for index in 0..5 {
            log.add(entry("info", "pipeline", "step", &format!("Step {index}.")));
        }
        log.add(Entry { clip: Some(&own), action: "openClip", ..entry("warning", "media", "odd", "{clip} is odd.") });
        log.add(entry("error", "models", "bad", "It broke."));
        let all = log.entries("", "", None, None, 100).unwrap();
        assert_eq!(all["counts"], json!({"error": 1, "warning": 1, "info": 5}));
        let odd = &all["entries"][1];
        assert_eq!(odd["message"], "“a.mp4” is odd.");
        assert_eq!((&odd["filename"], &odd["clip_id"], &odd["count"]), (&json!("a.mp4"), &json!(1), &json!(1)));
        assert_eq!(odd.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>().join(","), FIELDS);
        let at = odd["at"].as_str().unwrap();
        assert!(at.ends_with('Z') && at.len() == 20);
        assert_eq!(listed(&log, "warning", "", None, "code"), ["odd"]);
        assert_eq!(listed(&log, "", "models", None, "code"), ["bad"]);
        assert_eq!(listed(&log, "", "", Some(1), "code"), ["odd"]);
        let (mut pages, mut before) = (vec![], None);
        loop {
            let page = log.entries("", "", None, before.as_ref(), 3).unwrap();
            let page = page["entries"].as_array().unwrap().clone();
            let Some(last) = page.last() else { break };
            before = Some(last["id"].clone());
            pages.extend(page);
        }
        assert_eq!(json!(pages), all["entries"]);
        assert_eq!(lock(&events).len(), 7);
        assert_eq!(lock(&events)[6], json!(["logAdded", all["entries"][0]]));
        assert_eq!(json!(log.clear().unwrap()), json!({"cleared": 7}));
        let none = log.entries("", "", None, None, 100).unwrap();
        assert_eq!(json!(none), json!({"entries": [], "counts": {"error": 0, "warning": 0, "info": 0}}));
    }

    #[test]
    fn repeats_raise_a_count_within_a_batch_only() {
        let (_folder, _, log) = book();
        let (one, mut two) = (clip("a.mp4", ""), clip("a.mp4", ""));
        two.insert("id".into(), 2.into());
        for token in ["one", "one", "two"] {
            let _batch = log.batch(token);
            log.add(Entry { clip: Some(&one), ..entry("warning", "models", "cut", "{clip} was cut.") });
        }
        log.add(Entry { clip: Some(&two), ..entry("warning", "models", "cut", "{clip} was cut.") });
        assert_eq!(listed(&log, "", "", None, "count"), [1, 1, 2]);
    }

    #[test]
    fn only_the_newest_rows_are_kept() {
        let (_folder, _, log) = book();
        log.add(entry("info", "engine", "n", "Number 0."));
        log.add(entry("info", "engine", "n", "Number 1."));
        let db = log.storage.connect().unwrap();
        db.execute("UPDATE sqlite_sequence SET seq=? WHERE name='logs'", [KEEP]).unwrap();
        log.add(entry("info", "engine", "n", "Number 2."));
        assert_eq!(listed(&log, "", "", None, "message"), ["Number 2.", "Number 1."]);
    }

    #[test]
    fn threads_can_log_together() {
        let (_folder, _, log) = book();
        std::thread::scope(|scope| {
            for worker in 1..5 {
                let log = &log;
                scope.spawn(move || {
                    let mut own = clip(&format!("{worker}.mp4"), "");
                    own.insert("id".into(), worker.into());
                    log.attach(Some(&own));
                    for index in 0..20 {
                        log.add(entry("info", "engine", "tick", &format!("Tick {index}.")));
                        log.add(entry("info", "engine", "same", "Same."));
                    }
                });
            }
        });
        let found = log.entries("", "", None, None, 500).unwrap();
        let found = found["entries"].as_array().unwrap();
        assert_eq!(found.len(), 84);
        assert!(found.iter().all(|row| row["filename"] == format!("{}.mp4", row["clip_id"])));
        assert!(found.iter().filter(|row| row["code"] == "same").all(|row| row["count"] == 20));
    }

    #[test]
    fn a_broken_log_is_silent() {
        let (_folder, events, log) = book();
        log.storage.connect().unwrap().execute("DROP TABLE logs", []).unwrap();
        assert_eq!(log.add(entry("info", "engine", "x", "X.")), None);
        assert!(lock(&events).is_empty());
    }

    #[test]
    fn model_reports_become_entries() {
        let (_folder, _, log) = book();
        let facts = json!({"model": "m", "seconds": 2.04, "memory": 5_000_000_000_i64, "finish": "length", "tokens": 320});
        model_event(&log, "vision", "loaded", facts.as_object().unwrap());
        model_event(&log, "vision", "nothing", &Object::new());
        assert_eq!(listed(&log, "", "", None, "message"), ["The video model is loaded and ready."]);
        assert_eq!(listed(&log, "", "", None, "detail"), ["m · 2.0 s · 5.0 GB in memory · 320 tokens · stopped by length"]);
    }
}
