//! The speech model, in a whisper.cpp process for each track.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cv_core::{EngineError, Json, ProviderIdentity, Result, Transcript, TranscriptionProvider, VisionProvider, pytext};
use serde_json::json;

use crate::process;

/// The whisper.cpp version in `native/PROGRAMS.md`.
const BUILD: &str = "1.9.6";

pub struct WhisperCli {
    program: PathBuf,
    model: PathBuf,
    /// Unloaded first on a card that cannot hold both.
    vision: Option<Arc<dyn VisionProvider>>,
}

impl WhisperCli {
    pub fn new(program: &Path, model: &Path) -> Self {
        Self { program: program.into(), model: model.into(), vision: None }
    }

    pub fn after(self, vision: Arc<dyn VisionProvider>) -> Self {
        Self { vision: Some(vision), ..self }
    }
}

impl TranscriptionProvider for WhisperCli {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity {
            model_revision: format!("{BUILD}-beam1"),
            ..ProviderIdentity::new("whisper.cpp", "ggerganov/whisper.cpp:large-v3-turbo")
        }
    }

    fn transcribe(&self, audio: &Path, language: &str) -> Result<Transcript> {
        if let Some(vision) = &self.vision
            && vision.is_loaded()
        {
            vision.unload();
        }
        // The program may read its arguments in Windows' old code page. Both files are in
        // the data folder, so naming them from there keeps the user's name out of them.
        let (folder, [model, audio]) = near([&self.model, audio]);
        let output = audio.with_extension("");
        let mut command = process::quiet(&self.program);
        command.current_dir(&folder).arg("-m").arg(&model).arg("-f").arg(&audio).arg("-of").arg(&output);
        command.args(["-l", language, "-mc", "0", "-bs", "1", "-bo", "5", "-oj", "-np"]);
        // Even the processor alone keeps ahead of this.
        let seconds = folder.join(&audio).metadata()?.len() / 32_000;
        process::run(&mut command, Duration::from_secs(600.max(seconds * 20))).map_err(|error| {
            EngineError::runtime(format!("Speech could not be read: {}", error.message)).with_detail(error.detail)
        })?;
        let written = folder.join(output).with_added_extension("json");
        let text = std::fs::read(&written).map_err(|error| EngineError::file(&error, &written))?;
        let _ = std::fs::remove_file(&written);
        read(&String::from_utf8_lossy(&text), language)
    }
}

/// The deepest folder that holds both files, and their paths from there.
fn near<const N: usize>(files: [&Path; N]) -> (PathBuf, [PathBuf; N]) {
    let mut folder = files[0].parent().unwrap_or(Path::new(""));
    while !files.iter().all(|file| file.starts_with(folder)) {
        folder = folder.parent().unwrap_or(Path::new(""));
    }
    (folder.into(), files.map(|file| file.strip_prefix(folder).unwrap_or(file).into()))
}

/// whisper.cpp's JSON, with times in milliseconds, as the segments Python's model gives.
fn read(text: &str, language: &str) -> Result<Transcript> {
    let found: Json = serde_json::from_str(text)
        .map_err(|error| EngineError::runtime(format!("The speech model's answer could not be read: {error}")))?;
    let mut all = String::new();
    let mut segments = vec![];
    for part in found["transcription"].as_array().into_iter().flatten() {
        let said = part["text"].as_str().unwrap_or_default();
        let at = |key: &str| part["offsets"][key].as_f64().unwrap_or_default() / 1000.0;
        all += said;
        let mut segment = json!({"start": at("from"), "end": at("to"), "text": said});
        // `native/whisper.patch` adds these. They tell words from what the model makes of silence.
        for doubt in ["no_speech_prob", "avg_logprob"] {
            if let Some(value) = part.get(doubt) {
                segment[doubt] = value.clone();
            }
        }
        segments.push(segment);
    }
    Ok(Transcript { text: pytext::strip(&all).into(), language: language.into(), segments })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_have_seconds() {
        let answer = r#"{"transcription": [
            {"offsets": {"from": 0, "to": 1520}, "text": " Push left"},
            {"offsets": {"from": 1520, "to": 3000}, "text": " now.",
             "no_speech_prob": 0.7, "avg_logprob": -0.25}]}"#;
        let found = read(answer, "en").unwrap();
        assert_eq!(found.text, "Push left now.");
        assert_eq!(found.segments[0], json!({"start": 0.0, "end": 1.52, "text": " Push left"}));
        assert_eq!((&found.segments[1]["no_speech_prob"], &found.segments[1]["avg_logprob"]), (&json!(0.7), &json!(-0.25)));
        assert_eq!(read(r#"{"transcription": []}"#, "en").unwrap(), Transcript::default());
    }

    #[test]
    fn files_are_named_from_the_folder_they_share() {
        let (folder, [model, audio]) =
            near([Path::new("/data/models/a/m.bin"), Path::new("/data/temp/job-1/audio-0.wav")]);
        assert_eq!(folder, Path::new("/data"));
        assert_eq!((model, audio), ("models/a/m.bin".into(), "temp/job-1/audio-0.wav".into()));
    }
}
