//! `server.py`: answers the app's messages. The contract is the same as on the Mac.

use std::cmp::Reverse;
use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, TryLockError};
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use cv_core::{
    Cancel, EmbeddingProvider, EngineError, EventHook, JobState, Json, Object, PROTOCOL_VERSION, Result, VERSION,
    VisionProvider, pyjson, pytext,
};
use cv_library::discovery::{self, DiscoveryService};
use cv_library::logbook::{self, Entry, Logbook};
use cv_library::monitoring::Coordinator;
use cv_library::storage::{FolderChange, SCHEMA_VERSION, Storage};
use cv_library::{Emit, activity, fake_mode, organize, paths, search};
use cv_vision::{games, ocr};
use serde_json::json;

use crate::downloads::{Consent, Downloads, free_space, model_name, model_names};
use crate::media::Media;
use crate::models::{Hardware, VisionModel, choose_files, find_tool, is_program};
use crate::pipeline::{self, IndexEngine};
use crate::providers::{self, BgeCpu, LlamaVision, ProviderFactory, Providers, WhisperCli};

/// Where the library is: `CLIPVAULT_DATA_DIR`, or `%LOCALAPPDATA%\Clipvault`.
///
/// Off Windows there is no default, so a test build can never open the Mac app's library.
pub fn default_data_dir() -> Result<PathBuf> {
    if let Some(folder) = std::env::var_os("CLIPVAULT_DATA_DIR").filter(|folder| !folder.is_empty()) {
        return Ok(PathBuf::from(folder));
    }
    standard_folder()
}

/// `%LOCALAPPDATA%\Clipvault`, where the app keeps the library.
fn standard_folder() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
        // SAFETY: the call returns a string that ends in zero, and this frees it once.
        let found = unsafe {
            let text = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None);
            text.map(|text| {
                let folder = text.to_hstring();
                CoTaskMemFree(Some(text.0 as _));
                folder
            })
        };
        found
            .map(|folder| PathBuf::from(folder.to_os_string()).join("Clipvault"))
            .map_err(|error| cv_core::EngineError::new("OSError", error.message()))
    }
    #[cfg(not(windows))]
    Err(cv_core::EngineError::runtime("set CLIPVAULT_DATA_DIR to a library folder"))
}

/// Playback copies are made again when needed, so only recent ones are kept.
const PLAYBACK_BYTES: u64 = 10_000_000_000;
/// These can take seconds, and the app must keep getting answers meanwhile.
const SLOW_METHODS: [&str; 6] =
    ["getPlayback", "exportClip", "downloadModels", "getModelStatus", "scanLibrary", "scanFiles"];
/// These use the models, so they take turns on one thread of their own.
const MODEL_METHODS: [&str; 3] = ["searchWithStatus", "loadModels", "unloadModels"];
/// Stopping is for the whole scan, so the clip it interrupted is still wanted.
/// A clip whose drive was away is wanted once its file is back.
const PENDING: [JobState; 4] =
    [JobState::Queued, JobState::Cancelled, JobState::FailedRetryable, JobState::Unavailable];

#[derive(Default)]
struct Batch {
    active: bool,
    thread: Option<JoinHandle<()>>,
}

pub struct Backend {
    pub storage: Arc<Storage>,
    discovery: Arc<DiscoveryService>,
    media: Media,
    factory: Option<ProviderFactory>,
    downloads: Downloads,
    /// With the vision model they were made for.
    providers: Mutex<Option<(VisionModel, Providers)>>,
    /// The search model alone, while another model is not downloaded.
    search_only: Mutex<Option<Arc<dyn EmbeddingProvider>>>,
    batch: Mutex<Batch>,
    cancel: AtomicBool,
    playback: Mutex<()>,
    events: Arc<Mutex<Emit>>,
    log: Logbook,
    last_background: Mutex<(String, Vec<i64>)>,
    poll_error: Mutex<Option<(String, Instant)>>,
    coordinator: Arc<Coordinator>,
    /// Clips whose picture was tried since the engine started, by id and fingerprint.
    pictured: Mutex<HashSet<(i64, String)>>,
    /// Clips whose picture shows one shade, once they were looked for.
    dark: Mutex<Option<Vec<Object>>>,
    /// Finished clips to read again, and those already tried since the engine started.
    outdated: Mutex<HashSet<i64>>,
    read_again: Mutex<HashSet<i64>>,
    /// Held as long as this engine lives. See `claim`.
    claim: Mutex<Option<File>>,
}

/// A panic in one answer must not stop the next.
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work`. A panic becomes an ordinary error, so the app gets an answer.
fn guarded<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let said = panic.downcast_ref::<String>().map(String::as_str).or(panic.downcast_ref::<&str>().copied());
        Err(EngineError::runtime(format!("internal error: {}", said.unwrap_or("unknown"))))
    })
}

/// Frees the batch when it is dropped.
struct Claim<'a>(&'a Backend);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        *lock(&self.0.batch) = Batch::default();
    }
}

struct Stop<'a>(&'a AtomicBool);

impl Cancel for Stop<'_> {
    fn check(&self) -> Result<()> {
        if self.0.load(Ordering::SeqCst) { Err(EngineError::cancelled()) } else { Ok(()) }
    }
}

impl Backend {
    /// Without a factory it uses the models in the data folder.
    fn new(storage: Storage, factory: Option<ProviderFactory>) -> Result<Arc<Self>> {
        let storage = Arc::new(storage);
        let discovery = Arc::new(DiscoveryService::new(Arc::clone(&storage), 30.0));
        let events: Arc<Mutex<Emit>> = Arc::new(Mutex::new(Arc::new(|_, _| {})));
        let emit: Emit = {
            let events = Arc::clone(&events);
            Arc::new(move |event, payload| {
                // The lock is not held during the call, which may lead to another event.
                let send = Arc::clone(&*lock(&events));
                send(event, payload);
            })
        };
        let backend = Arc::new_cyclic(|this: &Weak<Self>| {
            let (queue, background, pictures) = (this.clone(), this.clone(), this.clone());
            let process: Box<dyn Fn() -> Result<Json> + Send + Sync> = Box::new(move || match queue.upgrade() {
                Some(backend) => guarded(|| backend.process_queue(true)),
                None => Ok(json!({"started": false, "reason": "busy"})),
            });
            let pictures = Box::new(move || match pictures.upgrade() {
                Some(backend) => guarded(|| backend.make_pictures(4.0)).map(drop),
                None => Ok(()),
            });
            let report: Emit = Arc::new(move |event, payload| {
                if let Some(backend) = background.upgrade() {
                    backend.background_event(event, payload);
                }
            });
            let coordinator = Coordinator::new(
                Arc::clone(&storage),
                Arc::clone(&discovery),
                process,
                pictures,
                report,
                5.0,
                60.0,
                pipeline::monotonic(),
            );
            Self {
                log: Logbook::new(Arc::clone(&storage), emit),
                downloads: Downloads::new(&storage.data_dir.join("models")),
                coordinator: Arc::new(coordinator),
                media: Media::new(),
                storage,
                discovery,
                factory,
                events,
                providers: Mutex::default(),
                search_only: Mutex::default(),
                batch: Mutex::default(),
                cancel: AtomicBool::new(false),
                playback: Mutex::default(),
                last_background: Mutex::default(),
                poll_error: Mutex::default(),
                pictured: Mutex::default(),
                dark: Mutex::default(),
                outdated: Mutex::default(),
                read_again: Mutex::default(),
                claim: Mutex::default(),
            }
        });
        backend.downloads.choose(backend.vision_model());
        for clip in &backend.storage.recovered {
            let (level, source, message, _, action) = activity::known_problem("interrupted").expect("a known problem");
            let clip = Some(clip);
            backend.log.add(Entry { level, source, code: "interrupted", message, clip, action, ..Entry::default() });
        }
        if backend.test_models() {
            backend.storage.set_setting(fake_mode::MARK, &true.into())?;
        } else if let Err(error) = fake_mode::repair(&backend.storage, &backend.log) {
            if !error.is("Error") {
                return Err(error);
            }
            // Another engine may be busy. The next start tries again.
            let said = "The library could not be checked for results that need to be made again. \
                        Restart Clipvault to try again.";
            backend.note("error", "library", "repair_failed", said, "", Some(&error));
        }
        Ok(backend)
    }

    /// Whether the transcripts and descriptions are made up.
    fn test_models(&self) -> bool {
        self.factory.is_some()
    }

    /// Where events go. Set it before `serve` or the first `dispatch`.
    pub fn on_event(&self, send: Emit) {
        *lock(&self.events) = send;
    }

    fn emit(&self, event: &str, payload: Json) {
        let send = Arc::clone(&*lock(&self.events));
        send(event, payload);
    }

    fn note(&self, level: &str, source: &str, code: &str, message: &str, action: &str, error: Option<&EngineError>) {
        self.log.add(Entry { level, source, code, message, action, error, ..Entry::default() });
    }

    /// Gives clips without a picture one, a few at a time and newest first.
    ///
    /// This covers waiting clips, and clips whose picture was lost or never made. Runs
    /// between folder checks, so a large library does not hold anything else up.
    fn make_pictures(&self, seconds: f64) -> Result<usize> {
        if !(is_program(&self.media.ffmpeg) && is_program(&self.media.ffprobe)) {
            return Ok(0);
        }
        let (began, mut made, mut all) = (Instant::now(), 0, true);
        let mut waiting = self.storage.clips_without_picture()?;
        let mut dark = lock(&self.dark);
        if dark.is_none() {
            // Pictures made before black frames were passed over get one more try.
            let checked = self.storage.get_setting("picturesChecked")?.is_some_and(|value| pytext::truthy(&value));
            let clear = |path: &Path| games::picture_detail(path) >= games::CLEAR_PICTURE;
            *dark = Some(if checked { vec![] } else { self.storage.dark_pictures(clear)? });
        }
        waiting.extend(dark.iter().flatten().cloned());
        drop(dark);
        for clip in waiting {
            let of = |key: &str| clip[key].as_str().unwrap_or_default();
            let id = clip["id"].as_i64().unwrap_or_default();
            let key = (id, of("fingerprint").to_string());
            let source = Path::new(of("filepath"));
            if lock(&self.pictured).contains(&key) || !source.is_file() {
                continue;
            }
            if began.elapsed().as_secs_f64() > seconds || self.coordinator.stopping() {
                all = false;
                break;
            }
            lock(&self.pictured).insert(key); // One try for each start of the engine.
            let known = clip["duration"].as_f64().filter(|length| *length != 0.0);
            let length = known.map_or_else(|| self.media.probe(source).map(|probe| probe.duration), Ok);
            let picture = self.storage.thumbnail_file(id);
            if length.and_then(|length| self.media.extract_thumbnail(source, &picture, length)).is_ok() {
                made += 1;
            }
        }
        if all {
            self.storage.set_setting("picturesChecked", &true.into())?;
        }
        if made > 0 {
            self.emit("libraryChanged", json!({"newJobIds": []}));
        }
        Ok(made)
    }

    fn background_event(&self, event: &str, payload: Json) {
        self.emit(event, payload.clone());
        if event == "sourceAvailability" && payload["available"] == false {
            let said =
                "The clips folder is not available, so new clips cannot be found. Its drive may be disconnected.";
            self.note("warning", "library", "folder_unavailable", said, "chooseFolder", None);
        } else if event == "sourceAvailability" {
            self.note("info", "library", "folder_available", "The clips folder is available again.", "", None);
        } else if event == "backendError" {
            // The folder is checked every few seconds. Report a lasting problem now and then.
            let detail = format!("{}: {}", pytext::str(&payload["code"]), pytext::str(&payload["message"]));
            let mut last = lock(&self.poll_error);
            if last.as_ref().is_some_and(|(said, at)| *said == detail && at.elapsed().as_secs() <= 600) {
                return;
            }
            *last = Some((detail.clone(), Instant::now()));
            self.log.add(Entry {
                level: "warning",
                source: "library",
                code: "check_failed",
                message: "The last check for new clips did not finish. Clipvault will keep trying.",
                detail: &detail,
                action: "rescan",
                ..Entry::default()
            });
        }
    }

    /// The setting `visionModel`.
    fn vision_model(&self) -> VisionModel {
        let setting = self.storage.get_setting("visionModel").ok().flatten();
        setting.and_then(|name| VisionModel::parse(name.as_str()?)).unwrap_or_default()
    }

    fn installed_providers(&self, model: VisionModel) -> Result<Providers> {
        let (vision, speech) = (self.downloads.vision_files()?, self.downloads.speech_file()?);
        let search = self.downloads.local_path("embedding")?;
        let tool = |name: &str| {
            let missing = || EngineError::runtime(format!("{name} is not installed beside the engine"));
            find_tool(name).ok_or_else(missing)
        };
        let plan = choose_files(model, &Hardware::detect());
        let vision: Arc<dyn VisionProvider> = Arc::new(LlamaVision::new(&tool("llama-server")?, &plan, vision));
        let mut speech = WhisperCli::new(&tool("whisper-cli")?, &speech);
        if plan.one_at_a_time {
            speech = speech.after(Arc::clone(&vision));
        }
        let (transcription, embedding) = (Arc::new(speech), Arc::new(BgeCpu::new(&search)));
        Ok(Providers { vision, transcription, embedding, notice: plan.notice })
    }

    fn providers(self: &Arc<Self>) -> Result<Providers> {
        let model = self.vision_model();
        let mut held = lock(&self.providers);
        if let Some((_, providers)) = held.as_ref().filter(|(made_for, _)| *made_for == model) {
            return Ok(providers.clone());
        }
        let mut providers = match &self.factory {
            Some(factory) => factory()?,
            None => self.installed_providers(model)?,
        };
        if let Some(search) = lock(&self.search_only).take() {
            // A search may be using it on another thread, so keep it loaded.
            providers.embedding = search;
        }
        providers.vision.set_event_hook(self.hook("vision"));
        providers.transcription.set_event_hook(self.hook("transcription"));
        providers.embedding.set_event_hook(self.hook("embedding"));
        if !providers.notice.is_empty() {
            self.note("warning", "models", "low_graphics_memory", &providers.notice, "", None);
        }
        *held = Some((model, providers.clone()));
        Ok(providers)
    }

    fn hook(self: &Arc<Self>, role: &'static str) -> EventHook {
        let backend = Arc::downgrade(self);
        Arc::new(move |kind, facts| {
            let Some(backend) = backend.upgrade() else { return };
            let mut facts = facts.clone();
            if let Some(Json::String(model)) = facts.get_mut("model") {
                *model = model_name(model).into();
            }
            logbook::model_event(&backend.log, role, kind, &facts);
        })
    }

    /// The search model alone. It must work while a new video model is not downloaded yet.
    fn search_model(self: &Arc<Self>) -> Result<Arc<dyn EmbeddingProvider>> {
        match self.providers() {
            Err(error) if error.code == "ModelDownloadError" => {}
            found => return found.map(|providers| providers.embedding),
        }
        // Held first, as in `providers`, so the two never wait for each other.
        let held = lock(&self.providers);
        if let Some((_, providers)) = held.as_ref() {
            return Ok(Arc::clone(&providers.embedding));
        }
        let mut alone = lock(&self.search_only);
        if let Some(model) = alone.as_ref() {
            return Ok(Arc::clone(model));
        }
        let model: Arc<dyn EmbeddingProvider> = Arc::new(BgeCpu::new(&self.downloads.local_path("embedding")?));
        model.set_event_hook(self.hook("embedding"));
        *alone = Some(Arc::clone(&model));
        Ok(model)
    }

    /// One call of the 44 methods. An unknown one is a ValueError.
    pub fn dispatch(self: &Arc<Self>, method: &str, params: &Object) -> Result<Json> {
        let none = || Json::Null;
        let text = |key: &str| params.get(key).filter(|value| pytext::truthy(value)).map_or(String::new(), pytext::str);
        let words = |key: &str| params.get(key).and_then(Json::as_str);
        Ok(match method {
            "handshake" => {
                let requested = integer(params, "protocolVersion", PROTOCOL_VERSION)?;
                if requested != PROTOCOL_VERSION {
                    return Err(EngineError::value(format!("unsupported protocol version {requested}")));
                }
                json!({
                    "protocolVersion": PROTOCOL_VERSION, "engineVersion": VERSION, "schemaVersion": SCHEMA_VERSION,
                    "testModels": self.test_models(),
                })
            }
            "getSystemStatus" => json!({
                "platform": std::env::consts::OS,
                "machine": std::env::consts::ARCH,
                "python": "",
                "ffmpeg": find_tool("ffmpeg").is_some(),
                "ffprobe": find_tool("ffprobe").is_some(),
                "packages": {
                    "llama-server": find_tool("llama-server").is_some(),
                    "whisper-cli": find_tool("whisper-cli").is_some(),
                },
                "testModels": self.test_models(),
                "graphicsNotice": choose_files(self.vision_model(), &Hardware::detect()).notice,
            }),
            "getModelStatus" => self.downloads.status()?.into(),
            "getModelRuntimeStatus" => self.runtime_status(),
            "getSettings" => self.storage.all_settings()?.into(),
            "updateSettings" => {
                if params.contains_key("visionModel") {
                    self.refuse_during_batch("changed")?;
                }
                let before = self.vision_model();
                for (key, value) in params {
                    self.storage.set_setting(key, value)?;
                }
                let now = self.vision_model();
                if now != before {
                    // The other model would keep the graphics card's memory.
                    self.unload();
                }
                self.downloads.choose(now);
                self.storage.all_settings()?.into()
            }
            "scanLibrary" | "reconcileLibrary" => self.scan_library(params)?,
            "scanFiles" => self.scan_files(params)?,
            "startInitialIndex" | "processQueueNow" => {
                self.process_queue(params.get("background").is_some_and(pytext::truthy))?
            }
            "startInitialIndexAsync" => self.start_batch(self.jobs_to_run()?)?,
            "processJobs" => self.process_jobs(self.job_ids(params)?, false)?,
            "processJobsAsync" => self.start_batch(self.job_ids(params)?)?,
            "setGameActivity" => {
                let active = params.get("active").is_some_and(pytext::truthy);
                self.storage.set_setting("gameActive", &active.into())?;
                self.coordinator.set_game_active(active);
                json!({"gameActive": active})
            }
            "pauseIndexing" => {
                self.storage.set_setting("paused", &true.into())?;
                self.cancel_batch();
                json!({"paused": true})
            }
            "resumeIndexing" => {
                self.storage.set_setting("paused", &false.into())?;
                json!({"paused": false})
            }
            "cancelBatch" => self.cancel_batch(),
            "retryJob" => {
                let job = required(params, "jobId")?;
                self.storage.transition_job(job, JobState::Queued, "", "", false)?;
                self.storage.get_job(job)?.map_or_else(none, Json::Object)
            }
            "listJobs" => {
                let wanted = params.get("states").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
                let states: Vec<JobState> = wanted.iter().filter_map(|name| JobState::parse(name.as_str()?)).collect();
                // No clip is in a state that does not exist.
                let unknown = !wanted.is_empty() && states.is_empty();
                if unknown { json!([]) } else { rows(self.storage.list_jobs(&states, None)?) }
            }
            "listClips" => rows(self.storage.list_clips(
                integer(params, "limit", 100)?,
                integer(params, "offset", 0)?,
                optional(params, "folderId")?,
            )?),
            "getClip" => self.storage.get_clip_detail(required(params, "clipId")?)?.map_or_else(none, Json::Object),
            "exportClip" => self.export_clip(params)?,
            "getPlayback" => self.get_playback(required(params, "clipId")?)?,
            "getLibraryStats" => self.storage.library_stats()?.into(),
            "listFolders" => rows(self.storage.list_folders()?),
            "createFolder" => {
                let name = text("name");
                let values = FolderChange { name: Some(&name), icon: words("icon"), color: words("color") };
                self.storage.create_folder(values)?.into()
            }
            "updateFolder" => {
                let values = FolderChange { name: words("name"), icon: words("icon"), color: words("color") };
                self.storage.update_folder(required(params, "folderId")?, values)?.into()
            }
            "renameFolder" => self.storage.rename_folder(required(params, "folderId")?, &text("name"))?.into(),
            "generateFolders" => {
                let created = organize::generate(&self.storage)?;
                let folders = self.storage.list_folders()?;
                let new = |folder: &&Object| folder["id"].as_i64().is_some_and(|id| created.contains(&id));
                json!({"created": folders.iter().filter(new).collect::<Vec<_>>(), "folders": folders})
            }
            "removeAutoFolders" => {
                let folders = params.get("folderIds").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
                json!({"removed": self.storage.remove_auto_folders(folders)?})
            }
            "deleteFolder" => {
                let folder = required(params, "folderId")?;
                self.storage.delete_folder(folder)?;
                json!({"deleted": true, "folderId": folder})
            }
            "assignClipToFolder" => {
                let (clip, folder) = (required(params, "clipId")?, required(params, "folderId")?);
                self.storage.assign_clip_to_folder(clip, folder)?;
                json!({"assigned": true, "clipId": clip, "folderId": folder})
            }
            "removeClipFromFolder" => {
                let (clip, folder) = (required(params, "clipId")?, required(params, "folderId")?);
                self.storage.remove_clip_from_folder(clip, folder)?;
                json!({"removed": true, "clipId": clip, "folderId": folder})
            }
            "setFavorite" => {
                let clip = required(params, "clipId")?;
                let favorite = params.get("favorite").is_none_or(pytext::truthy);
                self.storage.set_favorite(clip, favorite)?;
                json!({"clipId": clip, "favorite": favorite})
            }
            "getJobActivity" => {
                let job = required(params, "jobId")?;
                activity::job_activity(&self.storage, &self.log, job, &model_names())?.into()
            }
            "listLogs" => {
                let limit = params.get("limit").filter(|limit| pytext::truthy(limit));
                let limit = limit.map_or(Ok(100), whole)?;
                let clip = optional(params, "clipId")?;
                let before = params.get("before").filter(|before| !before.is_null());
                self.log.entries(&text("level"), &text("source"), clip, before, limit)?.into()
            }
            "clearLogs" => self.log.clear()?.into(),
            "search" => self.search(params)?["clips"].take(),
            "searchWithStatus" => self.search(params)?,
            "downloadModels" => self.download_models(params)?,
            "loadModels" => {
                self.refuse_during_batch("loaded")?;
                let loaded = self.providers().and_then(|models| {
                    models.vision.load()?;
                    models.transcription.load()?;
                    models.embedding.load()
                });
                if let Err(error) = loaded {
                    self.log_start_failure(&error, "The models could not be loaded");
                    self.unload();
                    return Err(error);
                }
                self.runtime_status()
            }
            "unloadModels" => {
                self.refuse_during_batch("unloaded")?;
                self.unload();
                self.runtime_status()
            }
            "shutdown" => self.shutdown(),
            _ => return Err(EngineError::value(format!("unknown method: {method}"))),
        })
    }

    fn download_models(&self, params: &Object) -> Result<Json> {
        let keys = params.get("keys").and_then(Json::as_array);
        let keys: Option<Vec<String>> = keys.map(|keys| keys.iter().map(pytext::str).collect());
        let progress = |payload| self.emit("modelDownloadProgress", payload);
        match self.downloads.run(keys.as_deref(), Consent(()), &progress) {
            Ok(statuses) => Ok(json!({"status": "complete", "models": statuses})),
            Err(error) => {
                let message = match error.code {
                    "InsufficientDiskSpace" => {
                        "The models were not downloaded because there is not enough free disk space."
                    }
                    "OfflineModelError" => "The models were not downloaded because offline mode is on.",
                    _ => "The models were not downloaded. Check the internet connection, then download them again.",
                };
                self.note("error", "models", "download_failed", message, "downloadModels", Some(&error));
                Err(error)
            }
        }
    }

    fn runtime_status(&self) -> Json {
        let held = lock(&self.providers).as_ref().map(|(_, providers)| providers.clone());
        let loaded = held.map_or_else(
            || [false, false, lock(&self.search_only).as_ref().is_some_and(|model| model.is_loaded())],
            |models| [models.vision.is_loaded(), models.transcription.is_loaded(), models.embedding.is_loaded()],
        );
        let count = loaded.iter().filter(|loaded| **loaded).count();
        let state = match count {
            3 => "loaded",
            0 => "unloaded",
            _ => "partial",
        };
        let models = ["vision", "transcription", "embedding"].into_iter().zip(loaded);
        let models: Vec<Json> = models.map(|(key, loaded)| json!({"key": key, "loaded": loaded})).collect();
        json!({"state": state, "loadedCount": count, "models": models})
    }

    fn refuse_during_batch(&self, what: &str) -> Result<()> {
        match lock(&self.batch).active {
            true => Err(EngineError::runtime(format!("models cannot be {what} while indexing is active"))),
            false => Ok(()),
        }
    }

    fn unload(&self) {
        let held = lock(&self.providers).take();
        let alone = lock(&self.search_only).take();
        if let Some(model) = alone {
            model.unload();
        }
        if let Some((_, models)) = held {
            models.vision.unload();
            models.transcription.unload();
            models.embedding.unload();
        }
    }

    fn log_start_failure(&self, error: &EngineError, what: &str) {
        let code = activity::problem(error, "", None);
        let (reason, action) = match code {
            "models_missing" => (" because a model is not downloaded", "downloadModels"),
            "out_of_memory" => (" because there was not enough free memory", "unloadModels"),
            "disk_full" => (" because the disk is full", ""),
            "engine_incomplete" => (" because part of the engine is not installed", ""),
            _ => ("", ""),
        };
        let code = if code == "clip_failed" { "start_failed" } else { code };
        self.note("error", "models", code, &format!("{what}{reason}."), action, Some(error));
    }

    fn scan_library(&self, params: &Object) -> Result<Json> {
        let scan = || {
            let given = params.get("folder").filter(|folder| pytext::truthy(folder)).cloned();
            let folder = match given {
                Some(folder) => Some(folder),
                None => self.storage.get_setting("clipsFolder")?.filter(pytext::truthy),
            };
            let folder = folder.ok_or_else(|| EngineError::value("clipsFolder is not configured"))?;
            self.storage.set_setting("clipsFolder", &folder)?;
            let root = PathBuf::from(pytext::str(&folder));
            let jobs = self.discovery.scan(&root, params.get("assumeStable").is_some_and(pytext::truthy), None)?;
            let at = self.scanned()?;
            Ok(json!({
                "newJobIds": jobs, "newCount": jobs.len(), "scannedAt": at, "notices": self.discovery.notices(),
            }))
        };
        scan().inspect_err(|error: &EngineError| {
            let (code, said, action) = if error.is("OSError") || error.is("ValueError") {
                let said =
                    "The clips folder could not be scanned. It may have moved, or its drive may be disconnected.";
                ("scan_failed", said, "chooseFolder")
            } else {
                ("check_failed", "The last check for new clips did not finish.", "rescan")
            };
            self.note("warning", "library", code, said, action, Some(error));
        })
    }

    fn scanned(&self) -> Result<String> {
        let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string();
        self.storage.set_setting("lastScanAt", &at.as_str().into())?;
        Ok(at)
    }

    fn scan_files(&self, params: &Object) -> Result<Json> {
        let listed = params.get("paths").and_then(Json::as_array);
        let files = listed.and_then(|files| files.iter().map(|file| file.as_str().map(PathBuf::from)).collect());
        let files: Vec<PathBuf> = files.ok_or_else(|| EngineError::value("paths must be a list of clip file paths"))?;
        let stable = params.get("assumeStable").is_some_and(pytext::truthy);
        let jobs = self.discovery.scan_files(&files, stable, None).inspect_err(|error| {
            if error.is("OSError") || error.is("ValueError") {
                let formats = discovery::formats();
                let (last, others) = formats.split_last().expect("some formats");
                let said = format!(
                    "The chosen clips could not be added. {} and {last} files on a connected drive work.",
                    others.join(", ")
                );
                self.note("warning", "library", "import_failed", &said, "", Some(error));
            }
        })?;
        let at = self.scanned()?;
        Ok(json!({"jobIds": jobs, "count": jobs.len(), "scannedAt": at}))
    }

    fn clip(&self, clip: i64) -> Result<Object> {
        self.storage.get_clip(clip)?.ok_or_else(|| EngineError::key(&format!("unknown clip {clip}")))
    }

    fn export_clip(&self, params: &Object) -> Result<Json> {
        let clip = self.clip(required(params, "clipId")?)?;
        let source = paths::resolve(Path::new(clip["filepath"].as_str().unwrap_or_default()));
        let wanted = params.get("destination").map_or_else(String::new, pytext::str);
        let destination = paths::resolve(&paths::expand(Path::new(&wanted)));
        let suffix = paths::suffix(&source);
        if paths::suffix(&destination) != suffix {
            let kept = source.extension().map_or("source".into(), |suffix| format!(".{}", suffix.to_string_lossy()));
            return Err(EngineError::value(format!("original export must keep the {kept} file extension")));
        }
        let shown = destination.to_string_lossy().into_owned();
        if !source.exists() {
            let said = format!("source clip is unavailable: {}", source.display());
            return Err(EngineError::new("FileNotFoundError", said));
        }
        if let Some(folder) = destination.parent().filter(|folder| !folder.is_dir()) {
            return Err(EngineError::value(format!("export folder does not exist: {}", folder.display())));
        }
        if source == destination {
            return Err(EngineError::value("export destination must differ from the source clip"));
        }
        if destination.exists() && !params.get("overwrite").is_some_and(pytext::truthy) {
            return Err(EngineError::new("FileExistsError", format!("export destination already exists: {shown}")));
        }
        let failed = |error: std::io::Error| EngineError::file(&error, &destination);
        fs::copy(&source, &destination).map_err(failed)?;
        // Like `shutil.copy2`, the copy keeps the clip's date where the drive can store it.
        if let Ok(time) = source.metadata().and_then(|file| file.modified())
            && let Ok(copy) = fs::File::options().write(true).open(&destination)
        {
            let _ = copy.set_modified(time);
        }
        let bytes = destination.metadata().map_err(failed)?.len();
        Ok(json!({"destination": shown, "bytes": bytes, "format": "original"}))
    }

    /// A file the player can open. The original is never changed, and export uses it.
    fn get_playback(&self, id: i64) -> Result<Json> {
        let clip = self.clip(id)?;
        let path = clip["filepath"].as_str().unwrap_or_default();
        let source = Path::new(path);
        if !source.is_file() {
            return Err(EngineError::new("FileNotFoundError", format!("source clip is unavailable: {path}")));
        }
        let _one = lock(&self.playback);
        if self.media.plays_as_is(source)? {
            return Ok(json!({"path": path, "copied": false}));
        }
        let folder = self.storage.data_dir.join("playback");
        let fingerprint = clip["fingerprint"].as_str().unwrap_or_default();
        let tail: String = fingerprint.rsplit(':').next().unwrap_or_default().chars().take(16).collect();
        let copy = folder.join(format!("{id}-{tail}.mp4"));
        let listed = |ending: &str| -> Result<Vec<PathBuf>> {
            let files = fs::read_dir(&folder).map_err(|error| EngineError::file(&error, &folder))?;
            let files = files.filter_map(|file| Some(file.ok()?.path()));
            Ok(files.filter(|file| paths::suffix(file) == ending).collect())
        };
        if copy.is_file() {
            // Marks it as used, so it is kept.
            let _ = fs::File::options().write(true).open(&copy).and_then(|file| file.set_modified(SystemTime::now()));
        } else {
            fs::create_dir_all(&folder).map_err(|error| EngineError::file(&error, &folder))?;
            // Left when the app quit halfway.
            for unfinished in listed(".partial")? {
                fs::remove_file(&unfinished).map_err(|error| EngineError::file(&error, &unfinished))?;
            }
            let size = source.metadata().map_err(|error| EngineError::file(&error, source))?.len();
            if free_space(&folder)? < size + 1_000_000_000 {
                let said = "there is not enough free space to prepare this clip for playback";
                return Err(EngineError::runtime(said));
            }
            self.media.rewrap(source, &copy)?;
        }
        let mut copies: Vec<(SystemTime, u64, PathBuf)> = listed(".mp4")?
            .into_iter()
            .filter_map(|file| {
                let about = file.metadata().ok()?;
                Some((about.modified().ok()?, about.len(), file))
            })
            .collect();
        copies.sort_by_key(|(used, ..)| Reverse(*used));
        let mut total = 0;
        for (_, size, old) in copies {
            total += size;
            if total > PLAYBACK_BYTES && old != copy {
                // Windows keeps a file that is still open. It goes next time.
                let _ = fs::remove_file(&old);
            }
        }
        Ok(json!({"path": copy.to_string_lossy(), "copied": true}))
    }

    fn rules(&self) -> String {
        pipeline::rules(&self.downloads.deciding())
    }

    /// Waiting clips first. Then finished ones that were read with older rules.
    fn jobs_to_run(&self) -> Result<Vec<i64>> {
        let mut jobs = self.waiting_jobs()?;
        // Without a text reader another look would find less than the first one did.
        let mut again = if ocr::path().is_some() { self.storage.outdated_jobs(&self.rules())? } else { vec![] };
        // One try for each start of the engine, so a clip that fails is not tried for ever.
        again.retain(|job| !lock(&self.read_again).contains(job));
        *lock(&self.outdated) = again.iter().copied().collect();
        if !again.is_empty() {
            self.log.add(Entry {
                level: "info",
                source: "pipeline",
                code: "rules_changed",
                message: "Clips finished by an earlier version are read again, so that all clips follow the same rules. \
                          They stay in the library meanwhile, and new clips go first.",
                detail: &activity::count(again.len() as i64, "clip"),
                ..Entry::default()
            });
        }
        jobs.extend(again);
        Ok(jobs)
    }

    /// New clips, including those whose drive has come back.
    fn waiting_jobs(&self) -> Result<Vec<i64>> {
        let away = |job: &Object| {
            job["state"] == JobState::Unavailable.as_str()
                && !Path::new(job["filepath"].as_str().unwrap_or_default()).is_file()
        };
        let waiting = self.storage.list_jobs(&PENDING, None)?;
        Ok(waiting.iter().filter(|job| !away(job)).filter_map(|job| job["id"].as_i64()).collect())
    }

    fn process_queue(self: &Arc<Self>, background: bool) -> Result<Json> {
        self.process_jobs(self.jobs_to_run()?, background)
    }

    fn job_ids(&self, params: &Object) -> Result<Vec<i64>> {
        let given = params.get("jobIds").and_then(Json::as_array).filter(|jobs| !jobs.is_empty());
        let given = given.ok_or_else(|| EngineError::value("jobIds must contain at least one job"))?;
        let jobs: Option<Vec<i64>> = given.iter().map(Json::as_i64).collect();
        let jobs = pytext::unique(jobs.ok_or_else(|| EngineError::value("jobIds must contain integers"))?);
        for job in &jobs {
            if self.storage.get_job(*job)?.is_none() {
                return Err(EngineError::key(&format!("unknown job {job}")));
            }
        }
        Ok(jobs)
    }

    /// The batch, or the reason it cannot start now.
    fn claim(&self, jobs: &[i64], nothing: Json) -> Result<std::result::Result<Claim<'_>, Json>> {
        let set = |key: &str| -> Result<bool> {
            Ok(self.storage.get_setting(key)?.is_some_and(|value| pytext::truthy(&value)))
        };
        let refused = |reason: &str| Ok(Err(json!({"started": false, "reason": reason})));
        if set("gameActive")? {
            return refused("game_running");
        }
        if set("paused")? {
            return refused("paused");
        }
        if jobs.is_empty() {
            return Ok(Err(nothing));
        }
        let mut batch = lock(&self.batch);
        if batch.active {
            return refused("busy");
        }
        batch.active = true;
        self.cancel.store(false, Ordering::SeqCst);
        Ok(Ok(Claim(self)))
    }

    fn process_jobs(self: &Arc<Self>, jobs: Vec<i64>, background: bool) -> Result<Json> {
        match self.claim(&jobs, json!({"started": true, "jobs": []}))? {
            Ok(_claim) => self.run_batch(jobs, background),
            Err(refused) => Ok(refused),
        }
    }

    fn start_batch(self: &Arc<Self>, jobs: Vec<i64>) -> Result<Json> {
        match self.claim(&jobs, json!({"started": true, "jobIds": [], "count": 0}))? {
            // The thread takes the claim over.
            Ok(claim) => std::mem::forget(claim),
            Err(refused) => return Ok(refused),
        }
        let answer = json!({"started": true, "jobIds": jobs, "count": jobs.len()});
        let backend = Arc::clone(self);
        // Held until the handle is stored, so a short batch cannot end before that.
        let mut batch = lock(&self.batch);
        let started = thread::Builder::new().name("clipvault-index-batch".into()).spawn(move || {
            let claim = Claim(&backend);
            backend.emit("batchChanged", json!({"state": "starting", "count": jobs.len()}));
            let result = guarded(|| backend.run_batch(jobs, false)).unwrap_or_else(
                |error| json!({"started": true, "jobs": [], "error": {"code": error.code, "message": error.message}}),
            );
            drop(claim);
            backend.emit("batchChanged", json!({"state": "finished", "result": result}));
        });
        match started {
            Ok(thread) => batch.thread = Some(thread),
            Err(error) => {
                batch.active = false;
                return Err(error.into());
            }
        }
        Ok(answer)
    }

    fn run_batch(self: &Arc<Self>, jobs: Vec<i64>, background: bool) -> Result<Json> {
        let (mut token, stuck) = lock(&self.last_background).clone();
        if !background || stuck != jobs {
            token = logbook::stamp();
        }
        let tried = {
            let _batch = self.log.batch(&token);
            let began = Instant::now();
            let said = format!("Indexing started for {}.", activity::count(jobs.len() as i64, "clip"));
            self.note("info", "pipeline", "batch_started", &said, "", None);
            self.log_missing_tools();
            let tried =
                self.run_jobs(&jobs).inspect_err(|error| self.log_start_failure(error, "Indexing could not start"))?;
            let cancelled = self.cancel.load(Ordering::SeqCst);
            self.log_batch(&tried, cancelled, jobs.len(), began.elapsed().as_secs_f64());
            (tried, cancelled)
        };
        let (tried, cancelled) = tried;
        // Clips that keep failing are retried in the background. Count those attempts
        // together so they do not bury everything else in the log.
        let done = tried.iter().any(|job| job["state"] == JobState::Complete.as_str());
        *lock(&self.last_background) = (token, if done { vec![] } else { jobs });
        Ok(json!({"started": true, "jobs": tried, "cancelled": cancelled}))
    }

    fn run_jobs(self: &Arc<Self>, jobs: &[i64]) -> Result<Vec<Object>> {
        let providers = self.providers()?;
        let engine = IndexEngine {
            storage: &self.storage,
            media: &self.media,
            providers: &providers,
            progress: &|payload| self.emit("indexProgress", payload),
            cancel: &Stop(&self.cancel),
            log: &self.log,
            rules: &self.rules(),
        };
        let stopped = || self.cancel.load(Ordering::SeqCst);
        let (mut results, mut tried) = (vec![], HashSet::new());
        let mut waiting: VecDeque<i64> = jobs.iter().copied().collect();
        while !stopped()
            && let Some(next) = waiting.front()
        {
            if lock(&self.outdated).contains(next) {
                // Reading a library again takes long. Clips that came in meanwhile go first.
                let new = self.waiting_jobs()?;
                let new = new.into_iter().filter(|job| !tried.contains(job) && !waiting.contains(job));
                let new: Vec<i64> = new.collect();
                new.into_iter().rev().for_each(|job| waiting.push_front(job));
            }
            let Some(job) = waiting.pop_front() else { break };
            let again = lock(&self.outdated).contains(&job);
            tried.insert(job);
            results.push(engine.run_job(job)?);
            if again && !stopped() {
                lock(&self.read_again).insert(job);
            }
        }
        Ok(results)
    }

    fn log_missing_tools(&self) {
        if !(is_program(&self.media.ffmpeg) && is_program(&self.media.ffprobe)) {
            let said = "FFmpeg is not installed, so clips cannot be opened.";
            self.note("error", "media", "ffmpeg_not_installed", said, "installFFmpeg", None);
        }
        if ocr::path().is_none() {
            let said = "Tesseract is not installed, so on-screen text such as kills and maps cannot be read.";
            self.note("warning", "media", "tesseract_not_installed", said, "installTesseract", None);
        }
    }

    fn log_batch(&self, jobs: &[Object], cancelled: bool, wanted: usize, seconds: f64) {
        let count = |states: &[JobState]| {
            jobs.iter().filter(|job| states.iter().any(|state| job["state"] == state.as_str())).count()
        };
        let done = count(&[JobState::Complete]);
        let away = count(&[JobState::Unavailable]);
        let failed = count(&[JobState::FailedRetryable, JobState::FailedTerminal]);
        let ready = if done == 1 { "is ready" } else { "are ready" };
        let parts = [(done, ready), (failed, "did not finish"), (away, "could not be found")];
        let parts = parts.into_iter().filter(|(count, _)| *count > 0).enumerate().map(|(i, (count, said))| match i {
            0 => format!("{} {said}", activity::count(count as i64, "clip")),
            _ => format!("{count} {said}"),
        });
        let parts = parts.collect::<Vec<_>>().join(", ");
        // Without a time here, repeated failures stay one entry with a count.
        let timed = done > 0 && seconds >= 1.0;
        let spent = |word: &str| if timed { format!(" {word} {}", activity::length(seconds)) } else { String::new() };
        let mut message = match cancelled {
            true => format!("Indexing was stopped{}", spent("after")),
            false => format!("Indexing finished{}", spent("in")),
        };
        message += &if parts.is_empty() { ". No clip was finished.".into() } else { format!(". {parts}.") };
        if timed && jobs.len() > 1 && seconds >= jobs.len() as f64 {
            message += &format!(" That is about {} per clip.", activity::length(seconds / jobs.len() as f64));
        }
        let trouble = failed > 0 || away > 0;
        let detail = format!(
            "{} of {wanted} clips tried · {done} complete · {failed} failed · {away} unavailable · {}",
            jobs.len(),
            activity::length(seconds)
        );
        self.log.add(Entry {
            level: if trouble { "warning" } else { "info" },
            source: "pipeline",
            code: "batch_finished",
            message: &message,
            detail: &detail,
            action: if trouble { "rescan" } else { "" },
            ..Entry::default()
        });
    }

    fn cancel_batch(&self) -> Json {
        let active = lock(&self.batch).active;
        if active {
            self.cancel.store(true, Ordering::SeqCst);
        }
        json!({"cancellationRequested": active})
    }

    fn shutdown(&self) -> Json {
        self.cancel.store(true, Ordering::SeqCst);
        self.coordinator.stop();
        let end = Instant::now() + Duration::from_secs(15);
        while lock(&self.batch).active && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        // A model that is still answering would keep this waiting. Its process ends with the engine.
        if !lock(&self.batch).active {
            self.unload();
        }
        json!({"shutdown": true})
    }

    fn search(self: &Arc<Self>, params: &Object) -> Result<Json> {
        let (embedding, failed) = match self.search_model() {
            Ok(model) => (Some(model), None),
            Err(error) => (None, Some(error)),
        };
        if let Some(error) = &failed {
            self.log_search(Some(error));
        }
        let query = params.get("query").map_or_else(String::new, pytext::str);
        let limit = integer(params, "limit", 30)?.max(0) as usize;
        let (clips, warning) = search::search(&self.storage, embedding.as_deref(), &query, limit)?;
        if !warning.is_empty() {
            self.log_search(None);
        }
        let warning = failed.map_or(warning, |error| format!("Keyword search only. {}", error.message));
        Ok(json!({"clips": clips, "warning": warning}))
    }

    fn log_search(&self, error: Option<&EngineError>) {
        let missing = error.is_some_and(|error| activity::problem(error, "", None) == "models_missing");
        let why = if missing { "downloaded." } else { "working right now." };
        self.log.add(Entry {
            level: "warning",
            source: "models",
            code: "search_words_only",
            message: &format!("Search matched words only, because the search model is not {why}"),
            detail: error.map_or("", |error| error.code),
            action: if missing { "downloadModels" } else { "" },
            ..Entry::default()
        });
    }
}

fn rows(found: Vec<Object>) -> Json {
    found.into_iter().map(Json::Object).collect()
}

/// `int(value)`
fn whole(value: &Json) -> Result<i64> {
    match value {
        Json::Bool(value) => Ok(i64::from(*value)),
        Json::Number(number) => Ok(number.as_i64().unwrap_or_else(|| number.as_f64().unwrap_or_default() as i64)),
        Json::String(text) => pytext::int(text).ok_or_else(|| {
            EngineError::value(format!("invalid literal for int() with base 10: {}", pytext::repr(text)))
        }),
        _ => Err(EngineError::new(
            "TypeError",
            format!(
                "int() argument must be a string, a bytes-like object or a real number, not '{}'",
                pytext::type_name(value)
            ),
        )),
    }
}

/// `int(params[key])`
fn required(params: &Object, key: &str) -> Result<i64> {
    whole(params.get(key).ok_or_else(|| EngineError::key(key))?)
}

/// `int(params.get(key, default))`
fn integer(params: &Object, key: &str, default: i64) -> Result<i64> {
    params.get(key).map_or(Ok(default), whole)
}

fn optional(params: &Object, key: &str) -> Result<Option<i64>> {
    params.get(key).filter(|value| !value.is_null()).map(whole).transpose()
}

fn failure(error: &EngineError) -> Json {
    json!({"code": error.code, "message": error.message})
}

/// Answers one message per line until `shutdown` or the end of the input.
pub fn serve(backend: Arc<Backend>, mut input: impl BufRead, output: impl Write + Send + 'static) -> Result<()> {
    let output = Arc::new(Mutex::new(output));
    let write = move |value: &Json| {
        let mut output = lock(&output);
        // Without a reader the input ends too, and that ends the engine.
        let _ = writeln!(output, "{value}").and_then(|()| output.flush());
    };
    let events = write.clone();
    backend.on_event(Arc::new(move |event, payload| {
        events(&json!({"protocolVersion": PROTOCOL_VERSION, "event": event, "payload": payload}));
    }));
    backend.coordinator.start();
    let answer = |backend: &Arc<Backend>, request: &Object| -> (Json, bool) {
        let result = guarded(|| {
            let method = request.get("method").ok_or_else(|| EngineError::key("method"))?;
            let empty = Object::new();
            let params = match request.get("params") {
                None => &empty,
                Some(Json::Object(params)) => params,
                Some(other) => return Err(not_an_object(other)),
            };
            backend.dispatch(&pytext::str(method), params)
        });
        let id = request.get("id").cloned().unwrap_or_default();
        match result {
            Ok(result) => (json!({"protocolVersion": PROTOCOL_VERSION, "id": id, "result": result}), true),
            Err(error) => (json!({"protocolVersion": PROTOCOL_VERSION, "id": id, "error": failure(&error)}), false),
        }
    };
    let (model_requests, waiting) = mpsc::channel::<Object>();
    {
        let (backend, write) = (Arc::clone(&backend), write.clone());
        thread::spawn(move || {
            for request in waiting {
                write(&answer(&backend, &request).0);
            }
        });
    }
    let mut exports: Vec<JoinHandle<()>> = vec![];
    let mut line = vec![];
    while input.read_until(b'\n', &mut line)? > 0 {
        let request = pyjson::loads(&String::from_utf8_lossy(&line)).and_then(|request| match request {
            Json::Object(request) => Ok(request),
            other => Err(not_an_object(&other)),
        });
        line.clear();
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                write(&json!({"protocolVersion": PROTOCOL_VERSION, "id": null, "error": failure(&error)}));
                continue;
            }
        };
        let method = request.get("method").and_then(Json::as_str).unwrap_or_default().to_string();
        if SLOW_METHODS.contains(&method.as_str()) {
            let (backend, write) = (Arc::clone(&backend), write.clone());
            let work = thread::spawn(move || write(&answer(&backend, &request).0));
            if method == "exportClip" {
                exports.retain(|export| !export.is_finished());
                exports.push(work);
            }
            continue;
        }
        if MODEL_METHODS.contains(&method.as_str()) {
            // The thread lasts as long as this function.
            let _ = model_requests.send(request);
            continue;
        }
        let (response, worked) = answer(&backend, &request);
        write(&response);
        if worked && method == "shutdown" && request.get("id").is_some_and(|id| !id.is_null()) {
            break;
        }
    }
    // Quitting waits for an export, or it would leave half a file.
    for export in exports {
        let _ = export.join();
    }
    Ok(())
}

fn not_an_object(value: &Json) -> EngineError {
    EngineError::new("AttributeError", format!("'{}' object has no attribute 'get'", pytext::type_name(value)))
}

/// How long an engine waits for the one before it, which may still finish a segment.
const CLAIM_PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Makes this the only engine on the library. A second one would take the first one's
/// running clips for interrupted ones, and both would index at once.
///
/// The system lets go of the file when the engine ends, however it ends.
fn claim(folder: &Path) -> Result<Option<File>> {
    let folder = paths::resolve(&paths::expand(folder));
    std::fs::create_dir_all(&folder).map_err(|error| EngineError::file(&error, &folder))?;
    let path = folder.join("engine.lock");
    let file = File::options().create(true).truncate(false).write(true).open(&path);
    let file = file.map_err(|error| EngineError::file(&error, &path))?;
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if began.elapsed() < CLAIM_PATIENCE => thread::sleep(Duration::from_millis(100)),
            Err(TryLockError::WouldBlock) => {
                return Err(EngineError::runtime("Another copy of Clipvault is using this library. Quit it first."));
            }
            // Some network drives cannot lock files.
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
}

/// Opens a library with the real models, or with the test models where they are allowed.
pub fn open_backend(folder: &Path) -> Result<Arc<Backend>> {
    let claim = claim(folder)?;
    let storage = Storage::open(folder)?;
    let wanted = std::env::var("CLIPVAULT_FAKE_PROVIDERS").is_ok_and(|value| value == "1");
    let refused = if wanted { fake_mode::refusal(&storage, standard_folder().ok().as_deref())? } else { "" };
    let factory = (wanted && refused.is_empty()).then(|| Box::new(|| Ok(providers::fake())) as ProviderFactory);
    let backend = Backend::new(storage, factory)?;
    *lock(&backend.claim) = claim;
    let warn = |code, message, detail| {
        backend.log.add(Entry { level: "warning", source: "engine", code, message, detail, ..Entry::default() });
    };
    if !refused.is_empty() {
        let said = "Clipvault was started with test models, but this library uses the real ones.";
        warn("test_models_refused", said, refused);
        eprintln!("clipvault: CLIPVAULT_FAKE_PROVIDERS was ignored. {refused}");
    } else if wanted {
        let said = "This library uses test models, so its transcripts and descriptions are made up.";
        warn("test_models", said, "");
    }
    Ok(backend)
}

/// The engine as a program.
pub fn main() -> ExitCode {
    let run = || {
        let backend = open_backend(&default_data_dir()?)?;
        serve(backend, std::io::stdin().lock(), std::io::stdout())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("clipvault-engine: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_engine_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let first = claim(folder.path()).unwrap();
        assert!(first.is_some());
        assert!(claim(folder.path()).unwrap_err().message.contains("Another copy"));
        // The next one waits for an engine that is about to end.
        let ending = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(first);
        });
        assert!(claim(folder.path()).unwrap().is_some());
        ending.join().unwrap();
    }

    #[test]
    fn data_folder_comes_from_the_variable() {
        // SAFETY: the only test here that reads or writes the environment.
        unsafe { std::env::set_var("CLIPVAULT_DATA_DIR", "somewhere else") };
        assert_eq!(default_data_dir().unwrap(), PathBuf::from("somewhere else"));
        unsafe { std::env::set_var("CLIPVAULT_DATA_DIR", "") };
        assert!(cfg!(windows) || default_data_dir().is_err());
    }
}
