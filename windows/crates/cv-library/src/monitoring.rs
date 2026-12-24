//! `monitoring.py`: polls for clips and runs them after the game.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cv_core::{JobState, Json, Result, pytext};
use serde_json::json;

use crate::discovery::DiscoveryService;
use crate::{Clock, Emit, Storage};

struct State {
    game_active: bool,
    inactive_since: Option<f64>,
    source_unavailable: bool,
}

pub struct Coordinator {
    storage: Arc<Storage>,
    discovery: Arc<DiscoveryService>,
    process_queue: Box<dyn Fn() -> Result<Json> + Send + Sync>,
    pictures: Box<dyn Fn() -> Result<()> + Send + Sync>,
    emit: Emit,
    poll_seconds: f64,
    cooldown_seconds: f64,
    clock: Clock,
    state: Mutex<State>,
    stopped: Mutex<bool>,
    wake: Condvar,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Coordinator {
    /// Python's defaults are 5 poll seconds and 60 cooldown seconds. `pictures` makes missing pictures.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        storage: Arc<Storage>,
        discovery: Arc<DiscoveryService>,
        process_queue: Box<dyn Fn() -> Result<Json> + Send + Sync>,
        pictures: Box<dyn Fn() -> Result<()> + Send + Sync>,
        emit: Emit,
        poll_seconds: f64,
        cooldown_seconds: f64,
        clock: Clock,
    ) -> Self {
        let game_active = storage.get_setting("gameActive").ok().flatten().is_some_and(|value| pytext::truthy(&value));
        let inactive_since = (!game_active).then(|| clock());
        Self {
            storage,
            discovery,
            process_queue,
            pictures,
            emit,
            poll_seconds,
            cooldown_seconds,
            clock,
            state: Mutex::new(State { game_active, inactive_since, source_unavailable: false }),
            stopped: Mutex::new(false),
            wake: Condvar::new(),
            thread: Mutex::new(None),
        }
    }

    pub fn set_game_active(&self, active: bool) {
        let mut state = lock(&self.state);
        if active {
            state.inactive_since = None;
        } else if state.game_active || state.inactive_since.is_none() {
            state.inactive_since = Some((self.clock)());
        }
        state.game_active = active;
    }

    /// Whether a setting is there and not empty, zero or false.
    fn is_set(&self, key: &str) -> Result<bool> {
        Ok(self.storage.get_setting(key)?.is_some_and(|value| pytext::truthy(&value)))
    }

    /// One round of polling. Python lets errors out of here, and the thread reports them.
    pub fn tick(&self) -> Result<()> {
        let folder = self.storage.get_setting("clipsFolder")?.filter(pytext::truthy).map(|value| pytext::str(&value));
        if let Some(folder) = folder {
            let source: &Path = &Path::new(&folder).components().collect::<PathBuf>();
            let available = source.is_dir();
            let was_unavailable = std::mem::replace(&mut lock(&self.state).source_unavailable, !available);
            if available == was_unavailable {
                let state = if available { "is available again" } else { "is unavailable" };
                (self.emit)(
                    "sourceAvailability",
                    json!({"available": available, "path": source.to_string_lossy(),
                           "message": format!("The configured clips folder {state}.")}),
                );
            }
            if !available {
                return Ok(());
            }
            let jobs = self.discovery.scan(source, false, None)?;
            if !jobs.is_empty() {
                (self.emit)("libraryChanged", json!({"newJobIds": jobs}));
            }
        }
        let playing = lock(&self.state).game_active;
        if !playing && !self.is_set("paused")? {
            (self.pictures)()?;
        }
        let watched = self.is_set("gameBundleIDs")?;
        let queued = self.storage.list_jobs(&[JobState::Queued, JobState::FailedRetryable], None)?.len();
        let paused = self.is_set("paused")?;
        let rested = {
            let state = lock(&self.state);
            !state.game_active
                && state.inactive_since.is_some_and(|since| (self.clock)() - since >= self.cooldown_seconds)
        };
        if watched && queued > 0 && !paused && rested {
            (self.emit)("batchChanged", json!({"state": "starting", "count": queued}));
            let result = (self.process_queue)()?;
            (self.emit)("batchChanged", json!({"state": "finished", "result": result}));
            lock(&self.state).inactive_since = Some((self.clock)());
        }
        Ok(())
    }

    /// Starts the thread unless it runs.
    pub fn start(self: &Arc<Self>) {
        let mut thread = lock(&self.thread);
        if thread.as_ref().is_some_and(|thread| !thread.is_finished()) {
            return;
        }
        *lock(&self.stopped) = false;
        let monitor = Arc::clone(self);
        let started = std::thread::Builder::new().name("clipvault-monitor".into()).spawn(move || {
            while !monitor.wait(monitor.poll_seconds) {
                if let Err(error) = monitor.tick() {
                    (monitor.emit)("backendError", json!({"code": error.code, "message": error.message}));
                }
            }
        });
        *thread = started.ok();
    }

    pub fn stopping(&self) -> bool {
        *lock(&self.stopped)
    }

    /// Sleeps until the next round. True once the monitor should stop.
    fn wait(&self, seconds: f64) -> bool {
        let stopped = lock(&self.stopped);
        let result = self.wake.wait_timeout_while(stopped, Duration::from_secs_f64(seconds), |stopped| !*stopped);
        *result.unwrap_or_else(|poisoned| poisoned.into_inner()).0
    }

    /// Gives a round in progress a little longer than one poll to finish, as Python does.
    pub fn stop(&self) {
        *lock(&self.stopped) = true;
        self.wake.notify_all();
        let busy = || {
            let other = |thread: &JoinHandle<()>| thread.thread().id() != std::thread::current().id();
            lock(&self.thread).as_ref().is_some_and(|thread| !thread.is_finished() && other(thread))
        };
        let end = Instant::now() + Duration::from_secs_f64(self.poll_seconds + 1.0);
        while busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
