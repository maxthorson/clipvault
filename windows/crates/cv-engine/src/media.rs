//! `media.py`: everything done with ffmpeg and ffprobe.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use cv_core::{EngineError, Json, Object, ProbeResult, Result, pyjson, pytext};
use cv_library::{paths, recording::recording_info};

use crate::{models::find_tool, process};

/// Seconds between the frames of a clip.
pub const TIMELINE_SAMPLE_INTERVAL_SECONDS: f64 = 0.5;
const HDR_TRANSFERS: [&str; 2] = ["smpte2084", "arib-std-b67"];
const PLAYABLE_CONTAINERS: [&str; 3] = [".mp4", ".mov", ".m4v"];
/// How FFmpeg reaches the video hardware, for builds that cannot read AV1 by themselves.
const HARDWARE: &str = if cfg!(target_os = "macos") { "videotoolbox" } else { "d3d11va" };

#[derive(Clone, Copy, PartialEq)]
enum Av1 {
    Software,
    Hardware,
    Missing,
}

/// The first picture stream of the last file asked about, with the file's time.
type KnownStream = (PathBuf, SystemTime, Object);

/// Failures are `MediaError`, with what the tool printed in `detail`.
pub struct Media {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    /// Part of stored versions. Python's default is 512.
    pub frame_width: u32,
    // Indexing and playback can ask at the same time.
    stream: Mutex<Option<KnownStream>>,
    av1: OnceLock<Av1>,
}

impl Media {
    /// The tools beside the engine, or those on PATH.
    pub fn new() -> Self {
        let tool = |name: &str| find_tool(name).unwrap_or_else(|| name.into());
        Self::with(tool("ffmpeg"), tool("ffprobe"), 512)
    }

    pub fn with(ffmpeg: PathBuf, ffprobe: PathBuf, frame_width: u32) -> Self {
        Self { ffmpeg, ffprobe, frame_width, stream: Mutex::default(), av1: OnceLock::new() }
    }

    pub fn probe(&self, path: &Path) -> Result<ProbeResult> {
        let show = ["-v", "error", "-print_format", "json", "-show_format", "-show_streams"];
        let mut data = json(&run(&self.ffprobe, &[&args(&show), &[path.as_os_str()]], 30)?)?;
        let streams = data.get("streams").and_then(Json::as_array).cloned().unwrap_or_default();
        if !streams.iter().any(is_picture) {
            return Err(EngineError::media("This file has no video, only sound"));
        }
        let stated = data.get("format").and_then(|format| format.get("duration"));
        let mut duration = stated.map_or(Ok(0.0), number)?;
        if duration == 0.0 {
            duration = self.measure(path)?;
        }
        let format = data.entry("format").or_insert_with(|| Object::new().into());
        if let Json::Object(format) = format {
            format.entry("duration").or_insert_with(|| pytext::float(duration).into());
        }
        let audio_streams = streams.iter().filter(|stream| stream["codec_type"] == "audio").count();
        let recording = recording_info(path, &data.into());
        Ok(ProbeResult { duration, audio_streams, recording })
    }

    /// Finds the length of a recording that was cut off before it was finished.
    fn measure(&self, path: &Path) -> Result<f64> {
        let show = ["-v", "error", "-show_entries", "packet=pts_time", "-of", "csv=p=0"];
        let found = run(&self.ffprobe, &[&args(&show), &[path.as_os_str()]], patience(path)?)?;
        let mut longest = None;
        for line in String::from_utf8_lossy(&found).split_ascii_whitespace() {
            let time = line.trim_matches(',');
            if !matches!(time, "" | "N/A") {
                let time = number(&time.into())?;
                longest = Some(longest.map_or(time, |known: f64| known.max(time)));
            }
        }
        Ok(longest.unwrap_or(0.0))
    }

    fn video(&self, path: &Path) -> Result<Object> {
        let failed = |error| EngineError::file(&error, path);
        let changed = fs::metadata(path).map_err(failed)?.modified()?;
        let known = self.stream.lock().unwrap().clone();
        if let Some((name, time, stream)) = known
            && name == path
            && time == changed
        {
            return Ok(stream);
        }
        let entries = "stream=codec_name,codec_tag_string,color_transfer";
        let show = ["-v", "error", "-print_format", "json", "-select_streams", "V:0", "-show_entries", entries];
        let found = json(&run(&self.ffprobe, &[&args(&show), &[path.as_os_str()]], 30)?)?;
        let first = found.get("streams").and_then(|streams| streams.get(0)).and_then(Json::as_object);
        let stream = first.cloned().unwrap_or_default();
        *self.stream.lock().unwrap() = Some((path.into(), changed, stream.clone()));
        Ok(stream)
    }

    /// How this FFmpeg can read AV1: by itself, on the video hardware or not at all.
    fn av1(&self) -> Av1 {
        *self.av1.get_or_init(|| {
            let listed = |option: &str, names: &[&str]| {
                let found = run(&self.ffmpeg, &[&args(&["-hide_banner", option])], 30);
                found.is_ok_and(|text| {
                    let text = String::from_utf8_lossy(&text);
                    names.iter().any(|name| text.contains(name))
                })
            };
            if listed("-decoders", &["libdav1d", "libaom-av1"]) {
                Av1::Software
            } else if listed("-hwaccels", &[HARDWARE]) {
                Av1::Hardware
            } else {
                Av1::Missing
            }
        })
    }

    /// Extra input options and scaling needed for this file's picture.
    ///
    /// Both are empty for ordinary H.264 and HEVC, so their frames stay the same.
    fn reading(&self, path: &Path) -> Result<(&'static [&'static str], &'static str)> {
        let video = self.video(path)?;
        let is = |key: &str, value: &str| video.get(key).is_some_and(|found| found == value);
        let mut options: &[&str] = &[];
        if is("codec_name", "av1") {
            options = match self.av1() {
                Av1::Missing => return Err(EngineError::media("This build of FFmpeg cannot read AV1 video")),
                Av1::Hardware => &["-hwaccel", HARDWARE],
                Av1::Software => &[],
            };
        }
        // Without this, HDR frames look gray to the vision model and in thumbnails.
        let hdr = HDR_TRANSFERS.iter().any(|transfer| is("color_transfer", transfer));
        let color = ":out_color_matrix=bt709:out_primaries=bt709:out_transfer=bt709:out_range=pc";
        Ok((options, if hdr { color } else { "" }))
    }

    fn run_picture(&self, options: &[&str], command: &[&[&OsStr]], limit: u64) -> Result<()> {
        let first = args(options);
        let words: Vec<&[&OsStr]> = [&first[..]].into_iter().chain(command.iter().copied()).collect();
        match run(&self.ffmpeg, &words, limit) {
            Err(error) if !options.is_empty() => {
                let said = if cfg!(target_os = "macos") {
                    "This Mac could not read this AV1 video. AV1 needs an M3 chip or newer"
                } else {
                    "This PC could not read this AV1 video. AV1 needs a graphics card that can decode it"
                };
                Err(EngineError::media(said).with_detail(error.detail))
            }
            found => found.map(drop),
        }
    }

    pub fn extract_frames(&self, path: &Path, folder: &Path, duration: f64) -> Result<Vec<PathBuf>> {
        fs::create_dir_all(folder).map_err(|error| EngineError::file(&error, folder))?;
        let pattern = folder.join("frame-%06d.jpg");
        let rate = pytext::general(1.0 / TIMELINE_SAMPLE_INTERVAL_SECONDS);
        let (options, color) = self.reading(path)?;
        let filter = format!("fps={rate},scale={}:-1{color}", self.frame_width);
        let command: [&[&OsStr]; 3] = [
            &["-i".as_ref(), path.as_os_str()],
            &args(&["-vf", &filter, "-q:v", "2"]),
            &[pattern.as_os_str(), "-y".as_ref(), "-loglevel".as_ref(), "error".as_ref()],
        ];
        self.run_picture(options, &command, 180.max((duration * 4.0) as u64))?;
        let mut frames = vec![];
        for entry in fs::read_dir(folder)? {
            let name = entry?.file_name();
            if name.to_str().is_some_and(|name| name.starts_with("frame-") && name.ends_with(".jpg")) {
                frames.push(folder.join(name));
            }
        }
        if frames.is_empty() {
            return Err(EngineError::media("ffmpeg produced no frames"));
        }
        frames.sort();
        Ok(frames)
    }

    pub fn extract_audio(&self, path: &Path, folder: &Path, streams: usize) -> Result<Vec<PathBuf>> {
        fs::create_dir_all(folder).map_err(|error| EngineError::file(&error, folder))?;
        let mut outputs = vec![];
        for index in 0..streams {
            let output = folder.join(format!("audio-{index}.wav"));
            let track = format!("0:a:{index}");
            let sound = ["-map", &track, "-vn", "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1"];
            let command: [&[&OsStr]; 3] = [&["-i".as_ref(), path.as_os_str()], &args(&sound), &written(&output)];
            run(&self.ffmpeg, &command, patience(path)?)?;
            // A sound file of 44 bytes is only its header.
            if !output.metadata().is_ok_and(|file| file.len() > 44) {
                return Err(EngineError::media(format!("Audio track {} could not be decoded", index + 1)));
            }
            outputs.push(output);
        }
        Ok(outputs)
    }

    pub fn extract_thumbnail(&self, path: &Path, output: &Path, duration: f64) -> Result<PathBuf> {
        parent(output)?;
        let (options, color) = self.reading(path)?;
        let (at, filter) = (pytext::float((duration * 0.3).max(0.0)), format!("scale=640:-1{color}"));
        let seek = args(&["-ss", &at]);
        let source: [&OsStr; 2] = ["-i".as_ref(), path.as_os_str()];
        let picture = args(&["-frames:v", "1", "-q:v", "3", "-vf", &filter]);
        let file = written(output);
        if self.run_picture(options, &[&seek, &source, &picture, &file], 180).is_err() {
            // TS files have no index to jump with, so read up to that point instead.
            self.run_picture(options, &[&source, &seek, &picture, &file], patience(path)?)?;
        }
        Ok(output.into())
    }

    /// Whether the Mac's player can open this file. It rejects HEVC tagged hev1, as Steam writes it.
    pub fn plays_as_is(&self, path: &Path) -> Result<bool> {
        Ok(PLAYABLE_CONTAINERS.contains(&paths::suffix(path).as_str())
            && self.video(path)?.get("codec_tag_string").is_none_or(|tag| tag != "hev1"))
    }

    /// A copy the player can open, with the same streams.
    pub fn rewrap(&self, path: &Path, output: &Path) -> Result<PathBuf> {
        parent(output)?;
        let partial = output.with_extension("partial");
        let hevc = self.video(path)?.get("codec_name").is_some_and(|name| name == "hevc");
        let tag: &[&str] = if hevc { &["-tag:v", "hvc1"] } else { &[] };
        let copy = args(&["-map", "0:V:0", "-map", "0:a?", "-c", "copy"]);
        let command: [&[&OsStr]; 5] =
            [&["-i".as_ref(), path.as_os_str()], &copy, &args(tag), &args(&["-f", "mp4"]), &written(&partial)];
        let done = patience(path)
            .and_then(|limit| run(&self.ffmpeg, &command, limit))
            .and_then(|_| fs::rename(&partial, output).map_err(|error| EngineError::file(&error, &partial)));
        let _ = fs::remove_file(&partial);
        done.map(|()| output.into())
    }
}

impl Default for Media {
    fn default() -> Self {
        Self::new()
    }
}

/// `_run`: every failure of a tool is a MediaError.
fn run(program: &Path, words: &[&[&OsStr]], limit: u64) -> Result<Vec<u8>> {
    let mut command = process::quiet(program);
    command.args(words.iter().copied().flatten());
    process::run(&mut command, Duration::from_secs(limit))
        .map_err(|error| EngineError::media(error.message).with_detail(error.detail))
}

fn args<'a>(words: &[&'a str]) -> Vec<&'a OsStr> {
    words.iter().map(|word| OsStr::new(*word)).collect()
}

fn written(output: &Path) -> [&OsStr; 4] {
    [output.as_os_str(), "-y".as_ref(), "-loglevel".as_ref(), "error".as_ref()]
}

fn json(text: &[u8]) -> Result<Object> {
    pyjson::loads_object(&String::from_utf8_lossy(text))
}

/// `float(value or 0)`
fn number(value: &Json) -> Result<f64> {
    match value {
        Json::Number(number) => Ok(number.as_f64().unwrap_or_default()),
        Json::String(text) if text.is_empty() => Ok(0.0),
        Json::String(text) => pytext::strip(text)
            .parse()
            .map_err(|_| EngineError::value(format!("could not convert string to float: {}", pytext::repr(text)))),
        _ => Ok(0.0),
    }
}

fn is_picture(stream: &Json) -> bool {
    stream["codec_type"] == "video" && !pytext::truthy(&stream["disposition"]["attached_pic"])
}

/// Allows a long recording on a slow drive the time it takes to read.
fn patience(path: &Path) -> Result<u64> {
    let size = fs::metadata(path).map_err(|error| EngineError::file(&error, path))?.len();
    Ok(180.max(size / 20_000_000))
}

fn parent(output: &Path) -> Result<()> {
    let folder = output.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(folder).map_err(|error| EngineError::file(&error, folder))
}
