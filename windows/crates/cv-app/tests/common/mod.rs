//! An engine without a library: it keeps invented clips in memory and answers
//! like the real one. Tests can hold back an answer or make a request fail.
#![allow(dead_code)]
pub mod window;
use cv_app::{engine::{Failure, Incoming, Reply}, model::{Dialogs, Engine, Model, Pick}, settings::Settings};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::mpsc::{Receiver, channel}};

#[derive(Default)]
pub struct Library {
    pub clips: Vec<Value>,
    pub folders: Vec<Value>,
    pub filed: Vec<(i64, i64)>,
    pub settings: Value,
    pub models: Value,
    pub jobs: Vec<Value>,
    pub logs: Vec<Value>,
    /// Every request so far, in order.
    pub sent: Vec<(String, Value)>,
    /// Requests by this name wait until `release`.
    pub held: Vec<String>,
    /// Requests by this name fail with this message.
    pub failing: HashMap<String, String>,
    /// How many clips the next scan finds.
    pub new_clips: usize,
    pub closed: bool,
    pub graphics_notice: String,
    pub revived: usize,
    pub waiting: Vec<(u64, String, Value)>,
    pub out: Vec<Incoming>,
    pub next: u64,
}

const REQUIRED: [&str; 3] = ["vision", "transcription", "embedding"];

pub fn clip(id: i64, game: &str, title: &str, at: &str, kills: usize) -> Value {
    let events: Vec<_> = (0..kills).map(|i| json!({"start": 5 * i + 2, "end": 5 * i + 3, "title": "Kill", "kind": "kill", "scope": "player"})).collect();
    json!({"id": id, "game": game, "title": title, "filename": format!("take-{id}.mp4"), "filepath": env!("CARGO_MANIFEST_DIR").to_owned() + "/Cargo.toml",
        "recorded_at": at, "duration": 60, "events": events, "favorite": false})
}
pub fn folder(id: i64, name: &str, kind: &str, group: &str) -> Value {
    let icon = if kind == "favorites" { "star" } else { "folder" };
    json!({"id": id, "name": name, "icon": icon, "color": "", "kind": kind, "group": group, "clip_count": 0})
}

pub fn job(id: i64, state: &str, title: &str) -> Value {
    let help = match state {
        "failed_terminal" => json!({"text": "Check that this clip plays in another app, then retry it.", "action": "retryClip"}),
        "failed_retryable" => json!({"text": "Tesseract is missing, so the text on screen could not be read. Install it, then try this clip again.", "action": "installTesseract"}),
        _ => json!({"text": "", "action": ""}),
    };
    let done = state == "complete";
    json!({"id": id, "clip_id": id, "state": state, "title": title, "filename": format!("take-{id}.mp4"), "help": help, "moment_count": id % 3,
        "seconds": if done { json!(44.0) } else { Value::Null }, "finished_at": if done { "2026-05-20T10:00:00Z" } else { "" }})
}
pub fn log(id: i64, level: &str, source: &str, message: &str, more: Value) -> Value {
    let mut entry = json!({"id": id, "at": "2026-05-20T10:00:00Z", "level": level, "source": source, "message": message});
    for (k, v) in more.as_object().unwrap() { entry[k] = v.clone() }
    entry
}

impl Library {
    /// The same clips after a scan in which some things went wrong.
    pub fn scanned() -> Self {
        let mut jobs = vec![job(1, "transcribing", "Bridge defended 1"), job(2, "failed_terminal", "Beacon lit 2"), job(3, "failed_retryable", "Race won 3"),
            job(4, "cancelled", "Bridge defended 4"), job(5, "queued", "Beacon lit 5")];
        jobs.extend((6..=30).map(|i| job(i, "complete", &format!("Take {i}"))));
        let logs = vec![
            log(9, "warning", "pipeline", "Indexing finished in 17 s. 4 clips are ready, 1 did not finish.", json!({"action": "rescan", "detail": "2 of 5 stages"})),
            log(8, "error", "media", "“take-2.mp4” could not be read. The file may be damaged or still being saved.", json!({"action": "retryClip", "clip_id": 2, "filename": "take-2.mp4", "detail": "moov atom not found\n/clips/take-2.mp4", "count": 3})),
            log(7, "error", "models", "The models ran out of memory.", json!({"action": "unloadModels", "detail": "allocation failed"})),
            log(6, "info", "pipeline", "Indexing started for 5 clips.", json!({"filename": "take-1.mp4"})),
        ];
        Self { jobs, logs, ..Self::filled() }
    }
    /// Thirty clips of three games over three months, and two folders.
    pub fn filled() -> Self {
        let clips = (1..=30).map(|i| {
            let (game, title) = [("Harrow", "Bridge defended"), ("Beacon", "Beacon lit on Mirefall"), ("Tidewreck", "Race won on Gull Bay")][(i % 3) as usize];
            clip(i, game, &format!("{title} {i}"), &format!("2026-{:02}-{:02}T20:15:00", 3 + i / 11, 1 + i % 28), if i == 12 { 5 } else { (i % 2) as usize })
        }).collect();
        Self {
            new_clips: 2, clips, folders: vec![folder(1, "Favorites", "favorites", "mine"), folder(2, "Best saves", "manual", "mine")],
            settings: json!({"clipsFolder": "/clips", "gameBundleIDs": []}),
            models: REQUIRED.map(|k| json!({"key": k, "display_name": format!("Invented {k}"), "repo_id": format!("example/{k}"), "state": "ready"})).to_vec().into(), ..Self::default()
        }
    }

    fn listed(&self) -> Vec<Value> {
        let count = |f: &Value| match f["kind"].as_str() {
            Some("favorites") => self.clips.iter().filter(|c| c["favorite"] == true).count(),
            Some("auto") => self.clips.iter().filter(|c| c["game"] == f["name"]).count(),
            _ => self.filed.iter().filter(|(_, to)| f["id"] == *to).count(),
        };
        self.folders.iter().map(|f| { let mut f = f.clone(); f["clip_count"] = count(&f).into(); f }).collect()
    }
    fn change(&mut self, id: &Value) -> Result<&mut Value, String> { self.folders.iter_mut().find(|f| f["id"] == *id).ok_or("folder not found".into()) }

    fn answer(&mut self, method: &str, p: &Value) -> Result<Value, String> {
        Ok(match method {
            "getSettings" => self.settings.clone(),
            "updateSettings" => { for (k, v) in p.as_object().unwrap() { self.settings[k] = v.clone() } self.settings.clone() }
            "getModelStatus" => self.models.clone(),
            "getSystemStatus" => json!({"graphicsNotice": self.graphics_notice}),
            "getModelRuntimeStatus" => json!({"state": "unloaded", "loadedCount": 0}),
            "getLibraryStats" => json!({"clipCount": self.clips.len(), "lastScanAt": "2026-05-20T10:00:00Z"}),
            "getJobActivity" => json!({
                "stages": [
                    {"key": "probe", "label": "Read the file", "state": "done", "seconds": 0.4, "note": "59 s, 2 audio tracks"},
                    {"key": "vision", "label": "Watch the video", "state": "running", "seconds": 41.0, "note": "118 frames"},
                    {"key": "speech", "label": "Transcribe speech", "state": "reused", "note": "102 words"},
                    {"key": "text", "label": "Read on-screen text", "state": "failed", "seconds": 3.0, "note": "The reader stopped before the end of the clip, so the last moments were left out. ".repeat(3)},
                    {"key": "tags", "label": "Write title and tags", "state": "skipped"},
                    {"key": "search", "label": "Prepare search", "state": "waiting"},
                ],
                "found": [{"label": "Game", "value": "Harrow (screen layout)"}, {"label": "Moments", "value": "2 kills, 1 death"}],
                "models": [{"role": "Video", "name": "An invented model"}],
                "runs": [{"outcome": "complete", "seconds": 44.0, "started_at": "2026-05-20T09:00:00Z"}, {"outcome": "failed_terminal", "seconds": 9.0, "started_at": "2026-05-19T09:00:00Z"}],
                "logs": self.logs,
            }),
            "clearLogs" => { self.logs.clear(); json!({}) }
            "loadModels" => json!({"state": "loaded", "loadedCount": 3}),
            "unloadModels" => json!({"state": "unloaded", "loadedCount": 0}),
            "listJobs" => self.jobs.clone().into(),
            "listLogs" => {
                let count = |level: &str| self.logs.iter().filter(|l| l["level"] == level).count();
                json!({"entries": self.logs, "counts": {"error": count("error"), "warning": count("warning"), "info": count("info")}})
            },
            "listFolders" => self.listed().into(),
            "listClips" => {
                let folder = &p["folderId"];
                let kind = self.folders.iter().find(|f| f["id"] == *folder).cloned().unwrap_or_default();
                self.clips.iter().filter(|c| match kind["kind"].as_str() {
                    _ if folder.is_null() => true,
                    Some("favorites") => c["favorite"] == true,
                    Some("auto") => c["game"] == kind["name"],
                    _ => self.filed.iter().any(|(id, to)| c["id"] == *id && *folder == *to),
                }).cloned().collect::<Vec<_>>().into()
            }
            "getClip" => self.clips.iter().find(|c| c["id"] == p["clipId"]).cloned().ok_or("clip not found")?,
            "setFavorite" => { self.clips.iter_mut().find(|c| c["id"] == p["clipId"]).ok_or("clip not found")?["favorite"] = p["favorite"].clone(); json!({}) }
            "assignClipToFolder" => { self.filed.push((p["clipId"].as_i64().unwrap(), p["folderId"].as_i64().unwrap())); json!({}) }
            "removeClipFromFolder" => { self.filed.retain(|(c, f)| p["clipId"] != *c || p["folderId"] != *f); json!({}) }
            "createFolder" => {
                let id = 10 + self.folders.len() as i64;
                let mut f = folder(id, p["name"].as_str().unwrap(), "manual", "mine");
                (f["icon"], f["color"]) = (p["icon"].clone(), p["color"].clone());
                self.folders.push(f.clone());
                f
            }
            "updateFolder" => { let f = self.change(&p["folderId"])?; for k in ["name", "icon", "color"] { if !p[k].is_null() { f[k] = p[k].clone() } } f.clone() }
            "deleteFolder" => { self.folders.retain(|f| f["id"] != p["folderId"]); json!({}) }
            "generateFolders" => {
                let new: Vec<_> = ["Harrow", "Beacon"].iter().enumerate().map(|(i, n)| folder(50 + i as i64, n, "auto", "games"))
                    .filter(|f| !self.folders.iter().any(|o| o["id"] == f["id"])).collect();
                self.folders.extend(new.clone());
                json!({"created": new, "folders": self.listed()})
            }
            "removeAutoFolders" => { let ids = p["folderIds"].as_array().unwrap().clone(); self.folders.retain(|f| !ids.contains(&f["id"])); json!({}) }
            "searchWithStatus" => {
                let words = p["query"].as_str().unwrap().to_lowercase();
                let found: Vec<_> = self.clips.iter().filter(|c| c["title"].as_str().unwrap().to_lowercase().contains(&words)).cloned().collect();
                json!({"clips": found, "warning": ""})
            }
            "scanLibrary" => json!({"scannedAt": "2026-05-21T10:00:00Z", "notices": []}),
            "scanFiles" => json!({"scannedAt": "2026-05-21T10:00:00Z", "jobIds": p["paths"].as_array().unwrap().iter().enumerate().map(|(i, _)| i + 1).collect::<Vec<_>>()}),
            "startInitialIndexAsync" | "processJobsAsync" => json!({"started": true, "count": self.new_clips}),
            "cancelBatch" => json!({"cancellationRequested": true}),
            _ => json!({}),
        })
    }
    fn reply(&mut self, id: u64, method: &str, params: &Value) {
        let reply: Reply = match self.failing.get(method).cloned() { Some(m) => Err(m), None => self.answer(method, params) }
            .map_err(|message| Failure::Engine { code: "ValueError".into(), message });
        self.out.push(Incoming::Reply(id, reply));
    }
    pub fn release(&mut self, method: &str) {
        self.held.retain(|h| h != method);
        let (go, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(|w| w.1 == method);
        self.waiting = stay;
        for (id, method, params) in go { self.reply(id, &method, &params) }
    }
    pub fn event(&mut self, name: &str, payload: Value) { self.out.push(Incoming::Event(name.into(), payload)) }
    pub fn say(&mut self, message: Incoming) { self.out.push(message) }
    pub fn count(&self, method: &str) -> usize { self.sent.iter().filter(|s| s.0 == method).count() }
    pub fn last(&self, method: &str) -> Value { self.sent.iter().rev().find(|s| s.0 == method).unwrap_or_else(|| panic!("{method} was never sent")).1.clone() }
}

#[derive(Clone)]
pub struct Fake(pub Rc<RefCell<Library>>);
impl Engine for Fake {
    fn send(&mut self, method: &str, params: Value) -> u64 {
        let mut l = self.0.borrow_mut();
        l.next += 1;
        let id = l.next;
        l.sent.push((method.into(), params.clone()));
        if l.held.iter().any(|h| h == method) { l.waiting.push((id, method.into(), params)) } else { l.reply(id, method, &params) }
        id
    }
    fn poll(&mut self) -> Vec<Incoming> { std::mem::take(&mut self.0.borrow_mut().out) }
    fn revive(&mut self) { self.0.borrow_mut().revived += 1 }
    fn shut_down(&mut self, _: std::time::Duration) { self.0.borrow_mut().closed = true }
}

/// Dialogs that answer at once with `paths`, and remember what was asked.
#[derive(Clone, Default)]
pub struct Picker { pub paths: Rc<RefCell<Vec<PathBuf>>>, pub asked: Rc<RefCell<Vec<Pick>>> }
impl Dialogs for Picker {
    fn open(&mut self, pick: &Pick) -> Receiver<Vec<PathBuf>> {
        self.asked.borrow_mut().push(pick.clone());
        let (tx, rx) = channel();
        tx.send(self.paths.borrow().clone()).unwrap();
        rx
    }
}

pub fn start(library: Library) -> (Model, Fake, Picker) {
    let (fake, picker) = (Fake(Rc::new(RefCell::new(library))), Picker::default());
    fake.0.borrow_mut().say(Incoming::Ready);
    let mut model = Model::new(Settings::default(), Ok(Box::new(fake.clone())), Box::new(picker.clone()));
    settle(&mut model);
    (model, fake, picker)
}
/// Runs until nothing more is waiting.
pub fn settle(model: &mut Model) { for _ in 0..12 { model.update() } }
