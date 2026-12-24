//! The vision model, in a llama.cpp process of its own. A driver reset then costs one
//! answer instead of the engine, and ending the process frees the card before a game.

use std::hash::{BuildHasher, RandomState};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use cv_core::{ClipEvidence, EngineError, EventHook, Json, Object, ProviderIdentity, Result, VisionProvider};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{Reports, parse_evidence};
use crate::downloads::VisionFiles;
use crate::models::ModelPlan;
use crate::process;

const MAX_TOKENS: u64 = 320;
/// The llama.cpp build in `native/PROGRAMS.md`. Another build can answer differently.
const BUILD: &str = "b13368";
/// The prompt asks for at most six phrases. A second attempt holds the model to it.
const MOST_PHRASES: u64 = 6;

pub struct LlamaVision {
    program: PathBuf,
    plan: ModelPlan,
    files: VisionFiles,
    server: Mutex<Option<Server>>,
    reports: Reports,
}

/// What the model wrote, and why it stopped.
pub struct Answer {
    pub text: String,
    pub finish: Json,
    pub tokens: Json,
}

/// Asks for evidence. An answer that is not JSON goes back once, without the pictures, to be
/// repaired. `report` hears about answers that were not clean.
pub fn evidence(
    images: &[PathBuf],
    prompt: &str,
    mut ask: impl FnMut(&[PathBuf], &str) -> Result<Answer>,
    report: impl FnOnce(&str, [(&'static str, Json); 4]),
) -> Result<ClipEvidence> {
    let mut answer = ask(images, prompt)?;
    let mut found = parse_evidence(&answer.text);
    let mut attempts = 1;
    if found.is_err() {
        let repair = format!(
            "Repair the following malformed response into exactly one JSON object. \
             Preserve only information already present. Do not add prose or a Markdown \
             fence.\nMalformed response:\n{}",
            answer.text
        );
        answer = ask(&[], &repair)?;
        found = parse_evidence(&answer.text);
        attempts = 2;
    }
    let cut = answer.finish == "length" || answer.tokens.as_u64().is_some_and(|tokens| tokens >= MAX_TOKENS);
    let kind = match &found {
        Err(_) => "ignored",
        Ok(_) if cut => "truncated",
        Ok(_) if attempts > 1 => "repaired",
        Ok(_) => "",
    };
    if !kind.is_empty() {
        let characters = answer.text.chars().count().into();
        report(
            kind,
            [
                ("attempts", attempts.into()),
                ("tokens", answer.tokens),
                ("characters", characters),
                ("finish", answer.finish),
            ],
        );
    }
    // One part that cannot be read must not discard the rest of the clip.
    let unread = || ClipEvidence { raw: format!("[unparsed-model-output]\n{}", answer.text), ..Default::default() };
    Ok(found.unwrap_or_else(|_| unread()))
}

/// Some screens make the model count on, as in "166", "165", "164", until its answer is cut off. All that
/// follows in the answer is then lost. It is asked once more with short lists, which it cannot leave.
/// `ask` is told whether to keep the lists short.
fn whole_answer(images: &[PathBuf], mut ask: impl FnMut(bool) -> Result<Answer>) -> Result<Answer> {
    let first = ask(false)?;
    if images.is_empty() || first.finish != "length" {
        return Ok(first);
    }
    let whole = |answer: &Answer| answer.finish == "stop" && parse_evidence(&answer.text).is_ok();
    Ok(ask(true).ok().filter(whole).unwrap_or(first))
}

impl LlamaVision {
    pub fn new(program: &Path, plan: &ModelPlan, files: VisionFiles) -> Self {
        let (program, plan) = (program.into(), plan.clone());
        Self { program, plan, files, server: Mutex::default(), reports: Reports::default() }
    }

    /// Starts the model if it is not running, asks, and starts it once more if it died.
    fn ask(&self, images: &[PathBuf], prompt: &str, short_lists: bool) -> Result<Answer> {
        let body = question(images, prompt, short_lists)?;
        let mut server = self.server.lock().unwrap();
        for _ in 0..2 {
            if server.is_none() {
                *server = Some(self.start()?);
            }
            match server.as_mut().expect("just started").ask(&body) {
                Ok(answer) => return Ok(answer),
                Err(error) if server.as_mut().is_some_and(Server::is_running) => return Err(error),
                Err(_) => *server = None,
            }
        }
        Err(EngineError::runtime(
            "The graphics driver stopped the video model twice. Update the graphics driver, restart the PC and try again.",
        ))
    }

    fn start(&self) -> Result<Server> {
        let began = Instant::now();
        let server = Server::start(&self.program, &self.plan, &self.files)?;
        self.report("loaded", [("seconds", json!(began.elapsed().as_secs_f64())), ("memory", Json::Null)]);
        Ok(server)
    }

    fn report<const N: usize>(&self, kind: &str, facts: [(&str, Json); N]) {
        let model = ("model".to_string(), Json::from(self.files.repository));
        let facts = facts.into_iter().map(|(key, value)| (key.to_string(), value));
        self.reports.send(kind, std::iter::once(model).chain(facts).collect());
    }
}

impl VisionProvider for LlamaVision {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity {
            model_revision: format!("generation-v2-text-repair-short-lists-max-{MAX_TOKENS}+{BUILD}"),
            quantization: self.files.quantization.into(),
            ..ProviderIdentity::new("llama.cpp", self.files.repository)
        }
    }

    fn analyze(&self, images: &[PathBuf], prompt: &str) -> Result<ClipEvidence> {
        let ask = |images: &[PathBuf], prompt: &str| whole_answer(images, |short| self.ask(images, prompt, short));
        evidence(images, prompt, ask, |kind, facts| self.report(kind, facts))
    }

    fn set_event_hook(&self, hook: EventHook) {
        self.reports.set(hook);
    }

    fn load(&self) -> Result<()> {
        let mut server = self.server.lock().unwrap();
        if !server.as_mut().is_some_and(Server::is_running) {
            *server = None;
            *server = Some(self.start()?);
        }
        Ok(())
    }

    fn unload(&self) {
        if self.server.lock().unwrap().take().is_some() {
            self.report("unloaded", []);
        }
    }

    fn is_loaded(&self) -> bool {
        // An answer in progress holds the lock, and then the model is there.
        self.server.try_lock().map_or(true, |mut server| server.as_mut().is_some_and(Server::is_running))
    }
}

fn question(images: &[PathBuf], prompt: &str, short_lists: bool) -> Result<Json> {
    let mut content = vec![];
    for image in images {
        let bytes = std::fs::read(image).map_err(|error| EngineError::file(&error, image))?;
        content.push(json!({
            "type": "image_url",
            "image_url": {"url": format!("data:image/jpeg;base64,{}", base64(&bytes))},
        }));
    }
    content.push(json!({"type": "text", "text": prompt}));
    let mut body = json!({
        "messages": [{"role": "user", "content": content}],
        "temperature": 0,
        "max_tokens": MAX_TOKENS,
        // A reused prompt can change the answer.
        "cache_prompt": false,
    });
    if short_lists {
        let schema = json!({"name": "evidence", "strict": true, "schema": short_lists_schema()});
        body["response_format"] = json!({"type": "json_schema", "json_schema": schema});
    }
    Ok(body)
}

/// The object that the prompt describes, in the same order.
fn short_lists_schema() -> Json {
    let text = json!({"type": "string"});
    let list = json!({"type": "array", "items": text, "maxItems": MOST_PHRASES});
    let fields = json!({
        "game": text, "onscreen_text": list, "locations": list, "notable": list,
        "scene": text, "action": text, "characters": list, "tags": list,
    });
    let names: Vec<&String> = fields.as_object().expect("an object").keys().collect();
    json!({"type": "object", "properties": fields, "required": names, "additionalProperties": false})
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let all = group.iter().fold(0u32, |all, byte| all << 8 | u32::from(*byte)) << (8 * (3 - group.len()));
        for i in 0..4 {
            let letter = LETTERS[(all >> (18 - 6 * i) & 63) as usize] as char;
            text.push(if i <= group.len() { letter } else { '=' });
        }
    }
    text
}

/// A running `llama-server`, reachable only from this PC and only with its key.
struct Server {
    child: Child,
    address: String,
    key: String,
    agent: ureq::Agent,
    #[cfg(windows)]
    _job: Option<job::Job>,
}

impl Server {
    fn start(program: &Path, plan: &ModelPlan, files: &VisionFiles) -> Result<Self> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let key = secret();
        let mut command = process::quiet(program);
        // Both files are named from their own folder. Its full path can hold letters that
        // the program would read in Windows' old code page.
        command.current_dir(&files.folder).env("LLAMA_API_KEY", &key);
        command.args(["-m", files.model, "--mmproj", files.projector]);
        command.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
        command.args(["--offline", "-c", &plan.context.to_string(), "-np", "1", "-cram", "0"]);
        command.args(["-fit", "on", "-fitt", "1024", "--reasoning", "off", "--no-slots", "--log-disable"]);
        if plan.projector_on_cpu {
            command.arg("--no-mmproj-offload");
        }
        command.stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000 | 0x4000);
        let child = command.spawn().map_err(|error| EngineError::file(&error, program))?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(900)))
            .build()
            .new_agent();
        let mut server = Self {
            #[cfg(windows)]
            _job: job::Job::holding(&child),
            child,
            address: format!("http://127.0.0.1:{port}"),
            key,
            agent,
        };
        server.wait()?;
        Ok(server)
    }

    /// Reading several gigabytes from a slow disk can take minutes.
    fn wait(&mut self) -> Result<()> {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(600) {
            if !self.is_running() {
                let code = self.child.wait().ok().and_then(|status| status.code());
                let detail = code.map_or(String::new(), |code| format!("llama-server ended with exit code {code}"));
                let said = "The video model could not start. There may not be enough free memory, or the graphics driver may need an update.";
                return Err(EngineError::runtime(said).with_detail(detail));
            }
            let health = self.agent.get(format!("{}/health", self.address));
            let health = health.config().timeout_global(Some(Duration::from_secs(5))).build().call();
            if health.is_ok_and(|answer| answer.status() == 200) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(200));
        }
        Err(EngineError::runtime("The video model did not finish loading within 10 minutes."))
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn ask(&mut self, body: &Json) -> Result<Answer> {
        let failed = |error: ureq::Error| EngineError::runtime(format!("The video model did not answer: {error}"));
        let request = self.agent.post(format!("{}/v1/chat/completions", self.address));
        let request = request.header("Authorization", format!("Bearer {}", self.key));
        let mut answer = request.content_type("application/json").send(body.to_string()).map_err(failed)?;
        let status = answer.status();
        let text = answer.body_mut().read_to_string().map_err(failed)?;
        if status != 200 {
            let said = format!("The video model answered with error {}.", status.as_u16());
            return Err(EngineError::runtime(said).with_detail(text));
        }
        let mut found: Object = serde_json::from_str(&text)
            .map_err(|error| EngineError::runtime(format!("The video model's answer could not be read: {error}")))?;
        let choice = found.get_mut("choices").and_then(|choices| choices.get_mut(0)).map(Json::take);
        let choice = choice.unwrap_or_default();
        Ok(Answer {
            text: choice["message"]["content"].as_str().unwrap_or_default().into(),
            finish: choice["finish_reason"].clone(),
            tokens: found.get("usage").map_or(Json::Null, |usage| usage["completion_tokens"].clone()),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 256 bits from the system's random numbers, which seed every new `RandomState`.
fn secret() -> String {
    let mut hash = Sha256::new();
    for i in 0..8u8 {
        hash.update(RandomState::new().hash_one(i).to_le_bytes());
    }
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Ends the model with the engine, however the engine ends.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    pub struct Job(HANDLE);

    // SAFETY: a job handle may be used and closed from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn holding(child: &Child) -> Option<Self> {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `limits` outlives the call, and its size is passed with it.
            unsafe {
                let job = Self(CreateJobObjectW(None, None).ok()?);
                let size = size_of_val(&limits) as u32;
                let limits = std::ptr::from_ref(&limits).cast();
                SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, limits, size).ok()?;
                AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
                Some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and is closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_written_as_base64() {
        for (bytes, text) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        assert_eq!(base64(&[0xff, 0xef, 0xbe]), "/+++");
    }

    fn said(text: &str, finish: &str) -> Answer {
        Answer { text: text.into(), finish: finish.into(), tokens: Json::Null }
    }

    #[test]
    fn a_cut_off_answer_is_asked_for_again_with_short_lists() {
        const CUT: &str = r#"{"game":"Racer","onscreen_text":["166","165","164","#;
        const WHOLE: &str = r#"{"game":"Racer","onscreen_text":["166"],"scene":"track"}"#;
        let pictures = [PathBuf::from("frame.jpg")];
        // The pictures, both answers, how often it asks, and the answer it keeps.
        for (pictures, first, second, times, kept) in [
            (&pictures[..], (WHOLE, "stop"), None, 1, WHOLE),
            (&pictures[..], (CUT, "length"), Some((WHOLE, "stop")), 2, WHOLE),
            (&pictures[..], (CUT, "length"), Some((WHOLE, "length")), 2, CUT),
            (&pictures[..], (CUT, "length"), Some(("no", "stop")), 2, CUT),
            (&pictures[..], (CUT, "length"), None, 2, CUT),
            // A repair has no pictures to look at again.
            (&[], (CUT, "length"), None, 1, CUT),
        ] {
            let mut asked = vec![];
            let answer = whole_answer(pictures, |short| {
                asked.push(short);
                let answer = if short { second } else { Some(first) };
                answer.map(|(text, finish)| said(text, finish)).ok_or_else(|| EngineError::runtime("stopped"))
            });
            assert_eq!(answer.unwrap().text, kept);
            assert_eq!(asked, [false, true][..times]);
        }
    }

    #[test]
    fn only_the_second_attempt_limits_the_lists() {
        assert!(question(&[], "Describe it.", false).unwrap().get("response_format").is_none());
        let limited = question(&[], "Describe it.", true).unwrap();
        let schema = &limited["response_format"]["json_schema"]["schema"];
        assert_eq!(schema["properties"]["onscreen_text"]["maxItems"], MOST_PHRASES);
        // The order matters: the model writes the fields as they are listed.
        let names = ["game", "onscreen_text", "locations", "notable", "scene", "action", "characters", "tags"];
        assert_eq!(schema["required"], json!(names));
        assert!(schema["properties"].as_object().unwrap().keys().eq(names));
    }

    #[test]
    fn keys_differ() {
        assert_eq!(secret().len(), 64);
        assert_ne!(secret(), secret());
    }
}
