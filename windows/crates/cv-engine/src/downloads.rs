//! `model_downloads.py`, for the files the Windows engine uses.
//!
//! Every file is pinned by its size and SHA-256, so a changed or damaged one is never loaded.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cv_core::{EngineError, Json, Result, pytext};
use serde_json::json;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::models::VisionModel;

/// Proof that the person agreed to this download. Only the server makes one,
/// from a `downloadModels` message.
pub struct Consent(pub(crate) ());

#[derive(Clone, Copy, Debug)]
pub struct ModelFile {
    pub name: &'static str,
    pub bytes: u64,
    /// SHA-256. For a small file the site only tells Git's own hash of it, a SHA-1 of 40 letters.
    pub hash: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct ModelSpec {
    pub key: &'static str,
    pub display_name: &'static str,
    pub repository: &'static str,
    pub commit: &'static str,
    pub quantization: &'static str,
    /// For the vision model, the language part and then the part that reads pictures.
    pub files: &'static [ModelFile],
}

const QWEN25: ModelSpec = ModelSpec {
    key: "vision",
    display_name: "Qwen2.5-VL 7B 4-bit",
    repository: "ggml-org/Qwen2.5-VL-7B-Instruct-GGUF",
    commit: "508edd0afaa66bb9e9f40587acc2184f02daf1f6",
    quantization: "Q4_K_M",
    files: &[
        ModelFile {
            name: "Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf",
            bytes: 4_683_072_032,
            hash: "9258bf05b12686d097ff3b6b18d968ab393649780aa2b3cd67fec43d50554392",
        },
        ModelFile {
            name: "mmproj-Qwen2.5-VL-7B-Instruct-Q8_0.gguf",
            bytes: 853_119_712,
            hash: "2ddb555391bae966e412deab9e07b58afa18bcc06930ba0f1c78a3695ab9e506",
        },
    ],
};

const QWEN35: ModelSpec = ModelSpec {
    key: "vision",
    display_name: "Qwen3.5 9B 4-bit",
    repository: "unsloth/Qwen3.5-9B-GGUF",
    commit: "3885219b6810b007914f3a7950a8d1b469d598a5",
    quantization: "Q4_K_M",
    files: &[
        ModelFile {
            name: "Qwen3.5-9B-Q4_K_M.gguf",
            bytes: 5_680_522_464,
            hash: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
        },
        // F16, because older cards cannot use BF16.
        ModelFile {
            name: "mmproj-F16.gguf",
            bytes: 918_166_080,
            hash: "f70dc3509053962b0d0d3ee8a7eacebf5d60aa560cad78254ae8698516ae029f",
        },
    ],
};

const WHISPER: ModelSpec = ModelSpec {
    key: "transcription",
    display_name: "Whisper large-v3-turbo",
    repository: "ggerganov/whisper.cpp",
    commit: "5359861c739e955e79d9a303bcbc70fb988958b1",
    quantization: "",
    files: &[ModelFile {
        name: "ggml-large-v3-turbo.bin",
        bytes: 1_624_555_275,
        hash: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
    }],
};

const BGE: ModelSpec = ModelSpec {
    key: "embedding",
    display_name: "BGE Small English v1.5",
    repository: "BAAI/bge-small-en-v1.5",
    commit: "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a",
    quantization: "",
    files: &[
        ModelFile { name: "config.json", bytes: 743, hash: "3992bf890728a92476c700e6e657fd696eb94160" },
        ModelFile { name: "tokenizer.json", bytes: 711_396, hash: "688882a79f44442ddc1f60d70334a7ff5df0fb47" },
        ModelFile {
            name: "model.safetensors",
            bytes: 133_466_304,
            hash: "3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad",
        },
    ],
};

/// The model id a clip or a log entry can mention, and the name shown for it.
pub fn model_names() -> Vec<(&'static str, &'static str)> {
    let mut names = vec![
        ("mlx-community/Qwen2.5-VL-7B-Instruct-4bit", "Qwen2.5-VL 7B 4-bit"),
        ("lmstudio-community/Qwen3.5-9B-MLX-4bit", "Qwen3.5 9B 4-bit"),
        ("mlx-community/whisper-large-v3-turbo", WHISPER.display_name),
        ("ggerganov/whisper.cpp:large-v3-turbo", WHISPER.display_name),
        ("bge-small", BGE.display_name),
    ];
    names.extend([QWEN25, QWEN35, WHISPER, BGE].map(|spec| (spec.repository, spec.display_name)));
    names
}

/// The name shown for a model id, or the id itself.
pub fn model_name(id: &str) -> &str {
    model_names().into_iter().find(|(known, _)| *known == id).map_or(id, |(_, name)| name)
}

/// A finished vision model, for `LlamaVision`.
#[derive(Clone, Debug)]
pub struct VisionFiles {
    pub folder: PathBuf,
    pub repository: &'static str,
    pub quantization: &'static str,
    pub model: &'static str,
    pub projector: &'static str,
}

/// Failures are `ModelDownloadError`, `OfflineModelError` or `InsufficientDiskSpace`.
pub struct Downloads {
    pub folder: PathBuf,
    specs: Mutex<Vec<ModelSpec>>,
    /// Only tests change these.
    site: String,
    pause: Duration,
}

impl Downloads {
    pub fn new(folder: &Path) -> Self {
        let specs = Mutex::new(vec![QWEN35, WHISPER, BGE]);
        Self { folder: folder.into(), specs, site: "https://huggingface.co".into(), pause: Duration::from_secs(1) }
    }

    /// Follows the setting `visionModel`.
    pub fn choose(&self, model: VisionModel) {
        let vision = match model {
            VisionModel::Qwen25Vl7b => QWEN25,
            VisionModel::Qwen35_9b => QWEN35,
        };
        self.specs.lock().unwrap_or_else(PoisonError::into_inner)[0] = vision;
    }

    fn specs(&self) -> Vec<ModelSpec> {
        self.specs.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The models that decide what a clip turns into: video, then speech.
    pub fn deciding(&self) -> Vec<&'static str> {
        let decides = |spec: &&ModelSpec| spec.key != "embedding";
        self.specs().iter().filter(decides).map(|spec| spec.repository).collect()
    }

    fn spec(&self, key: &str) -> Result<ModelSpec> {
        let found = self.specs().into_iter().find(|spec| spec.key == key);
        found.ok_or_else(|| EngineError::value(format!("unknown model key: {key}")))
    }

    fn selected(&self, keys: Option<&[String]>) -> Result<Vec<ModelSpec>> {
        let Some(keys) = keys else { return Ok(self.specs()) };
        pytext::unique(keys).into_iter().map(|key| self.spec(key)).collect()
    }

    fn place(&self, spec: &ModelSpec) -> PathBuf {
        spec.repository.split('/').fold(self.folder.join("files"), |at, part| at.join(part)).join(spec.commit)
    }

    /// The bytes still to fetch.
    fn missing(&self, spec: &ModelSpec) -> u64 {
        let folder = self.place(spec);
        let size = |path: &Path| path.metadata().map_or(0, |file| file.len());
        let left = |file: &ModelFile| {
            let path = folder.join(file.name);
            if size(&path) == file.bytes { 0 } else { file.bytes.saturating_sub(size(&partial(&path))) }
        };
        spec.files.iter().map(left).sum()
    }

    /// The state of every model, for `getModelStatus`.
    pub fn status(&self) -> Result<Vec<Json>> {
        let row = |spec: &ModelSpec| {
            let found = self.local_path(spec.key);
            let (state, message) = match &found {
                Ok(_) => ("ready", "Available offline".to_string()),
                Err(error) => ("missing", error.message.clone()),
            };
            json!({
                "key": spec.key,
                "display_name": spec.display_name,
                "repo_id": spec.repository,
                "revision": spec.commit,
                "ignore_patterns": [],
                "state": state,
                "local_path": found.map_or(String::new(), |path| path.to_string_lossy().into_owned()),
                "message": message,
            })
        };
        Ok(self.specs().iter().map(row).collect())
    }

    /// What a download would fetch, and whether it fits. No keys means every model.
    pub fn plan(&self, keys: Option<&[String]>) -> Result<Vec<Json>> {
        let selected = self.selected(keys)?;
        if offline() {
            let missing = selected.iter().filter(|spec| self.local_path(spec.key).is_err());
            let missing: Vec<&str> = missing.map(|spec| spec.display_name).collect();
            if missing.is_empty() {
                return Ok(vec![]);
            }
            let said = format!("Offline mode is enabled and models are missing: {}", missing.join(", "));
            return Err(EngineError::new("OfflineModelError", said));
        }
        let required: u64 = selected.iter().map(|spec| self.missing(spec)).sum();
        fs::create_dir_all(&self.folder).map_err(|error| EngineError::file(&error, &self.folder))?;
        let (free, reserve) = (free_space(&self.folder)?, 2_000_000_000.max(required / 10));
        if required + reserve > free {
            let [required, reserve, free] = [required, reserve, free].map(|bytes| pytext::commas(bytes as i64));
            return Err(EngineError::new(
                "InsufficientDiskSpace",
                format!(
                    "Models need {required} bytes plus {reserve} bytes of working space; only {free} bytes are free."
                ),
            ));
        }
        let row = |spec: &ModelSpec| json!({"key": spec.key, "repo_id": spec.repository, "required_bytes": self.missing(spec)});
        Ok(selected.iter().map(row).collect())
    }

    pub fn run(&self, keys: Option<&[String]>, _consent: Consent, progress: &dyn Fn(Json)) -> Result<Vec<Json>> {
        const TRIES: u32 = 3;
        let selected = self.selected(keys)?;
        let plan = self.plan(keys)?;
        if offline() {
            progress(json!({"phase": "complete", "completedBytes": 0, "totalBytes": 0}));
            return self.status();
        }
        let sizes: Vec<u64> = plan.iter().map(|row| row["required_bytes"].as_u64().unwrap_or(0)).collect();
        let (total, count) = (sizes.iter().sum::<u64>(), selected.len());
        progress(json!({"phase": "planned", "requiredBytes": total, "modelCount": count}));
        let mut completed = 0;
        for (index, (spec, size)) in selected.iter().zip(sizes).enumerate() {
            progress(json!({
                "phase": "downloading", "key": spec.key, "displayName": spec.display_name,
                "modelIndex": index + 1, "modelCount": count, "requiredBytes": size,
                "completedBytes": completed, "totalBytes": total,
            }));
            for attempt in 1..=TRIES {
                let Err(error) = self.fetch(spec, progress) else { break };
                if attempt == TRIES {
                    progress(json!({"phase": "failed", "key": spec.key, "message": error.message}));
                    let said =
                        format!("Failed to download {} after {TRIES} attempts: {}", spec.display_name, error.message);
                    return Err(EngineError::new("ModelDownloadError", said).with_detail(error.detail));
                }
                progress(json!({
                    "phase": "retrying", "key": spec.key, "attempt": attempt + 1,
                    "maxAttempts": TRIES, "message": error.message,
                }));
                thread::sleep(self.pause * 2u32.pow(attempt - 1));
            }
            completed += size;
            progress(json!({
                "phase": "modelComplete", "key": spec.key, "displayName": spec.display_name,
                "modelIndex": index + 1, "modelCount": count, "completedBytes": completed, "totalBytes": total,
            }));
        }
        progress(json!({"phase": "complete", "completedBytes": completed, "totalBytes": total}));
        self.status()
    }

    /// Where a finished model is. Fails if it is not there.
    pub fn local_path(&self, key: &str) -> Result<PathBuf> {
        let spec = self.spec(key)?;
        let folder = self.place(&spec);
        // The checksum was checked before the file got its name.
        let there = |file: &ModelFile| folder.join(file.name).metadata().is_ok_and(|found| found.len() == file.bytes);
        if spec.files.iter().all(there) {
            return Ok(folder);
        }
        let said = format!("{} is not downloaded. Open Settings and download models first.", spec.display_name);
        Err(EngineError::new("ModelDownloadError", said))
    }

    pub fn vision_files(&self) -> Result<VisionFiles> {
        let (folder, spec) = (self.local_path("vision")?, self.spec("vision")?);
        let [model, projector] = [spec.files[0].name, spec.files[1].name];
        Ok(VisionFiles { folder, repository: spec.repository, quantization: spec.quantization, model, projector })
    }

    pub fn speech_file(&self) -> Result<PathBuf> {
        Ok(self.local_path("transcription")?.join(self.spec("transcription")?.files[0].name))
    }

    fn fetch(&self, spec: &ModelSpec, progress: &dyn Fn(Json)) -> Result<()> {
        // No account, and nothing that says who is asking.
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .https_only(self.site.starts_with("https"))
            .accept_encoding("identity")
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build()
            .new_agent();
        let folder = self.place(spec);
        fs::create_dir_all(&folder).map_err(|error| EngineError::file(&error, &folder))?;
        let total: u64 = spec.files.iter().map(|file| file.bytes).sum();
        let mut before = 0;
        for file in spec.files {
            let address = format!("{}/{}/resolve/{}/{}", self.site, spec.repository, spec.commit, file.name);
            let tell = |done: u64| {
                progress(json!({
                    "phase": "fileProgress", "key": spec.key, "description": "Downloading bytes",
                    "completedUnits": before + done, "totalUnits": total, "unit": "B",
                }));
            };
            fetch_file(&agent, &address, &folder.join(file.name), file, &tell)?;
            before += file.bytes;
        }
        Ok(())
    }
}

fn failure(message: impl Into<String>) -> EngineError {
    EngineError::new("ModelDownloadError", message)
}

fn partial(path: &Path) -> PathBuf {
    path.with_added_extension("partial")
}

/// Continues a file that was cut off, as long as the site still has the same one.
fn fetch_file(agent: &ureq::Agent, address: &str, path: &Path, file: &ModelFile, tell: &dyn Fn(u64)) -> Result<()> {
    let size = |path: &Path| path.metadata().map_or(0, |found| found.len());
    if size(path) == file.bytes {
        return Ok(());
    }
    let (part, note) = (partial(path), path.with_added_extension("partial.json"));
    let named = |path: &Path| {
        let path = path.to_path_buf();
        move |error: std::io::Error| EngineError::file(&error, &path)
    };
    let tag = fs::read(&note).ok().and_then(|text| serde_json::from_slice::<Json>(&text).ok());
    let tag = tag.and_then(|note| note["etag"].as_str().map(String::from));
    let mut have = if tag.is_some() { size(&part) } else { 0 };
    if have > file.bytes {
        have = 0;
    }
    if have < file.bytes {
        let mut request = agent.get(address);
        if let Some(tag) = tag.filter(|_| have > 0) {
            request = request.header("Range", format!("bytes={have}-")).header("If-Range", tag);
        }
        let mut answer = request.call().map_err(|error| failure(error.to_string()))?;
        let header = |name: &str| answer.headers().get(name).and_then(|value| value.to_str().ok()).map(String::from);
        let continued = header("content-range").is_some_and(|range| range.starts_with(&format!("bytes {have}-")));
        match answer.status().as_u16() {
            206 if continued => {}
            // The whole file, because the site has another one now or cannot continue.
            200 => have = 0,
            416 => {
                let _ = (fs::remove_file(&part), fs::remove_file(&note));
                return Err(failure("the site could not continue the download, so it starts again"));
            }
            status => return Err(failure(format!("the site answered with error {status}"))),
        }
        if have == 0 {
            // A weak tag does not promise the same bytes.
            let tag = header("etag").filter(|tag| !tag.starts_with("W/"));
            fs::write(&note, json!({"etag": tag}).to_string()).map_err(named(&note))?;
        }
        let mut output = File::options()
            .create(true)
            .append(have > 0)
            .write(true)
            .truncate(have == 0)
            .open(&part)
            .map_err(named(&part))?;
        let mut body = answer.body_mut().as_reader();
        let mut block = vec![0; 1 << 20];
        let mut told = Instant::now();
        loop {
            let read = body.read(&mut block).map_err(|error| failure(format!("the download was cut off: {error}")))?;
            if read == 0 {
                break;
            }
            have += read as u64;
            if have > file.bytes {
                break;
            }
            output.write_all(&block[..read]).map_err(named(&part))?;
            if have == file.bytes || told.elapsed() >= Duration::from_millis(500) {
                told = Instant::now();
                tell(have);
            }
        }
        if have < file.bytes {
            return Err(failure("the download was cut off"));
        }
        output.sync_all().map_err(named(&part))?;
    }
    if have > file.bytes || !matches(&part, file.hash)? {
        let _ = (fs::remove_file(&part), fs::remove_file(&note));
        return Err(failure(format!("{} did not match its checksum, so it was removed", file.name)));
    }
    fs::rename(&part, path).map_err(named(&part))?;
    let _ = fs::remove_file(&note);
    Ok(())
}

/// Whether a file has the hash of a [`ModelFile`].
fn matches(path: &Path, expected: &str) -> Result<bool> {
    fn read<D: Digest>(path: &Path, start: &str) -> Result<String> {
        let mut file = File::open(path).map_err(|error| EngineError::file(&error, path))?;
        let (mut hash, mut block) = (D::new_with_prefix(start), vec![0; 1 << 20]);
        loop {
            match file.read(&mut block)? {
                0 => return Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()),
                read => hash.update(&block[..read]),
            }
        }
    }
    let found = match expected.len() {
        40 => read::<Sha1>(path, &format!("blob {}\0", path.metadata()?.len()))?,
        _ => read::<Sha256>(path, "")?,
    };
    Ok(found == expected)
}

fn offline() -> bool {
    ["HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "CLIPVAULT_OFFLINE"].iter().any(|name| {
        let value = std::env::var(name).unwrap_or_default();
        ["1", "true", "yes", "on"].contains(&pytext::casefold(&value).as_str())
    })
}

/// `shutil.disk_usage(folder).free`
#[cfg(windows)]
pub(crate) fn free_space(folder: &Path) -> Result<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let mut free = 0;
    // SAFETY: the pointer is to a local value.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }
        .map_err(|error| EngineError::new("OSError", error.message()))?;
    Ok(free)
}

/// Only for development builds.
#[cfg(not(windows))]
pub(crate) fn free_space(folder: &Path) -> Result<u64> {
    let mut command = crate::process::quiet(Path::new("df"));
    let table = crate::process::run(command.arg("-Pk").arg(folder), Duration::from_secs(30))?;
    let table = String::from_utf8_lossy(&table).into_owned();
    let free = table.lines().nth(1).and_then(|line| line.split_whitespace().nth(3)?.parse::<u64>().ok());
    free.map(|blocks| blocks * 1024).ok_or_else(|| EngineError::new("OSError", "the free space could not be read"))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, mpsc};

    use super::*;

    const TEXT: &[u8] = b"0123456789abcdefghij";
    const SPEC: ModelSpec = ModelSpec {
        key: "vision",
        display_name: "Test model",
        repository: "someone/model",
        commit: "abc",
        quantization: "",
        files: &[ModelFile { name: "model.bin", bytes: 20, hash: "" }],
    };

    /// Answers each request with the next reply, and passes on what was asked.
    fn site(replies: Vec<String>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            for reply in replies {
                let mut stream: TcpStream = listener.accept().unwrap().0;
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let asked: Vec<String> = lines.map_while(|line| line.ok().filter(|line| !line.is_empty())).collect();
                sender.send(asked.join("\n").to_lowercase()).unwrap();
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        (address, receiver)
    }

    fn reply(status: &str, headers: &str, length: usize, body: &[u8]) -> String {
        let body = str::from_utf8(body).unwrap();
        format!(
            "HTTP/1.1 {status}\r\nETag: \"one\"\r\nContent-Length: {length}\r\nConnection: close\r\n{headers}\r\n{body}"
        )
    }

    fn downloads(folder: &Path, site: String) -> Downloads {
        let hash = Sha256::digest(TEXT).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let file = ModelFile { hash: hash.leak(), ..SPEC.files[0] };
        let spec = ModelSpec { files: vec![file].leak(), ..SPEC };
        Downloads { specs: Mutex::new(vec![spec]), site, pause: Duration::ZERO, ..Downloads::new(folder) }
    }

    fn run(downloads: &Downloads) -> (Result<Vec<Json>>, Vec<String>) {
        let phases = Arc::new(Mutex::new(vec![]));
        let result = downloads.run(None, Consent(()), &|event| {
            phases.lock().unwrap().push(event["phase"].as_str().unwrap().to_string());
        });
        let phases = phases.lock().unwrap().clone();
        (result, phases)
    }

    #[test]
    fn a_cut_off_download_continues_where_it_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let range = "Content-Range: bytes 8-19/20\r\n";
        let (address, asked) =
            site(vec![reply("200 OK", "", 20, &TEXT[..8]), reply("206 Partial Content", range, 12, &TEXT[8..])]);
        let downloads = downloads(folder.path(), address);
        assert_eq!(downloads.status().unwrap()[0]["state"], "missing");
        let (result, phases) = run(&downloads);
        assert_eq!(result.unwrap()[0]["state"], "ready");
        assert_eq!(phases, ["planned", "downloading", "retrying", "fileProgress", "modelComplete", "complete"]);
        let (first, second) = (asked.recv().unwrap(), asked.recv().unwrap());
        assert!(first.starts_with("get /someone/model/resolve/abc/model.bin ") && !first.contains("range"));
        assert!(second.contains("range: bytes=8-") && second.contains("if-range: \"one\""), "{second}");
        let place = downloads.local_path("vision").unwrap();
        assert_eq!(fs::read(place.join("model.bin")).unwrap(), TEXT);
        assert_eq!(fs::read_dir(place).unwrap().count(), 1);
        // Finished files are not asked for again.
        assert_eq!(run(&downloads).1, ["planned", "downloading", "modelComplete", "complete"]);
    }

    #[test]
    fn a_file_matches_its_sha256_or_the_hash_git_gives_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("model.bin");
        fs::write(&path, TEXT).unwrap();
        // From `git hash-object`.
        let git = "56ff40728f21b53527a89782b698b6b9cf15bc65";
        let sha256 = Sha256::digest(TEXT).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        assert!(matches(&path, git).unwrap() && matches(&path, &sha256).unwrap());
        fs::write(&path, b"0123456789abcdefghiX").unwrap();
        assert!(!matches(&path, git).unwrap() && !matches(&path, &sha256).unwrap());
    }

    #[test]
    fn a_changed_file_starts_again_and_a_wrong_one_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let wrong = b"0123456789abcdefghiX";
        let (address, _asked) = site(vec![
            reply("200 OK", "", 20, &TEXT[..8]),
            reply("200 OK", "", 20, wrong),
            reply("200 OK", "", 20, TEXT),
        ]);
        let downloads = downloads(folder.path(), address);
        let (result, phases) = run(&downloads);
        assert_eq!(result.unwrap()[0]["state"], "ready");
        assert_eq!(phases.iter().filter(|phase| *phase == "retrying").count(), 2);
        assert_eq!(fs::read(downloads.local_path("vision").unwrap().join("model.bin")).unwrap(), TEXT);
    }

    #[test]
    fn three_failures_end_the_download() {
        let folder = tempfile::tempdir().unwrap();
        let (address, _asked) = site(vec![reply("503 Busy", "", 0, b""); 3]);
        let (result, phases) = run(&downloads(folder.path(), address));
        let error = result.unwrap_err();
        assert_eq!(error.code, "ModelDownloadError");
        assert_eq!(error.message, "Failed to download Test model after 3 attempts: the site answered with error 503");
        assert_eq!(phases, ["planned", "downloading", "retrying", "retrying", "failed"]);
    }

    #[test]
    fn unknown_keys_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let error = Downloads::new(folder.path()).plan(Some(&["sound".into()])).unwrap_err();
        assert_eq!((error.code, error.message.as_str()), ("ValueError", "unknown model key: sound"));
    }
}
