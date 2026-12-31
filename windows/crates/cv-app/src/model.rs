//! The app's state and everything it can do: AppModel.swift.
//!
//! Views read the public fields and call the methods. They never talk to the
//! engine themselves. A method sends a request with [`Model::ask`] and passes a
//! closure for the answer, which runs in [`Model::update`] on the UI thread.
use crate::{
    dates, engine::{Client, Failure, Incoming, Reply}, ink::plural,
    records::{Clip, EngineAction, Folder, Job, JobActivity, JobGroup, LogEntry, ModelStatus, list},
    settings::Settings,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Destination { Library, Folder(i64), Search, Jobs, Settings, Logs }

/// Progress through a whole scan, not one clip, so the button fills only once.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ScanProgress { pub total: usize, pub finished: HashSet<i64>, pub fraction: f64 }

impl ScanProgress {
    pub fn begin(total: usize) -> Self { Self { total, ..Self::default() } }
    /// The clip being worked on, counted from 1.
    pub fn clip(&self) -> usize { self.total.min(self.finished.len() + 1) }

    /// Reading the video takes most of a clip's time, so it gets most of the bar.
    pub fn update(&mut self, job: i64, stage: &str, segment: Option<f64>) {
        if self.total == 0 { return }
        let share = match stage {
            "visionSegment" => 0.08 + 0.72 * segment.unwrap_or(0.0).clamp(0.0, 1.0),
            "probing" => 0.0,
            "extracting_frames" | "analyzing_vision" => 0.05,
            "extracting_audio" | "transcribing" => 0.82,
            "hud" => 0.88,
            "synthesizing" | "embedding" => 0.96,
            "complete" | "failed_retryable" | "failed_terminal" | "unavailable" | "cancelled" => { self.finished.insert(job); 0.0 }
            _ => return,
        };
        // Cached stages can report out of order. The bar never moves backwards.
        self.fraction = self.fraction.max((self.finished.len() as f64 + share) / self.total as f64).min(1.0);
    }
}

/// The models that can watch the video. The engine knows them by these ids.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VisionModel { #[default] Usual, Lighter }

impl VisionModel {
    pub const ALL: [Self; 2] = [Self::Usual, Self::Lighter];
    pub fn id(self) -> &'static str { match self { Self::Usual => "qwen3.5-9b", Self::Lighter => "qwen2.5-vl-7b" } }
    pub fn name(self) -> &'static str { match self { Self::Usual => "Qwen3.5 9B", Self::Lighter => "Qwen2.5-VL 7B" } }
    pub fn detail(self) -> &'static str {
        match self {
            Self::Usual => "The usual choice. Works best with 10 GB of graphics memory or more. 6.6 GB download.",
            Self::Lighter => "Needs less memory. Works best with 8 GB of graphics memory or more. 5.5 GB download.",
        }
    }
}

/// What the engine side of the model needs. Tests use a stand-in.
pub trait Engine {
    fn send(&mut self, method: &str, params: Value) -> u64;
    fn poll(&mut self) -> Vec<Incoming>;
    fn revive(&mut self) {}
    fn next_check(&self) -> Option<Duration> { None }
    fn shut_down(&mut self, _patience: Duration) {}
}
impl Engine for Client {
    fn send(&mut self, method: &str, params: Value) -> u64 { Client::send(self, method, params) }
    fn poll(&mut self) -> Vec<Incoming> { Client::poll(self) }
    fn revive(&mut self) { Client::revive(self) }
    fn next_check(&self) -> Option<Duration> { Client::next_check(self) }
    fn shut_down(&mut self, patience: Duration) { Client::shut_down(self, patience) }
}

/// A file dialog the app can open.
#[derive(Clone, PartialEq, Debug)]
pub enum Pick { ClipsFolder, Clips, Games, Export(String) }
/// Opens file dialogs. Sends the chosen paths, or none if it was cancelled.
pub trait Dialogs { fn open(&mut self, pick: &Pick) -> Receiver<Vec<PathBuf>>; }

/// Work for the window, which owns the clipboard and the desktop.
#[derive(Clone, PartialEq, Debug)]
pub enum Effect { Copy(String), Reveal(PathBuf) }

type Then = Box<dyn FnOnce(&mut Model, Reply)>;
type Found = Box<dyn FnOnce(&mut Model, bool)>;
type Chosen = Box<dyn FnOnce(&mut Model, Vec<PathBuf>)>;

/// A sleeping or missing drive can take seconds to answer. The window waits this long.
const DRIVE_PATIENCE: Duration = Duration::from_millis(100);

pub const STOPPING: &str = "Stopping safely…";
pub const UP_TO_DATE: &str = "Library is up to date";
const LOG_PAGE: usize = 300;
/// Video files Clipvault reads.
pub const FILE_TYPES: [&str; 7] = ["mp4", "mov", "m4v", "mkv", "webm", "flv", "ts"];

pub struct Model {
    pub settings: Settings,
    pub destination: Destination,
    /// The clips of the page in `clips_for`. Another page's clips are never shown.
    pub clips: Vec<Clip>,
    pub clips_for: Option<Destination>,
    /// Goes up whenever `clips` is replaced, so views know when to sort again.
    pub clips_version: u64,
    /// Why the page's clips could not be loaded.
    pub page_error: String,
    pub selected_clip: Option<Clip>,
    pub jobs: Vec<Job>,
    pub folders: Vec<Folder>,

    pub search_text: String,
    pub searching: bool,
    pub searched: bool,
    pub search_results: Vec<Clip>,
    pub search_notice: String,

    /// What the last scan came to, shown above the scan button.
    pub batch_notice: String,
    /// Some clips need attention, so the notice links to Activity.
    pub batch_needs_attention: bool,
    scan_notice: String,

    pub status: String,
    pub diagnostic: String,
    pub clips_folder: String,
    /// File names of the games indexing waits for, such as `game.exe`.
    pub games: Vec<String>,
    pub is_game_running: bool,
    /// Which model watches the video: the engine's setting `visionModel`.
    pub vision_model: VisionModel,
    /// What the engine says about a graphics card that is small for that model.
    pub graphics_notice: String,
    pub indexed_clip_count: usize,
    pub last_scan_at: String,

    pub is_indexing: bool,
    /// Progress through the current clip's video, if known.
    pub index_progress: Option<f64>,
    pub indexing_detail: String,
    pub scan: ScanProgress,

    pub model_statuses: Vec<ModelStatus>,
    pub model_download_status: String,
    pub is_downloading_models: bool,
    pub model_runtime_state: String,
    pub loaded_model_count: usize,
    pub model_runtime_message: String,
    pub is_changing_model_runtime: bool,

    pub logs: Vec<LogEntry>,
    pub log_counts: BTreeMap<String, usize>,
    pub more_logs: bool,
    /// Errors and warnings that arrived since the Logs page was last open.
    pub new_problems: usize,
    /// The clip whose sheet is open in Activity, and what the engine knows of it.
    pub job_activity: Option<(i64, JobActivity)>,

    pub folder_notice: String,
    pub created_folders: Vec<Folder>,
    pub is_generating_folders: bool,

    pub effects: Vec<Effect>,
    engine: Option<Box<dyn Engine>>,
    dialogs: Option<Box<dyn Dialogs>>,
    dialog: Option<(Receiver<Vec<PathBuf>>, Chosen)>,
    /// Files that are still being looked for.
    looking: Vec<(Receiver<bool>, Found)>,
    /// How a file is looked for. Tests put a slow drive here.
    pub exists: fn(&Path) -> bool,
    waiting: HashMap<u64, Then>,
    /// Requests made without an engine. They fail in the next frame.
    unanswered: Vec<Then>,
    library_request: u64,
    search_request: u64,
    ready: bool,
    /// The engine could not start, or crashed too often to try again.
    pub engine_down: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            settings: Settings::default(), destination: Destination::Library, clips: vec![], clips_for: None, clips_version: 0, page_error: String::new(), selected_clip: None,
            jobs: vec![], folders: vec![], search_text: String::new(), searching: false, searched: false, search_results: vec![],
            search_notice: String::new(), batch_notice: String::new(), batch_needs_attention: false, scan_notice: String::new(),
            status: "Starting Clipvault…".into(), diagnostic: String::new(), clips_folder: String::new(), games: vec![],
            is_game_running: false, vision_model: VisionModel::default(), graphics_notice: String::new(), indexed_clip_count: 0, last_scan_at: String::new(), is_indexing: false, index_progress: None,
            indexing_detail: String::new(), scan: ScanProgress::default(), model_statuses: vec![], model_download_status: String::new(),
            is_downloading_models: false, model_runtime_state: "unloaded".into(), loaded_model_count: 0,
            model_runtime_message: String::new(), is_changing_model_runtime: false, logs: vec![], log_counts: BTreeMap::new(),
            more_logs: false, new_problems: 0, job_activity: None, folder_notice: String::new(), created_folders: vec![],
            is_generating_folders: false, effects: vec![], engine: None, dialogs: None, dialog: None, looking: vec![], exists: |path| path.exists(), waiting: HashMap::new(), unanswered: vec![],
            library_request: 0, search_request: 0, ready: false, engine_down: false,
        }
    }
}

impl Model {
    /// `engine` is an error message when it could not be started.
    pub fn new(settings: Settings, engine: Result<Box<dyn Engine>, String>, dialogs: Box<dyn Dialogs>) -> Self {
        let mut model = Self { settings, dialogs: Some(dialogs), ..Self::default() };
        match engine { Ok(engine) => model.engine = Some(engine), Err(error) => (model.status, model.engine_down) = (error, true) }
        model
    }

    /// Sends a request. `then` always runs later, also if there is no engine.
    pub fn ask(&mut self, method: &str, params: Value, then: impl FnOnce(&mut Self, Reply) + 'static) {
        match &mut self.engine {
            Some(engine) => { let id = engine.send(method, params); self.waiting.insert(id, Box::new(then)); }
            None => self.unanswered.push(Box::new(then)),
        }
    }

    /// Takes in everything the engine and the dialogs sent. Call once a frame.
    pub fn update(&mut self) {
        for then in std::mem::take(&mut self.unanswered) { then(self, Err(Failure::NotRunning)) }
        for message in self.engine.as_mut().map(|e| e.poll()).unwrap_or_default() {
            match message {
                Incoming::Ready => self.engine_ready(),
                Incoming::Refused(why) => (self.status, self.engine_down) = (why, true),
                Incoming::Reply(id, reply) => if let Some(then) = self.waiting.remove(&id) { then(self, reply) },
                Incoming::Event(name, payload) => self.receive_event(&name, &payload),
                Incoming::Diagnostic(text) => {
                    self.diagnostic += &text;
                    if self.diagnostic.len() > 64_000 { self.diagnostic = suffix(&self.diagnostic, 32_000).into() }
                }
                Incoming::Stopped { code, restarting } => self.engine_stopped(code, restarting),
            }
        }
        for (answer, then) in std::mem::take(&mut self.looking) {
            match answer.try_recv() {
                Err(TryRecvError::Empty) => self.looking.push((answer, then)),
                found => then(self, found.unwrap_or(false)),
            }
        }
        if let Some((answer, _)) = &self.dialog {
            match answer.try_recv() {
                Ok(paths) => if let Some((_, then)) = self.dialog.take() && !paths.is_empty() { then(self, paths) },
                Err(TryRecvError::Disconnected) => self.dialog = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// True while the engine has not answered the first time.
    pub fn is_starting(&self) -> bool { !self.ready && self.engine.is_some() }
    pub fn next_check(&self) -> Option<Duration> {
        let dialog = (self.dialog.is_some() || !self.looking.is_empty()).then_some(Duration::from_millis(150));
        [self.engine.as_ref().and_then(|e| e.next_check()), dialog].into_iter().flatten().min()
    }
    pub fn shut_down(&mut self) { if let Some(engine) = &mut self.engine { engine.shut_down(Duration::from_secs(16)) } }

    fn engine_ready(&mut self) {
        (self.ready, self.engine_down) = (true, false);
        self.status = "Ready".into();
        self.load_settings();
        self.refresh_model_status();
        self.refresh_model_runtime_status();
        self.refresh();
    }

    fn engine_stopped(&mut self, code: i32, restarting: bool) {
        let was_indexing = std::mem::take(&mut self.is_indexing);
        self.index_progress = None;
        self.status = format!("Backend stopped ({code})");
        self.engine_down = !restarting;
        let again = "The indexing engine stopped and is starting again. Finished work is saved.";
        if was_indexing { self.set_notice(if restarting { again.into() } else { "The indexing engine stopped.".into() }) }
        // The engine cannot log its own crash, so the app keeps what it last said.
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
        let said = suffix(&self.diagnostic, 2_000);
        let said = if home.is_empty() { said.to_owned() } else { said.replace(&home, "~") };
        let message = if restarting { again } else {
            "The indexing engine stopped. Quit and reopen Clipvault to start it again. Finished work is saved."
        };
        self.receive_log(LogEntry {
            id: -1, at: Some(Timestamp::now()), level: "error".into(), source: "engine".into(), message: message.into(),
            detail: format!("Exit code {code}\n{said}"), clip_id: None, filename: String::new(), action: None, count: 1,
        });
        self.diagnostic.clear();
    }

    fn receive_event(&mut self, name: &str, payload: &Value) {
        match name {
            "libraryChanged" => self.refresh(),
            "batchChanged" => self.receive_batch_change(payload),
            "modelDownloadProgress" => self.receive_model_progress(payload),
            "indexProgress" => self.receive_index_progress(payload),
            "logAdded" => if let Some(entry) = LogEntry::read(payload) { self.receive_log(entry) },
            "sourceAvailability" => if payload["available"].as_bool() == Some(true) {
                self.status = "Clips folder reconnected".into();
                self.refresh();
            } else {
                self.status = "Clips folder unavailable — reconnect the drive or choose another folder".into();
            },
            _ => {}
        }
    }

    // ---- Navigation -------------------------------------------------------

    /// Opens a page, closes the clip that covers it and loads what it shows.
    pub fn go(&mut self, to: Destination) {
        self.selected_clip = None;
        if self.destination == to { return }
        self.destination = to;
        self.refresh_page();
    }

    pub fn refresh(&mut self) {
        self.refresh_page();
        self.refresh_jobs();
        self.refresh_folders();
        self.refresh_library_stats();
    }

    pub fn refresh_page(&mut self) {
        self.library_request += 1;
        let request = self.library_request;
        let page = self.destination;
        // The engine returns 100 clips unless a limit is given.
        let params = match page {
            Destination::Folder(id) => json!({"folderId": id, "limit": 100_000}),
            Destination::Library => json!({"limit": 100_000}),
            Destination::Search => { if self.searched { self.search() } return }
            Destination::Jobs => return self.refresh_jobs(),
            Destination::Logs => return self.load_logs(false),
            Destination::Settings => return,
        };
        self.ask("listClips", params, move |m, reply| {
            if m.library_request != request { return }
            match reply {
                Ok(rows) => {
                    m.clips = list(&rows, Clip::read);
                    m.clips_for = Some(page);
                    m.clips_version += 1;
                    m.page_error.clear();
                }
                Err(failure) => { m.page_error = failure.plain(); m.status = failure.to_string() }
            }
        });
    }

    /// Whether the page's clips have arrived.
    pub fn page_loaded(&self) -> bool { self.clips_for == Some(self.destination) }

    fn refresh_jobs(&mut self) { self.ask("listJobs", json!({}), |m, r| if let Ok(rows) = r { m.jobs = list(&rows, Job::read) }) }
    pub fn refresh_folders(&mut self) { self.ask("listFolders", json!({}), |m, r| if let Ok(rows) = r { m.folders = list(&rows, Folder::read) }) }
    pub fn refresh_library_stats(&mut self) {
        self.ask("getLibraryStats", json!({}), |m, r| if let Ok(v) = r {
            m.indexed_clip_count = v["clipCount"].as_u64().unwrap_or(0) as usize;
            m.last_scan_at = v["lastScanAt"].as_str().unwrap_or("").into();
        });
    }

    // ---- Setup and models -------------------------------------------------

    fn load_settings(&mut self) {
        self.ask("getSettings", json!({}), |m, r| if let Ok(v) = r {
            m.clips_folder = v["clipsFolder"].as_str().unwrap_or("").into();
            m.games = list(&v["gameBundleIDs"], |id| id.as_str().map(Into::into));
            m.vision_model = VisionModel::ALL.into_iter().find(|c| v["visionModel"] == c.id()).unwrap_or_default();
            // A game can be running already, above all when the engine starts again after a crash.
            m.set_game_running(m.is_game_running);
            m.update_setup_guidance();
        });
    }

    /// Called when a game starts or stops. The engine holds new clips meanwhile.
    pub fn set_game_running(&mut self, active: bool) {
        self.is_game_running = active;
        self.status = if active { "Game running — new clips will remain queued".into() } else { "Ready".into() };
        self.ask("setGameActivity", json!({"active": active}), |_, _| {});
    }

    /// Asks what the graphics card can do. Settings shows it beside the video models.
    pub fn refresh_graphics_notice(&mut self) {
        self.ask("getSystemStatus", json!({}), |m, r| if let Ok(v) = r { m.graphics_notice = v["graphicsNotice"].as_str().unwrap_or("").into() });
    }
    /// The engine cannot swap the model while something uses it.
    pub fn can_change_vision_model(&self) -> bool {
        self.ready && !self.engine_down && !self.is_indexing && !self.is_downloading_models && !self.is_changing_model_runtime
    }
    pub fn choose_vision_model(&mut self, choice: VisionModel) {
        if choice == self.vision_model || !self.can_change_vision_model() { return }
        let before = std::mem::replace(&mut self.vision_model, choice);
        self.is_changing_model_runtime = true;
        self.ask("updateSettings", json!({"visionModel": choice.id()}), move |m, r| {
            m.is_changing_model_runtime = false;
            if let Err(failure) = r { m.vision_model = before; m.model_runtime_message = failure.plain() } else {
                m.model_runtime_message.clear();
                m.model_download_status.clear();
            }
            m.refresh_model_status();
            m.refresh_model_runtime_status();
            m.refresh_graphics_notice();
        });
    }

    pub fn refresh_model_status(&mut self) {
        self.ask("getModelStatus", json!({}), |m, r| if let Ok(rows) = r {
            m.model_statuses = list(&rows, ModelStatus::read);
            m.update_setup_guidance();
        });
    }
    pub fn refresh_model_runtime_status(&mut self) {
        self.ask("getModelRuntimeStatus", json!({}), |m, r| if let Ok(v) = r { m.receive_model_runtime(&v) });
    }
    fn receive_model_runtime(&mut self, v: &Value) {
        self.model_runtime_state = v["state"].as_str().unwrap_or("unloaded").into();
        self.loaded_model_count = v["loadedCount"].as_u64().unwrap_or(0) as usize;
    }
    pub fn models_loaded(&self) -> bool { self.model_runtime_state == "loaded" }
    pub fn any_models_loaded(&self) -> bool { self.loaded_model_count > 0 }
    pub fn required_models_ready(&self) -> bool {
        let mut required = self.model_statuses.iter().filter(|s| s.required()).peekable();
        required.clone().count() == ModelStatus::REQUIRED.len() && required.all(|s| s.state == "ready")
    }
    pub fn setup_needs_attention(&self) -> bool {
        self.clips_folder.is_empty() || (!self.model_statuses.is_empty() && !self.required_models_ready())
    }
    fn update_setup_guidance(&mut self) {
        if self.clips_folder.is_empty() {
            self.go(Destination::Settings);
            self.status = "Choose your clips folder to finish setup".into();
        } else if !self.model_statuses.is_empty() && !self.required_models_ready() {
            self.go(Destination::Settings);
            self.status = "Download the required local models to finish setup".into();
        } else if self.status.contains("finish setup") {
            self.status = "Ready".into();
        }
    }

    pub fn download_models(&mut self) {
        if std::mem::replace(&mut self.is_downloading_models, true) { return }
        self.model_download_status = "Preparing download…".into();
        let mut keys: Vec<String> = self.model_statuses.iter().filter(|s| s.required() && s.state != "ready").map(|s| s.key.clone()).collect();
        if keys.is_empty() { keys = ModelStatus::REQUIRED.map(Into::into).into() }
        self.ask("downloadModels", json!({"keys": keys}), |m, r| {
            m.is_downloading_models = false;
            match r {
                Ok(_) => { m.model_download_status = "All models are ready.".into(); m.refresh_model_status() }
                Err(failure) => m.model_download_status = failure.to_string(),
            }
        });
    }
    pub fn load_models(&mut self) { self.change_models("loadModels", "Loading required models into memory…", "Required models are loaded.") }
    pub fn unload_models(&mut self) { self.change_models("unloadModels", "Unloading models from memory…", "Models are unloaded.") }
    fn change_models(&mut self, method: &str, pending: &str, done: &'static str) {
        if self.is_changing_model_runtime || self.is_indexing { return }
        self.is_changing_model_runtime = true;
        self.model_runtime_message = pending.into();
        self.ask(method, json!({}), move |m, r| {
            m.is_changing_model_runtime = false;
            m.model_runtime_message = match r {
                Ok(v) if v.is_object() => { m.receive_model_runtime(&v); done.into() }
                Ok(_) => "Clipvault returned an invalid model status.".into(),
                Err(failure) => failure.to_string(),
            };
        });
    }

    fn receive_model_progress(&mut self, p: &Value) {
        let name = p["displayName"].as_str().unwrap_or("models");
        let index = p["modelIndex"].as_u64().unwrap_or(0);
        let count = p["modelCount"].as_u64().unwrap_or(self.model_statuses.len() as u64);
        self.model_download_status = match p["phase"].as_str().unwrap_or("") {
            "planned" => format!("Download plan ready for {count} models."),
            "downloading" => format!("Downloading {name} ({index} of {count})…"),
            "retrying" => format!("Retrying {name}…"),
            "fileProgress" => {
                let file = p["description"].as_str().unwrap_or("model file");
                match p["totalUnits"].as_i64().unwrap_or(0) {
                    total if total > 0 => format!("Downloading {file}: {} of {total}", p["completedUnits"].as_i64().unwrap_or(0)),
                    _ => format!("Downloading {file}…"),
                }
            }
            "modelComplete" => format!("Downloaded {name} ({index} of {count})."),
            "complete" => "All models are ready.".into(),
            "failed" => p["message"].as_str().unwrap_or("Model download failed.").into(),
            _ => return,
        };
    }

    pub fn choose_clips_folder(&mut self) {
        self.pick(Pick::ClipsFolder, |m, paths| {
            let folder = paths[0].to_string_lossy().into_owned();
            m.clips_folder = folder.clone();
            m.ask("updateSettings", json!({"clipsFolder": folder}), |m, r| match r {
                Err(failure) => m.status = failure.to_string(),
                Ok(_) => m.update_setup_guidance(),
            });
        });
    }
    pub fn choose_games(&mut self) {
        self.pick(Pick::Games, |m, paths| {
            m.games = paths.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().to_lowercase())).collect();
            let games = m.games.clone();
            m.ask("updateSettings", json!({"gameBundleIDs": games}), |_, _| {});
        });
    }
    fn pick(&mut self, pick: Pick, then: impl FnOnce(&mut Self, Vec<PathBuf>) + 'static) {
        if self.dialog.is_some() { return }
        if let Some(dialogs) = &mut self.dialogs { self.dialog = Some((dialogs.open(&pick), Box::new(then))) }
    }

    // ---- Scanning ---------------------------------------------------------

    fn set_notice(&mut self, text: String) { self.batch_notice = text; self.batch_needs_attention = false }
    /// The outcome, followed by anything the scan had to leave out.
    fn with_scan_notice(&self, outcome: &str) -> String {
        [outcome, &self.scan_notice].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ")
    }
    fn begin_indexing(&mut self, status: &str, detail: String) {
        self.set_notice(String::new());
        self.scan_notice.clear();
        self.is_indexing = true;
        self.scan = ScanProgress::default();
        self.index_progress = None;
        self.indexing_detail = detail;
        self.status = status.into();
    }
    fn finish_indexing(&mut self, status: String) {
        self.is_indexing = false;
        self.index_progress = None;
        self.indexing_detail.clear();
        self.set_notice(self.with_scan_notice(&status));
        self.status = status;
        self.refresh();
    }
    fn can_scan(&mut self) -> bool {
        if self.is_indexing { return false }
        if self.is_game_running { self.status = "Indexing waits until the game closes".into() }
        !self.is_game_running
    }

    pub fn scan_library(&mut self) {
        if self.is_indexing { return }
        if self.clips_folder.is_empty() { self.status = "Choose a clips folder first".into(); return }
        if !self.can_scan() { return }
        self.begin_indexing("Scanning…", "Scanning for new clips…".into());
        let params = json!({"folder": self.clips_folder, "assumeStable": true});
        self.ask("scanLibrary", params, |m, r| {
            match r {
                Err(failure) => return m.finish_indexing(failure.to_string()),
                Ok(v) => {
                    m.receive_scan_time(&v);
                    m.scan_notice = list(&v["notices"], Value::as_str).join(" ");
                }
            }
            m.status = "Indexing…".into();
            m.indexing_detail = "Preparing local analysis…".into();
            m.ask("startInitialIndexAsync", json!({}), |m, r| m.receive_start(r));
        });
    }
    fn receive_scan_time(&mut self, v: &Value) { if let Some(at) = v["scannedAt"].as_str() { self.last_scan_at = at.into() } }
    fn receive_start(&mut self, reply: Reply) {
        match reply {
            Ok(v) if !v.is_object() => self.finish_indexing("Clipvault returned an invalid start result".into()),
            Ok(v) if v["started"].as_bool() == Some(false) => self.finish_indexing(format!("Indexing did not start: {}", reason(&v))),
            Ok(v) if v["count"].as_i64() == Some(0) => self.finish_indexing(UP_TO_DATE.into()),
            Ok(_) => {}
            Err(failure) => self.finish_indexing(failure.to_string()),
        }
    }

    pub fn scan_selected(&mut self) { if self.can_scan() { self.pick(Pick::Clips, |m, paths| m.scan_files(paths)) } }
    pub fn scan_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || !self.can_scan() { return }
        let detail = if paths.len() == 1 { "Preparing selected clip…".into() } else { format!("Preparing {} selected clips…", paths.len()) };
        self.begin_indexing("Scanning selection…", detail);
        let paths: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
        self.ask("scanFiles", json!({"paths": paths, "assumeStable": true}), |m, r| match r {
            Ok(v) if v.is_object() => {
                m.receive_scan_time(&v);
                let jobs: Vec<i64> = list(&v["jobIds"], Value::as_i64);
                if jobs.is_empty() { return m.finish_indexing("No clips selected for indexing".into()) }
                m.status = "Indexing selected clips…".into();
                m.ask("processJobsAsync", json!({"jobIds": jobs}), |m, r| m.receive_start(r));
            }
            Ok(_) => m.finish_indexing("Clipvault returned an invalid scan result".into()),
            Err(failure) => m.finish_indexing(failure.to_string()),
        });
    }

    /// What Ctrl+R and the scan button do: scan the folder, or pick clips when
    /// there is none yet.
    pub fn scan(&mut self) { if self.clips_folder.is_empty() { self.scan_selected() } else { self.scan_library() } }

    pub fn is_stopping(&self) -> bool { self.status == STOPPING }
    pub fn stop_indexing(&mut self) {
        if !self.is_indexing { return }
        self.indexing_detail = "Stopping after the current segment…".into();
        self.status = STOPPING.into();
        self.ask("cancelBatch", json!({}), |m, r| match r {
            Ok(v) if v["cancellationRequested"].as_bool() != Some(true) => m.finish_indexing("No active indexing batch".into()),
            Ok(_) => {}
            Err(failure) => m.status = failure.to_string(),
        });
    }

    pub fn retry(&mut self, job: &Job) {
        self.status = "Preparing retry…".into();
        let (id, filename) = (job.id, job.filename.clone());
        self.ask("retryJob", json!({"jobId": id}), move |m, r| {
            if let Err(failure) = r { m.status = failure.to_string(); return }
            m.is_indexing = true;
            m.index_progress = None;
            m.indexing_detail = format!("Resuming {filename}…");
            m.ask("processJobsAsync", json!({"jobIds": [id]}), |m, r| match r {
                Ok(v) if v["started"].as_bool() == Some(false) => m.finish_indexing(format!("Retry did not start: {}", reason(&v))),
                Ok(v) if !v.is_object() => m.finish_indexing("Clipvault returned an invalid retry result".into()),
                Ok(_) => {}
                Err(failure) => m.finish_indexing(failure.to_string()),
            });
        });
    }

    fn receive_index_progress(&mut self, p: &Value) {
        self.is_indexing = true;
        let (phase, job) = (p["phase"].as_str().unwrap_or(""), p["jobId"].as_i64().unwrap_or(0));
        match phase {
            "hud" => {
                self.scan.update(job, phase, None);
                self.index_progress = None;
                self.set_detail("Reading event banners and map labels…");
            }
            "visionSegment" => {
                let (done, total) = (p["completed"].as_i64().unwrap_or(0), p["total"].as_i64().unwrap_or(0));
                self.index_progress = (total > 0).then(|| done as f64 / total as f64);
                self.scan.update(job, phase, self.index_progress);
                self.set_detail(&format!("Analyzing video — segment {done} of {total}"));
            }
            "jobStage" => {
                let Some(state) = p["state"].as_str() else { return };
                self.scan.update(job, state, None);
                self.refresh_jobs();
                if state == "complete" {
                    self.refresh_library_stats();
                    self.refresh_folders();
                    if matches!(self.destination, Destination::Library | Destination::Folder(_)) { self.refresh_page() }
                }
                self.index_progress = None;
                self.set_detail(match state {
                    "probing" => "Reading clip metadata…",
                    "extracting_frames" => "Sampling the video timeline…",
                    "analyzing_vision" => "Reading game interface…",
                    "extracting_audio" => "Preparing audio tracks…",
                    "transcribing" => "Transcribing audio…",
                    "synthesizing" => "Organizing clip details…",
                    "embedding" => "Preparing semantic search…",
                    "complete" => "Finishing the index…",
                    "failed_retryable" | "failed_terminal" => "Indexing needs attention",
                    _ => "Updating the local index…",
                });
            }
            _ => {}
        }
    }
    fn set_detail(&mut self, text: &str) { self.indexing_detail = text.into() }

    fn receive_batch_change(&mut self, p: &Value) {
        match p["state"].as_str() {
            Some("starting") => {
                self.set_notice(String::new());
                self.refresh_jobs();
                self.is_indexing = true;
                self.index_progress = None;
                let count = p["count"].as_u64().unwrap_or(0) as usize;
                self.scan = ScanProgress::begin(count);
                self.indexing_detail = format!("Preparing {}…", plural(count, "clip", "clips"));
            }
            Some("finished") => {
                self.is_indexing = false;
                self.index_progress = None;
                self.indexing_detail.clear();
                let result = &p["result"];
                let failed = list(&result["jobs"], Job::read).iter().filter(|j| j.group() == JobGroup::Attention && j.state != "cancelled").count();
                let finished = "Indexing finished";
                self.status = if result["error"].is_object() {
                    result["error"]["message"].as_str().unwrap_or("Indexing stopped with an error").into()
                } else if failed > 0 {
                    // The raw error is in Activity and Logs, next to what to do about it.
                    if failed == 1 { "1 clip needs attention".into() } else { format!("{failed} clips need attention") }
                } else if result["cancelled"].as_bool() == Some(true) {
                    "Indexing stopped after the last completed segment".into()
                } else { finished.into() };
                let outcome = if self.status == finished { "" } else { &self.status };
                self.batch_notice = self.with_scan_notice(outcome);
                self.batch_needs_attention = failed > 0;
                self.refresh();
                self.refresh_model_runtime_status();
            }
            _ => {}
        }
    }

    /// The caption under the scan button.
    pub fn last_scan_label(&self, now: Timestamp) -> String {
        if self.last_scan_at.is_empty() { return "Not scanned yet".into() }
        match dates::engine(&self.last_scan_at) {
            None => "Last scan recorded".into(),
            Some(at) if (now.as_second() - at.as_second()).abs() < 60 => "Scanned just now".into(),
            Some(at) => format!("Scanned {}", dates::ago(at, now)),
        }
    }

    // ---- Folders ----------------------------------------------------------

    /// The sidebar shows this next to the folders, where the mistake was made.
    fn report_folder_error(&mut self, failure: Failure) {
        self.created_folders.clear();
        self.folder_notice = failure.plain();
        self.status = self.folder_notice.clone();
    }
    pub fn folder(&self, id: i64) -> Option<&Folder> { self.folders.iter().find(|f| f.id == id) }
    pub fn folder_name(&self, id: i64) -> &str { self.folder(id).map_or("Folder", |f| &f.name) }

    pub fn create_folder(&mut self, name: &str, icon: &str, color: &str) {
        self.ask("createFolder", json!({"name": name, "icon": icon, "color": color}), |m, r| match r {
            Ok(v) => if let Some(folder) = Folder::read(&v) {
                m.folder_notice.clear();
                let id = folder.id;
                m.folders.push(folder);
                m.go(Destination::Folder(id));
            },
            Err(failure) => m.report_folder_error(failure),
        });
    }
    /// Saves a folder's look, and its name when `name` is given and differs.
    pub fn update_folder(&mut self, folder: &Folder, name: Option<&str>, icon: &str, color: &str) {
        let mut params = json!({"folderId": folder.id, "icon": icon, "color": color});
        if let Some(name) = name.filter(|n| *n != folder.name) { params["name"] = name.into() }
        self.ask("updateFolder", params, |m, r| match r {
            Ok(v) => if let Some(updated) = Folder::read(&v) {
                m.folder_notice.clear();
                if let Some(folder) = m.folders.iter_mut().find(|f| f.id == updated.id) { *folder = updated }
            },
            Err(failure) => m.report_folder_error(failure),
        });
    }
    pub fn delete_folder(&mut self, id: i64) {
        self.ask("deleteFolder", json!({"folderId": id}), move |m, r| {
            if let Err(failure) = r { m.status = failure.to_string(); return }
            m.folders.retain(|f| f.id != id);
            m.created_folders.retain(|f| f.id != id);
            if m.destination == Destination::Folder(id) { m.go(Destination::Library) }
        });
    }
    pub fn generate_folders(&mut self) {
        if std::mem::replace(&mut self.is_generating_folders, true) { return }
        self.ask("generateFolders", json!({}), |m, r| {
            m.is_generating_folders = false;
            match r {
                Ok(v) => {
                    m.created_folders = list(&v["created"], Folder::read);
                    m.folders = list(&v["folders"], Folder::read);
                    m.folder_notice = match m.created_folders.len() {
                        0 if m.folders.iter().any(|f| f.kind == "auto") => "Your folders are up to date.".into(),
                        0 => "Index a few more clips first.".into(),
                        n => format!("Added {}.", plural(n, "folder", "folders")),
                    };
                }
                Err(failure) => m.report_folder_error(failure),
            }
        });
    }
    pub fn undo_generated_folders(&mut self) {
        let ids: Vec<i64> = std::mem::take(&mut self.created_folders).iter().map(|f| f.id).collect();
        self.ask("removeAutoFolders", json!({"folderIds": ids}), move |m, r| {
            if let Err(failure) = r { return m.report_folder_error(failure) }
            m.folder_notice.clear();
            if matches!(m.destination, Destination::Folder(id) if ids.contains(&id)) { m.go(Destination::Library) }
            m.refresh_folders();
        });
    }

    // ---- Clips ------------------------------------------------------------

    pub fn clip(&self, id: i64) -> Option<&Clip> { self.clips.iter().chain(&self.search_results).find(|c| c.id == id) }

    /// The star answers the click at once and goes back only if saving failed.
    pub fn toggle_favorite(&mut self, id: i64) {
        let known = self.selected_clip.as_ref().filter(|c| c.id == id).or_else(|| self.clip(id));
        let Some(on) = known.map(|c| !c.favorite) else { return };
        self.mark(id, on);
        self.ask("setFavorite", json!({"clipId": id, "favorite": on}), move |m, r| {
            if let Err(failure) = r {
                m.mark(id, !on);
                m.status = failure.plain();
                return;
            }
            m.refresh_folders();
            if matches!(m.destination, Destination::Folder(f) if m.folder(f).is_some_and(Folder::is_favorites)) { m.refresh_page() }
        });
    }
    fn mark(&mut self, id: i64, favorite: bool) {
        for clip in self.clips.iter_mut().chain(&mut self.search_results).chain(&mut self.selected_clip).filter(|c| c.id == id) {
            clip.favorite = favorite;
        }
    }

    pub fn assign(&mut self, clip: i64, folder: i64) {
        self.ask("assignClipToFolder", json!({"clipId": clip, "folderId": folder}), |m, r| match r {
            Err(failure) => m.status = failure.to_string(),
            Ok(_) => m.refresh_folders(),
        });
    }
    pub fn unassign(&mut self, clip: i64, folder: i64) {
        self.ask("removeClipFromFolder", json!({"clipId": clip, "folderId": folder}), |m, r| match r {
            Err(failure) => m.status = failure.to_string(),
            Ok(_) => m.refresh(),
        });
    }

    fn fetch_clip(&mut self, id: i64, then: impl FnOnce(&mut Self, Clip) + 'static) {
        self.ask("getClip", json!({"clipId": id}), |m, r| match r {
            Ok(v) => if let Some(clip) = Clip::read(&v) { then(m, clip) },
            Err(failure) => m.status = failure.to_string(),
        });
    }
    /// Whether a file is there, or nothing if its drive needs longer. `late` then runs with the answer.
    fn look(&mut self, path: &Path, late: impl FnOnce(&mut Self, bool) + 'static) -> Option<bool> {
        let (send, answer) = channel();
        let (path, exists) = (path.to_path_buf(), self.exists);
        std::thread::spawn(move || send.send(exists(&path)));
        match answer.recv_timeout(DRIVE_PATIENCE) {
            Err(RecvTimeoutError::Timeout) => { self.looking.push((answer, Box::new(late))); None }
            found => Some(found.unwrap_or(false)),
        }
    }

    /// Opens a clip's page. The list has most of it, the engine sends the rest.
    pub fn open(&mut self, clip: Clip) {
        const GONE: &str = "Source unavailable. Reconnect the drive to play this clip.";
        let id = clip.id;
        // The page of a clip on a slow drive opens anyway, and closes again if the file is gone.
        let found = self.look(Path::new(&clip.filepath), move |m, found| {
            if !found && m.selected_clip.as_ref().is_some_and(|c| c.id == id) {
                m.selected_clip = None;
                m.set_notice(GONE.into());
            }
        });
        if found == Some(false) { return self.set_notice(GONE.into()) }
        let start = clip.match_start;
        self.selected_clip = Some(clip);
        self.ask("getClip", json!({"clipId": id}), move |m, r| {
            let Ok(mut v) = r else { return };
            if v["match_start"].is_null() && v.is_object() { v["match_start"] = json!(start) }
            if let Some(detail) = Clip::read(&v) && m.selected_clip.as_ref().is_some_and(|c| c.id == detail.id) { m.selected_clip = Some(detail) }
        });
    }
    pub fn open_id(&mut self, id: i64) { self.fetch_clip(id, |m, clip| m.open(clip)) }
    pub fn reveal(&mut self, id: i64) {
        self.fetch_clip(id, |m, clip| {
            let path = PathBuf::from(&clip.filepath);
            let file = path.clone();
            let show = move |m: &mut Self, found: bool| if found { m.effects.push(Effect::Reveal(file)) } else {
                m.set_notice("Source unavailable. Reconnect the drive to see this file.".into());
            };
            if let Some(found) = m.look(&path, show.clone()) { show(m, found) }
        });
    }
    pub fn export(&mut self, clip: &Clip) {
        if clip.filepath.is_empty() { self.status = "The source clip is unavailable".into(); return }
        let (id, filename) = (clip.id, clip.filename.clone());
        self.pick(Pick::Export(filename.clone()), move |m, paths| {
            let params = json!({"clipId": id, "destination": paths[0].to_string_lossy(), "overwrite": true});
            m.ask("exportClip", params, move |m, r| m.status = match r {
                Ok(_) => format!("Exported {filename}"),
                Err(failure) => failure.to_string(),
            });
        });
    }
    /// A file the player can open. The engine copies formats it cannot read.
    pub fn playback(&mut self, clip: i64, then: impl FnOnce(&mut Self, Result<PathBuf, Failure>) + 'static) {
        self.ask("getPlayback", json!({"clipId": clip}), |m, r| {
            let path = r.and_then(|v| v["path"].as_str().map(PathBuf::from).ok_or(Failure::Malformed));
            then(m, path)
        });
    }

    // ---- Search -----------------------------------------------------------

    pub fn set_search_text(&mut self, text: String) {
        if self.search_text != text { self.search_text = text; self.invalidate_search() }
    }
    fn invalidate_search(&mut self) {
        self.search_request += 1;
        self.searched = false;
        self.searching = false;
        self.search_results.clear();
        self.search_notice.clear();
    }
    pub fn search(&mut self) {
        self.invalidate_search();
        if self.search_text.trim().is_empty() { return }
        let request = self.search_request;
        self.searching = true;
        self.ask("searchWithStatus", json!({"query": self.search_text}), move |m, r| {
            if request != m.search_request { return }
            m.searching = false;
            m.searched = true;
            match r {
                Ok(v) if v.is_object() => {
                    m.search_results = list(&v["clips"], Clip::read);
                    m.search_notice = v["warning"].as_str().unwrap_or("").into();
                }
                Ok(_) => m.search_notice = "Could not read search results.".into(),
                Err(failure) => m.search_notice = failure.to_string(),
            }
        });
    }

    // ---- Activity and logs ------------------------------------------------

    pub fn load_activity(&mut self, job: i64) {
        self.ask("getJobActivity", json!({"jobId": job}), move |m, r| if let Ok(v) = r && v.is_object() { m.job_activity = Some((job, JobActivity::read(&v))) });
    }
    pub fn load_logs(&mut self, older: bool) {
        self.new_problems = 0;
        let mut params = json!({"limit": LOG_PAGE});
        if older && let Some(last) = self.logs.last() { params["before"] = last.id.into() }
        self.ask("listLogs", params, move |m, r| {
            let Ok(v) = r else { return };
            let page = list(&v["entries"], LogEntry::read);
            m.more_logs = page.len() == LOG_PAGE;
            // Entries below zero are the app's own, which the engine never had.
            if !older { m.logs.retain(|l| l.id < 0) }
            let known: HashSet<i64> = m.logs.iter().map(|l| l.id).collect();
            m.logs.extend(page.into_iter().filter(|l| !known.contains(&l.id)));
            m.log_counts = v["counts"].as_object().into_iter().flatten().filter_map(|(k, n)| Some((k.clone(), n.as_u64()? as usize))).collect();
        });
    }
    pub fn clear_logs(&mut self) {
        self.ask("clearLogs", json!({}), |m, r| {
            if let Err(failure) = r { m.status = failure.to_string(); return }
            m.logs.clear();
            m.log_counts.clear();
            m.more_logs = false;
            m.new_problems = 0;
        });
    }
    fn receive_log(&mut self, entry: LogEntry) {
        // A repeat raises the count of the row that is already there.
        let before = self.logs.len();
        self.logs.retain(|l| l.id != entry.id);
        let first = entry.count == 1;
        if first && self.logs.len() == before { *self.log_counts.entry(entry.level.clone()).or_default() += 1 }
        if first && entry.level != "info" && self.destination != Destination::Logs { self.new_problems += 1 }
        self.logs.insert(0, entry);
    }

    pub fn perform(&mut self, action: EngineAction, clip: Option<i64>) {
        match action {
            EngineAction::RetryClip => match self.jobs.iter().find(|j| Some(j.clip_id) == clip).cloned() {
                Some(job) => self.retry(&job),
                None => self.status = "That clip is no longer in the library".into(),
            },
            EngineAction::OpenClip => if let Some(id) = clip { self.open_id(id) },
            EngineAction::DownloadModels => { self.go(Destination::Settings); self.download_models() }
            EngineAction::ChooseFolder => self.choose_clips_folder(),
            EngineAction::Rescan => self.scan_library(),
            EngineAction::UnloadModels => self.unload_models(),
            EngineAction::InstallTesseract | EngineAction::InstallFfmpeg => {
                let command = action.command().unwrap_or("");
                self.effects.push(Effect::Copy(command.into()));
                self.set_notice(format!("Copied “{command}”. Paste it into Terminal, then scan again."));
            }
        }
    }

    /// False when there is no engine to start, and only a new install helps.
    pub fn can_restart(&self) -> bool { self.engine.is_some() }
    /// Starts the engine again after it was given up on.
    pub fn restart_engine(&mut self) {
        if let Some(engine) = &mut self.engine {
            self.engine_down = false;
            self.status = "Starting Clipvault…".into();
            engine.revive()
        }
    }
}

fn reason(v: &Value) -> &str { v["reason"].as_str().unwrap_or("not available") }

/// The last `max` bytes, starting at a whole character.
fn suffix(text: &str, max: usize) -> &str {
    let mut from = text.len().saturating_sub(max);
    while !text.is_char_boundary(from) { from += 1 }
    &text[from..]
}
