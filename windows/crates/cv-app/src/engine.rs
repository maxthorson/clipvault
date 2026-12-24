//! Talks to the indexing engine, a separate program, over one JSON object per
//! line: BackendClient.swift with timeouts and a restart after a crash.
//!
//! Nothing here depends on which engine answers. [`Launch::find`] is the only
//! place that knows how to start the Rust or the Python one.
//!
//! All state lives on the UI thread. Reader and writer threads only move lines
//! and wake the window, so [`Client::poll`] is called once a frame and never blocks.
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc::{Receiver, Sender, channel}};
use std::time::{Duration, Instant};

pub const PROTOCOL_VERSION: u64 = 1;

/// How long the engine may stay silent before a request is given up.
const PATIENCE: Duration = Duration::from_secs(45);
/// A cold start reads a lot from disk, more so while an antivirus looks on.
const HANDSHAKE_PATIENCE: Duration = Duration::from_secs(90);
/// These run for as long as the library, model or clip is large. The engine works
/// on most of them beside the rest. The clocks of the others stand still meanwhile,
/// because an older engine answers one request at a time.
const UNTIMED: [&str; 10] = ["getModelStatus", "scanLibrary", "scanFiles", "downloadModels", "loadModels", "unloadModels", "exportClip", "getPlayback", "searchWithStatus", "shutdown"];
/// Waits before each restart. A fourth crash within two minutes ends it.
const RESTARTS: [Duration; 3] = [Duration::from_millis(500), Duration::from_secs(2), Duration::from_secs(8)];
const CRASH_WINDOW: Duration = Duration::from_secs(120);

#[derive(Clone, PartialEq, Debug)]
pub enum Failure { NotRunning, Malformed, TimedOut, Engine { code: String, message: String } }

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::NotRunning => f.write_str("Clipvault backend is not running."),
            Self::Malformed => f.write_str("Clipvault backend returned an invalid response."),
            Self::TimedOut => f.write_str("Clipvault backend took too long to answer."),
            Self::Engine { code, message } => write!(f, "{code}: {message}"),
        }
    }
}

impl Failure {
    /// The sentence without its error class, for people.
    pub fn plain(&self) -> String {
        let Self::Engine { message, .. } = self else { return self.to_string() };
        let mut letters = message.chars();
        letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
    }
}

pub type Reply = Result<Value, Failure>;

#[derive(Debug)]
pub enum Incoming {
    /// The engine is up and speaks this protocol. Sent again after a restart.
    Ready,
    /// The engine speaks another protocol, or never introduced itself.
    Refused(String),
    Reply(u64, Reply),
    Event(String, Value),
    /// What the engine wrote to stderr.
    Diagnostic(String),
    Stopped { code: i32, restarting: bool },
}

/// How to start an engine.
#[derive(Clone, Debug)]
pub struct Launch { pub program: PathBuf, pub args: Vec<String>, pub env: Vec<(String, String)> }

impl Launch {
    /// The engine beside the app, or one named in the environment.
    pub fn find() -> Result<Self, String> {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let plain = |program| Self { program, args: vec![], env: vec![] };
        if let Some(program) = var("CLIPVAULT_ENGINE") { return Ok(plain(program)) }
        let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(format!("clipvault-engine{}", std::env::consts::EXE_SUFFIX))));
        if let Some(program) = beside.filter(|p| p.is_file()) { return Ok(plain(program)) }
        // The Python engine, for development.
        let repository = var("CLIPVAULT_REPO").or_else(|| std::env::current_dir().ok()).unwrap_or_default();
        let bundled = repository.join(".venv").join(if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" });
        let python = var("CLIPVAULT_ENGINE_PYTHON").or(Some(bundled).filter(|p| p.is_file()));
        python.map(|program| Self::python(program, &repository))
            .ok_or_else(|| "Clipvault's engine is missing. Install Clipvault again.".into())
    }

    pub fn python(program: PathBuf, repository: &Path) -> Self {
        let source = repository.join("src").to_string_lossy().into_owned();
        // Windows would otherwise read and write JSON in its old code page.
        let env = [("PYTHONPATH", source.as_str()), ("PYTHONDONTWRITEBYTECODE", "1"), ("PYTHONUTF8", "1")];
        Self { program, args: vec!["-m".into(), "clipvault".into()], env: env.map(|(k, v)| (k.into(), v.into())).into() }
    }

    /// Without a data folder the engine opens the owner's real library. A
    /// development build, and anything Cargo runs, must name another one.
    fn allowed(&self) -> Result<(), String> {
        let named = |k: &str| self.env.iter().any(|(n, v)| n == k && !v.is_empty()) || std::env::var_os(k).is_some_and(|v| !v.is_empty());
        let development = cfg!(debug_assertions) || cfg!(test) || std::env::var_os("CARGO_MANIFEST_DIR").is_some();
        if development && !named("CLIPVAULT_DATA_DIR") {
            return Err("Set CLIPVAULT_DATA_DIR before starting an engine from a development build.".into());
        }
        Ok(())
    }
}

enum Raw { Line(Value), Diagnostic(String), Closed }

struct Running { child: Child, lines: Option<Sender<String>>, run: u64, ready: bool }

struct Waiting { sent: Instant, limit: Option<Duration> }

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Client {
    launch: Launch,
    running: Option<Running>,
    /// Counts starts, so late lines from a dead engine are ignored.
    run: u64,
    post: Sender<(u64, Raw)>,
    mail: Receiver<(u64, Raw)>,
    next_id: u64,
    waiting: HashMap<u64, Waiting>,
    handshake: u64,
    unsent: Vec<u64>,
    heard: Instant,
    crashes: Vec<Instant>,
    restart_at: Option<Instant>,
    closing: bool,
    wake: Wake,
}

impl Client {
    pub fn start(launch: Launch, wake: Wake) -> Result<Self, String> {
        let (post, mail) = channel();
        let mut client = Self {
            launch, running: None, run: 0, post, mail, next_id: 1, waiting: HashMap::new(), handshake: 0, unsent: vec![],
            heard: Instant::now(), crashes: vec![], restart_at: None, closing: false, wake,
        };
        client.spawn()?;
        Ok(client)
    }

    pub fn is_running(&self) -> bool { self.running.is_some() }

    fn spawn(&mut self) -> Result<(), String> {
        self.launch.allowed()?;
        let mut command = Command::new(&self.launch.program);
        command.args(&self.launch.args).envs(self.launch.env.iter().cloned())
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command.spawn().map_err(|e| format!("Could not start the engine: {e}"))?;
        self.run += 1;
        let run = self.run;
        let (mut input, output, errors) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
        // Writing has its own thread: a busy engine stops reading its input,
        // and a full pipe must not freeze the window. Dropping the sender
        // closes the pipe, which also ends the engine.
        let (lines, work) = channel::<String>();
        std::thread::spawn(move || for line in work {
            if input.write_all(line.as_bytes()).and_then(|_| input.flush()).is_err() { return }
        });
        let (post, wake) = (self.post.clone(), self.wake.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
                let Ok(value) = serde_json::from_slice::<Value>(&line) else { continue };
                if post.send((run, Raw::Line(value))).is_err() { return }
                wake();
            }
            let _ = post.send((run, Raw::Closed));
            wake();
        });
        let post = self.post.clone();
        std::thread::spawn(move || for line in BufReader::new(errors).split(b'\n').map_while(Result::ok) {
            let _ = post.send((run, Raw::Diagnostic(String::from_utf8_lossy(&line).into_owned() + "\n")));
        });
        self.heard = Instant::now();
        self.running = Some(Running { child, lines: Some(lines), run, ready: false });
        self.handshake = self.send("handshake", json!({"protocolVersion": PROTOCOL_VERSION}));
        Ok(())
    }

    /// Sends a request. The answer comes from [`poll`](Self::poll) with the same
    /// id, always, even if the engine is not running.
    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let limit = match method { "handshake" => Some(HANDSHAKE_PATIENCE), m if UNTIMED.contains(&m) => None, _ => Some(PATIENCE) };
        self.waiting.insert(id, Waiting { sent: Instant::now(), limit });
        let line = json!({"protocolVersion": PROTOCOL_VERSION, "id": id, "method": method, "params": params}).to_string() + "\n";
        let sent = self.running.as_ref().and_then(|r| r.lines.as_ref()).is_some_and(|l| l.send(line).is_ok());
        if !sent { self.unsent.push(id); (self.wake)() }
        id
    }

    /// Everything that happened since the last call, in order.
    pub fn poll(&mut self) -> Vec<Incoming> {
        let mut out = vec![];
        for id in std::mem::take(&mut self.unsent) {
            if self.waiting.remove(&id).is_some() { out.push(Incoming::Reply(id, Err(Failure::NotRunning))) }
        }
        while let Ok((run, raw)) = self.mail.try_recv() {
            // The last words of a crashed engine can arrive after its end. They
            // are the ones that explain it.
            if let Raw::Diagnostic(text) = raw { out.push(Incoming::Diagnostic(text)); continue }
            if self.running.as_ref().is_none_or(|r| r.run != run) { continue }
            match raw {
                Raw::Line(value) => { self.heard = Instant::now(); self.route(value, &mut out) }
                Raw::Diagnostic(_) => {}
                Raw::Closed => self.stopped(&mut out),
            }
        }
        self.expire(&mut out);
        if self.restart_at.is_some_and(|at| Instant::now() >= at) {
            self.restart_at = None;
            if let Err(error) = self.spawn() { out.push(Incoming::Refused(error)) }
        }
        out
    }

    fn route(&mut self, mut value: Value, out: &mut Vec<Incoming>) {
        if let Some(event) = value["event"].as_str().map(str::to_owned) {
            return out.push(Incoming::Event(event, value["payload"].take()));
        }
        let Some(id) = value["id"].as_u64().filter(|id| self.waiting.remove(id).is_some()) else { return };
        let reply = if value["error"].is_object() {
            let say = |key: &str, other: &str| value["error"][key].as_str().unwrap_or(other).to_owned();
            Err(Failure::Engine { code: say("code", "BackendError"), message: say("message", "Unknown backend error") })
        } else if value.get("result").is_some() { Ok(value["result"].take()) } else { Err(Failure::Malformed) };
        if id != self.handshake { return out.push(Incoming::Reply(id, reply)) }
        match reply {
            Ok(hello) if hello["protocolVersion"].as_u64().is_none_or(|v| v == PROTOCOL_VERSION) => {
                if let Some(r) = &mut self.running { r.ready = true }
                out.push(Incoming::Ready);
            }
            Ok(_) => out.push(Incoming::Refused("This engine is for another version of Clipvault. Install Clipvault again.".into())),
            Err(failure) => out.push(Incoming::Refused(failure.plain())),
        }
    }

    fn expire(&mut self, out: &mut Vec<Incoming>) {
        if self.waiting.values().any(|w| w.limit.is_none()) { return self.heard = Instant::now() }
        let heard = self.heard;
        let late: Vec<u64> = self.waiting.iter().filter(|(_, w)| w.limit.is_some_and(|l| w.sent.max(heard).elapsed() > l)).map(|(id, _)| *id).collect();
        for id in late {
            self.waiting.remove(&id);
            // An engine that never introduced itself is stuck. Start over.
            if id == self.handshake { self.stopped(out); return }
            out.push(Incoming::Reply(id, Err(Failure::TimedOut)));
        }
    }

    /// The engine's output closed. Every open request fails, and unless the
    /// app is closing the engine starts again.
    fn stopped(&mut self, out: &mut Vec<Incoming>) {
        let Some(mut running) = self.running.take() else { return };
        running.lines = None;
        let code = finish(&mut running.child, Duration::from_millis(300));
        let mut ids: Vec<u64> = self.waiting.drain().map(|w| w.0).filter(|id| *id != self.handshake).collect();
        ids.sort();
        if self.closing { return }
        self.crashes.retain(|at| at.elapsed() < CRASH_WINDOW);
        let restarting = self.crashes.len() < RESTARTS.len();
        self.restart_at = restarting.then(|| Instant::now() + RESTARTS[self.crashes.len()]);
        self.crashes.push(Instant::now());
        out.push(Incoming::Stopped { code, restarting });
        out.extend(ids.into_iter().map(|id| Incoming::Reply(id, Err(Failure::NotRunning))));
    }

    /// Starts an engine that was given up on.
    pub fn revive(&mut self) {
        if self.running.is_none() && self.restart_at.is_none() && !self.closing {
            self.crashes.clear();
            self.restart_at = Some(Instant::now());
            (self.wake)();
        }
    }

    /// How long the window may sleep without missing a restart or a timeout.
    pub fn next_check(&self) -> Option<Duration> {
        if let Some(at) = self.restart_at { return Some(at.saturating_duration_since(Instant::now())) }
        (!self.waiting.is_empty()).then_some(Duration::from_secs(5))
    }

    /// Asks the engine to stop, waits for it to finish the segment it is on,
    /// and ends it only if it does not. Blocks, so call it once the window is gone.
    pub fn shut_down(&mut self, patience: Duration) {
        self.closing = true;
        self.restart_at = None;
        if self.running.is_none() { return }
        self.send("shutdown", json!({}));
        if let Some(mut running) = self.running.take() {
            running.lines = None; // closes stdin after the request is written
            finish(&mut running.child, patience);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) { if self.running.is_some() { self.shut_down(Duration::from_secs(2)) } }
}

/// Waits for a process that should be ending, then ends it. Returns its code.
fn finish(child: &mut Child, patience: Duration) -> i32 {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code().unwrap_or(-1),
            Ok(None) if start.elapsed() < patience => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                return child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A stand-in engine: a shell script that reads and prints lines.
    fn engine(script: &str) -> Client {
        let launch = Launch { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], env: vec![("CLIPVAULT_DATA_DIR".into(), "/nonexistent".into())] };
        Client::start(launch, Arc::new(|| {})).unwrap()
    }
    fn until(client: &mut Client, done: impl Fn(&Incoming) -> bool) -> Vec<Incoming> {
        let start = Instant::now();
        let mut all = vec![];
        while start.elapsed() < Duration::from_secs(10) {
            all.extend(client.poll());
            if all.iter().any(&done) { return all }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing arrived: {all:?}")
    }
    const HELLO: &str = r#"read x; echo '{"id":1,"result":{"protocolVersion":1}}';"#;

    #[test]
    fn never_starts_without_a_data_folder() {
        if std::env::var_os("CLIPVAULT_DATA_DIR").is_some() { return }
        let launch = Launch { program: "/bin/sh".into(), args: vec![], env: vec![] };
        let error = Client::start(launch, Arc::new(|| {})).err().unwrap();
        assert!(error.contains("CLIPVAULT_DATA_DIR"), "{error}");
    }

    #[test]
    fn answers_events_and_noise_are_told_apart() {
        let mut c = engine(&format!(r#"{HELLO} read x; echo 'not json'; echo '{{"event":"logAdded","payload":{{"id":4}}}}'; echo '{{"id":2,"error":{{"code":"ValueError","message":"folder exists"}}}}'; read x"#));
        let id = c.send("createFolder", json!({"name": "Räume"}));
        let all = until(&mut c, |m| matches!(m, Incoming::Reply(..)));
        assert!(matches!(all[0], Incoming::Ready));
        assert!(matches!(&all[1], Incoming::Event(name, p) if name == "logAdded" && p["id"] == 4));
        let Incoming::Reply(got, Err(failure)) = &all[2] else { panic!() };
        assert_eq!((*got, failure.plain().as_str(), failure.to_string().as_str()), (id, "Folder exists", "ValueError: folder exists"));
    }

    #[test]
    fn a_crash_fails_open_requests_and_starts_again() {
        let mut c = engine(&format!("{HELLO} read x; echo oops >&2; exit 3"));
        until(&mut c, |m| matches!(m, Incoming::Ready));
        let id = c.send("listClips", json!({}));
        let all = until(&mut c, |m| matches!(m, Incoming::Reply(..)));
        assert!(all.iter().any(|m| matches!(m, Incoming::Stopped { code: 3, restarting: true })));
        assert!(all.iter().any(|m| matches!(m, Incoming::Reply(i, Err(Failure::NotRunning)) if *i == id)));
        assert!(!c.is_running());
        let start = Instant::now();
        while !c.is_running() && start.elapsed() < Duration::from_secs(5) {
            c.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.is_running() && c.run == 2);
    }

    #[test]
    fn gives_up_after_repeated_crashes_and_can_be_revived() {
        let mut c = engine("exit 1");
        c.crashes = vec![Instant::now(); 3];
        until(&mut c, |m| matches!(m, Incoming::Stopped { restarting: false, .. }));
        let id = c.send("listClips", json!({}));
        assert!(matches!(c.poll()[0], Incoming::Reply(i, Err(Failure::NotRunning)) if i == id));
        c.revive();
        assert_eq!(c.next_check(), Some(Duration::ZERO));
    }

    #[test]
    fn silence_times_out_but_not_behind_a_scan() {
        let mut c = engine(&format!("{HELLO} sleep 30"));
        until(&mut c, |m| matches!(m, Incoming::Ready));
        let scan = c.send("scanLibrary", json!({}));
        let id = c.send("listClips", json!({}));
        let long_ago = Instant::now() - Duration::from_secs(60);
        for w in c.waiting.values_mut() { w.sent = long_ago }
        c.heard = long_ago;
        assert!(c.poll().is_empty());
        c.waiting.remove(&scan);
        c.heard = long_ago;
        assert!(matches!(c.poll()[..], [Incoming::Reply(i, Err(Failure::TimedOut))] if i == id));
    }

    #[test]
    fn shuts_down_cleanly_and_ends_a_stuck_engine() {
        let mut good = engine(&format!("{HELLO} read x; exit 0"));
        until(&mut good, |m| matches!(m, Incoming::Ready));
        let start = Instant::now();
        good.shut_down(Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_secs(2) && good.poll().is_empty());
        let mut stuck = engine("exec sleep 30");
        let start = Instant::now();
        stuck.shut_down(Duration::from_millis(200));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
