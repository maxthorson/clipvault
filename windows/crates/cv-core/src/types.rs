use std::fmt;

use crate::{Json, Object, pytext};

/// Where a job is. The names are stored in the database and sent to the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JobState {
    Discovered,
    WaitingForStableFile,
    Queued,
    Probing,
    ExtractingFrames,
    AnalyzingVision,
    ExtractingAudio,
    Transcribing,
    Synthesizing,
    Embedding,
    Complete,
    Cancelled,
    FailedRetryable,
    FailedTerminal,
    Unavailable,
}

impl JobState {
    pub const ALL: [JobState; 15] = [
        Self::Discovered,
        Self::WaitingForStableFile,
        Self::Queued,
        Self::Probing,
        Self::ExtractingFrames,
        Self::AnalyzingVision,
        Self::ExtractingAudio,
        Self::Transcribing,
        Self::Synthesizing,
        Self::Embedding,
        Self::Complete,
        Self::Cancelled,
        Self::FailedRetryable,
        Self::FailedTerminal,
        Self::Unavailable,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::WaitingForStableFile => "waiting_for_stable_file",
            Self::Queued => "queued",
            Self::Probing => "probing",
            Self::ExtractingFrames => "extracting_frames",
            Self::AnalyzingVision => "analyzing_vision",
            Self::ExtractingAudio => "extracting_audio",
            Self::Transcribing => "transcribing",
            Self::Synthesizing => "synthesizing",
            Self::Embedding => "embedding",
            Self::Complete => "complete",
            Self::Cancelled => "cancelled",
            Self::FailedRetryable => "failed_retryable",
            Self::FailedTerminal => "failed_terminal",
            Self::Unavailable => "unavailable",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == text)
    }

    /// `domain.TERMINAL_STATES`
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Cancelled | Self::FailedTerminal | Self::Unavailable)
    }

    /// `storage.RUNNING_STATES`: a job found in one of these at start was interrupted.
    pub fn is_running(self) -> bool {
        matches!(
            self,
            Self::Probing
                | Self::ExtractingFrames
                | Self::AnalyzingVision
                | Self::ExtractingAudio
                | Self::Transcribing
                | Self::Synthesizing
                | Self::Embedding
        )
    }

    /// `server.PENDING`: a job the next batch may still run.
    pub fn is_pending(self) -> bool {
        matches!(self, Self::Queued | Self::Cancelled | Self::FailedRetryable)
    }
}

impl fmt::Display for JobState {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(self.as_str())
    }
}

/// Names the exact model behind a stored result. A change makes the result stale.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderIdentity {
    pub provider: String,
    pub model_id: String,
    pub model_revision: String,
    pub quantization: String,
}

impl ProviderIdentity {
    pub fn new(provider: &str, model_id: &str) -> Self {
        Self { provider: provider.into(), model_id: model_id.into(), ..Self::default() }
    }
}

/// What the vision model saw in one part of a clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipEvidence {
    pub game: String,
    pub scene: String,
    pub action: String,
    pub characters: Vec<String>,
    pub locations: Vec<String>,
    pub onscreen_text: Vec<String>,
    pub notable: Vec<String>,
    pub tags: Vec<String>,
    pub raw: String,
}

impl Default for ClipEvidence {
    fn default() -> Self {
        Self {
            game: "Unknown".into(),
            scene: String::new(),
            action: String::new(),
            characters: vec![],
            locations: vec![],
            onscreen_text: vec![],
            notable: vec![],
            tags: vec![],
            raw: String::new(),
        }
    }
}

impl ClipEvidence {
    /// `to_dict`, in the same key order.
    pub fn to_object(&self) -> Object {
        let list = |values: &[String]| Json::from(values);
        let text = |value: &str| Json::from(value);
        [
            ("game", text(&self.game)),
            ("scene", text(&self.scene)),
            ("action", text(&self.action)),
            ("characters", list(&self.characters)),
            ("locations", list(&self.locations)),
            ("onscreen_text", list(&self.onscreen_text)),
            ("notable", list(&self.notable)),
            ("tags", list(&self.tags)),
            ("raw", text(&self.raw)),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect()
    }

    /// Reads a stored result. Missing keys keep their defaults and unknown ones are ignored.
    pub fn from_object(stored: &Object) -> Self {
        let mut found = Self::default();
        for (key, value) in stored {
            let one = || pytext::str(value);
            let many = || value.as_array().map(|v| v.iter().map(pytext::str).collect()).unwrap_or_default();
            match key.as_str() {
                "game" => found.game = one(),
                "scene" => found.scene = one(),
                "action" => found.action = one(),
                "characters" => found.characters = many(),
                "locations" => found.locations = many(),
                "onscreen_text" => found.onscreen_text = many(),
                "notable" => found.notable = many(),
                "tags" => found.tags = many(),
                "raw" => found.raw = one(),
                _ => {}
            }
        }
        found
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub language: String,
    /// `{"start": 0.5, "end": 2.0, "text": "..."}` and whatever else the model reports.
    pub segments: Vec<Json>,
}

impl Default for Transcript {
    fn default() -> Self {
        Self { text: String::new(), language: "en".into(), segments: vec![] }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbeddingBatch {
    pub vectors: Vec<Vec<f64>>,
    /// Length of each vector, or 0 when there are none. Stored with the vector.
    pub dimension: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeResult {
    pub duration: f64,
    pub audio_streams: usize,
    /// `recording_info`: game, map, recorded_at, date_source, tracks, media.
    pub recording: Object,
}

/// What was read from one frame. Python keeps these in one dict per frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub time: f64,
    pub text: Vec<String>,
    /// Every key other than `time` and `text`, in the order Python adds them:
    /// the game's own signals, then callout, minimap, award, watching and cause.
    pub signals: Object,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn states_read_back() {
        assert!(JobState::ALL.iter().all(|s| JobState::parse(s.as_str()) == Some(*s)));
        assert_eq!(JobState::parse("done"), None);
        assert_eq!(format!("{:>10}", JobState::Queued), "    queued");
    }

    #[test]
    fn evidence_ignores_unknown_keys() {
        let stored = json!({"scene": "a bridge", "tags": ["race"], "start": 3.0});
        let found = ClipEvidence::from_object(stored.as_object().unwrap());
        assert_eq!((found.game.as_str(), found.scene.as_str(), found.tags.len()), ("Unknown", "a bridge", 1));
        assert_eq!(ClipEvidence::from_object(&found.to_object()), found);
    }
}
