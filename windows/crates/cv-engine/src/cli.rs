//! `cli.py`: status, configure, scan, index, jobs, search, models.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use cv_core::{EngineError, JobState, Json, Object, Result, pyjson, pytext};
use cv_library::paths;
use serde_json::json;

use crate::server::{Backend, default_data_dir, open_backend};

const USAGE: &str = "\
usage: clipvault-engine [--data-dir FOLDER] [--json] COMMAND

Index and search game clips with the standalone Clipvault engine.

  status                         Show engine, library, queue, and model status.
  configure FOLDER [--game-bundle-id ID]...
                                 Configure the source clip folder and the games to wait for.
  scan [FOLDER]                  Discover completed clips in a source folder.
  index [--scan] [--folder FOLDER]
                                 Process queued clips locally.
  jobs [--state STATE]...        List durable indexing jobs.
  search QUERY [--limit N]       Search indexed clips.
  models status                  Show local model readiness.
  models download [KEY]...       Download missing local models.
";

/// The words of a command line, taken one kind at a time.
struct Words(Vec<String>);

impl Words {
    fn flag(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|word| word != name);
        self.0.len() < before
    }

    /// Every value of an option, as `--name value` or `--name=value`.
    fn values(&mut self, name: &str) -> Result<Vec<String>> {
        let (mut found, mut rest) = (vec![], vec![]);
        let mut words = std::mem::take(&mut self.0).into_iter();
        while let Some(word) = words.next() {
            if word == name {
                found.push(words.next().ok_or_else(|| usage(format!("{name} needs a value")))?);
            } else if let Some(value) = word.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
                found.push(value.into());
            } else {
                rest.push(word);
            }
        }
        self.0 = rest;
        Ok(found)
    }

    fn value(&mut self, name: &str) -> Result<Option<String>> {
        Ok(self.values(name)?.pop())
    }

    fn next(&mut self) -> Option<String> {
        (!self.0.is_empty()).then(|| self.0.remove(0))
    }

    fn end(self) -> Result<()> {
        self.0.first().map_or(Ok(()), |word| Err(usage(format!("unrecognized arguments: {word}"))))
    }
}

fn usage(message: String) -> EngineError {
    EngineError::new("SystemExit", message)
}

pub fn main(arguments: &[String]) -> ExitCode {
    if arguments.iter().any(|word| word == "-h" || word == "--help") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(arguments, &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.code == "SystemExit" => {
            eprintln!("{USAGE}\nclipvault: {}", error.message);
            ExitCode::from(2)
        }
        Err(error) => {
            eprintln!("clipvault: {}", error.message);
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: &[String], output: &mut impl Write) -> Result<()> {
    let mut words = Words(arguments.to_vec());
    let data = words.value("--data-dir")?;
    let as_json = words.flag("--json");
    let command = words.next().ok_or_else(|| usage("a command is required".into()))?;
    let wanted = Wanted::read(&command, words)?;
    let data = data.map_or_else(default_data_dir, |folder| Ok(PathBuf::from(folder)))?;
    let backend = open_backend(&data)?;
    backend.on_event(Arc::new(|event, payload| {
        eprintln!("{}", pyjson::dumps(&json!({"event": event, "payload": payload}), pyjson::COMPACT));
    }));
    let value = wanted.run(&backend)?;
    let text = if as_json { pyjson::dumps(&sorted(&value), pyjson::PRETTY) } else { human(&command, &value) };
    writeln!(output, "{text}")?;
    Ok(())
}

enum Wanted {
    Status,
    Configure(String, Vec<String>),
    Scan(Option<String>),
    Index(bool, Option<String>),
    Jobs(Vec<String>),
    Search(String, i64),
    ModelStatus,
    Download(Vec<String>),
}

impl Wanted {
    fn read(command: &str, mut words: Words) -> Result<Self> {
        let wanted = match command {
            "status" => Self::Status,
            "configure" => {
                let games = words.values("--game-bundle-id")?;
                Self::Configure(words.next().ok_or_else(|| usage("a clip folder is required".into()))?, games)
            }
            "scan" => Self::Scan(words.next()),
            "index" => Self::Index(words.flag("--scan"), words.value("--folder")?),
            "jobs" => {
                let states = words.values("--state")?;
                if let Some(state) = states.iter().find(|state| JobState::parse(state).is_none()) {
                    return Err(usage(format!("argument --state: invalid choice: {}", pytext::repr(state))));
                }
                Self::Jobs(states)
            }
            "search" => {
                let limit = words.value("--limit")?;
                let limit = limit.map_or(Some(20), |limit| pytext::int(&limit));
                let limit = limit.ok_or_else(|| usage("argument --limit: invalid int value".into()))?;
                Self::Search(words.next().ok_or_else(|| usage("a query is required".into()))?, limit)
            }
            "models" => match words.next().as_deref() {
                Some("status") => Self::ModelStatus,
                Some("download") => Self::Download(std::mem::take(&mut words.0)),
                _ => return Err(usage("models needs status or download".into())),
            },
            _ => return Err(usage(format!("invalid choice: {}", pytext::repr(command)))),
        };
        words.end()?;
        Ok(wanted)
    }

    fn run(self, backend: &Arc<Backend>) -> Result<Json> {
        let ask = |method: &str, params: Json| backend.dispatch(method, params.as_object().unwrap_or(&Object::new()));
        match self {
            Self::Status => {
                let mut states = BTreeMap::<String, u64>::new();
                for job in ask("listJobs", json!({}))?.as_array().into_iter().flatten() {
                    *states.entry(pytext::str(&job["state"])).or_default() += 1;
                }
                Ok(json!({
                    "dataDir": backend.storage.data_dir.to_string_lossy(),
                    "system": ask("getSystemStatus", json!({}))?,
                    "settings": ask("getSettings", json!({}))?,
                    "library": ask("getLibraryStats", json!({}))?,
                    "jobs": states,
                    "models": ask("getModelStatus", json!({}))?,
                }))
            }
            Self::Configure(folder, games) => {
                let mut settings = json!({"clipsFolder": existing(&folder)?});
                if !games.is_empty() {
                    settings["gameBundleIDs"] = json!(pytext::unique(games));
                }
                ask("updateSettings", settings)
            }
            Self::Scan(folder) => {
                let mut params = json!({"assumeStable": true});
                if let Some(folder) = folder {
                    params["folder"] = full(&folder).to_string_lossy().into();
                }
                ask("scanLibrary", params)
            }
            Self::Index(scan, folder) => {
                let folder = folder.map(|folder| existing(&folder)).transpose()?;
                if let Some(folder) = &folder {
                    ask("updateSettings", json!({"clipsFolder": folder}))?;
                }
                if scan || folder.is_some() {
                    ask("scanLibrary", json!({"folder": folder.unwrap_or_default(), "assumeStable": true}))?;
                }
                ask("processQueueNow", json!({}))
            }
            Self::Jobs(states) => ask("listJobs", json!({"states": states})),
            Self::Search(_, limit) if limit < 1 => Err(EngineError::value("search limit must be positive")),
            Self::Search(query, limit) => ask("search", json!({"query": query, "limit": limit})),
            Self::ModelStatus => ask("getModelStatus", json!({})),
            Self::Download(keys) if keys.is_empty() => ask("downloadModels", json!({})),
            Self::Download(keys) => ask("downloadModels", json!({"keys": keys})),
        }
    }
}

fn full(folder: &str) -> PathBuf {
    paths::resolve(&paths::expand(Path::new(folder)))
}

fn existing(folder: &str) -> Result<String> {
    let folder = full(folder);
    let shown = folder.to_string_lossy().into_owned();
    if folder.is_dir() { Ok(shown) } else { Err(EngineError::value(format!("clip folder does not exist: {shown}"))) }
}

/// `sort_keys=True`
fn sorted(value: &Json) -> Json {
    match value {
        Json::Object(found) => {
            let found: BTreeMap<_, _> = found.iter().map(|(key, value)| (key.clone(), sorted(value))).collect();
            Json::Object(found.into_iter().collect())
        }
        Json::Array(items) => items.iter().map(sorted).collect(),
        other => other.clone(),
    }
}

fn human(command: &str, value: &Json) -> String {
    let list = |value: &Json| value.as_array().cloned().unwrap_or_default();
    let text = |value: &Json| if value.is_null() { String::new() } else { pytext::str(value) };
    let or = |value: &Json, default: &str| if value.is_null() { default.into() } else { pytext::str(value) };
    let lines = |rows: Vec<Json>, line: &dyn Fn(&Json) -> String| rows.iter().map(line).collect::<Vec<_>>().join("\n");
    let plural = |count: i64| if count == 1 { "" } else { "s" };
    match command {
        "configure" => format!("Clip folder: {}", text(&value["clipsFolder"])),
        "scan" => {
            let count = value["newCount"].as_i64().unwrap_or(0);
            let found = format!("Discovered {count} new clip{}.", plural(count));
            std::iter::once(found).chain(list(&value["notices"]).iter().map(text)).collect::<Vec<_>>().join("\n")
        }
        "index" if !pytext::truthy(&value["started"]) => {
            format!("Indexing did not start: {}", or(&value["reason"], "unknown reason"))
        }
        "index" => {
            let mut states = BTreeMap::<String, i64>::new();
            for job in list(&value["jobs"]) {
                *states.entry(or(&job["state"], "unknown")).or_default() += 1;
            }
            let count = states.values().sum::<i64>();
            let details = states.iter().map(|(state, count)| format!("{count} {state}")).collect::<Vec<_>>();
            let details = if details.is_empty() { String::new() } else { format!(" ({})", details.join(", ")) };
            format!("Processed {count} clip{}{details}.", plural(count))
        }
        "jobs" if list(value).is_empty() => "No indexing jobs.".into(),
        "jobs" => lines(list(value), &|job| {
            let why = text(&job["error_message"]);
            let why = if why.is_empty() { why } else { format!(" — {why}") };
            format!("[{}] {}: {}{why}", text(&job["id"]), text(&job["state"]), text(&job["filename"]))
        }),
        "search" if list(value).is_empty() => "No matching clips.".into(),
        "search" => lines(list(value), &|clip| {
            let game = or(&clip["game"], "Unknown");
            let name = text(&clip["filename"]);
            format!("[{}] {game} — {name}\n    {}", text(&clip["id"]), text(&clip["summary"]))
        }),
        "models" => lines(list(value.get("models").unwrap_or(value)), &|row| {
            format!("{}: {} — {}", text(&row["key"]), text(&row["state"]), text(&row["display_name"]))
        }),
        _ => {
            let jobs = value["jobs"].as_object().into_iter().flatten();
            let jobs = jobs.map(|(state, count)| format!("{state}={}", text(count))).collect::<Vec<_>>().join(", ");
            let models = list(&value["models"]);
            let ready = models.iter().filter(|row| row["state"] == "ready").count();
            let folder = text(&value["settings"]["clipsFolder"]);
            let mut lines = vec![
                format!("Data: {}", text(&value["dataDir"])),
                format!("Clip folder: {}", if folder.is_empty() { "not configured" } else { &folder }),
                format!("Indexed clips: {}", text(&value["library"]["clipCount"])),
                format!("Jobs: {}", if jobs.is_empty() { "none" } else { &jobs }),
                format!("Models ready: {ready}/{}", models.len()),
                format!("FFmpeg: {}", if value["system"]["ffmpeg"] == true { "ready" } else { "missing" }),
            ];
            if value["system"]["testModels"] == true {
                lines.push("Test models are in use. Transcripts and descriptions are made up.".into());
            }
            lines.join("\n")
        }
    }
}
