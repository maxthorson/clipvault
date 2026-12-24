//! `providers/`: the models behind the traits of cv-core, and fakes for tests.

mod bge;
mod llama;
mod parse;
mod whisper;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cv_core::{
    ClipEvidence, EmbeddingBatch, EmbeddingProvider, EventHook, Object, ProviderIdentity, Result, Transcript,
    TranscriptionProvider, VisionProvider,
};
use cv_library::paths;
use serde_json::json;
use sha2::{Digest, Sha256};

pub use bge::BgeCpu;
pub use llama::{Answer, LlamaVision, evidence};
pub use parse::parse_evidence;
pub use whisper::WhisperCli;

/// One set of models. They load when first used.
#[derive(Clone)]
pub struct Providers {
    pub vision: Arc<dyn VisionProvider>,
    pub transcription: Arc<dyn TranscriptionProvider>,
    pub embedding: Arc<dyn EmbeddingProvider>,
    /// Something the person should know about running them on this PC. Usually empty.
    pub notice: String,
}

pub type ProviderFactory = Box<dyn Fn() -> Result<Providers> + Send + Sync>;

/// `_Reporting`: tells the log what a model did. Only numbers and the model's name are passed.
#[derive(Default)]
struct Reports(Mutex<Option<EventHook>>);

impl Reports {
    fn set(&self, hook: EventHook) {
        *self.0.lock().unwrap() = Some(hook);
    }

    fn send(&self, kind: &str, facts: Object) {
        let hook = self.0.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(kind, &facts);
        }
    }
}

/// `CLIPVAULT_FAKE_PROVIDERS=1`: fixed answers that match Python's fakes.
pub fn fake() -> Providers {
    Providers {
        vision: Arc::new(FakeVision),
        transcription: Arc::new(FakeTranscription),
        embedding: Arc::new(FakeEmbedding),
        notice: String::new(),
    }
}

struct FakeVision;

impl VisionProvider for FakeVision {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity::new("fake", "fake-vision-v1")
    }

    fn analyze(&self, images: &[PathBuf], _prompt: &str) -> Result<ClipEvidence> {
        let scene = format!("{} sampled frames", images.len());
        Ok(ClipEvidence { scene, tags: vec!["test-clip".into()], ..Default::default() })
    }
}

struct FakeTranscription;

impl TranscriptionProvider for FakeTranscription {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity::new("fake", "fake-whisper-v1")
    }

    fn transcribe(&self, audio: &Path, language: &str) -> Result<Transcript> {
        let text = format!("transcript for {}", paths::split(audio).0);
        let segments = vec![json!({"start": 0.5, "end": 2.0, "text": text})];
        Ok(Transcript { text, language: language.into(), segments })
    }
}

struct FakeEmbedding;

impl EmbeddingProvider for FakeEmbedding {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity::new("fake", "fake-embedding-v1")
    }

    fn embed(&self, texts: &[String]) -> Result<EmbeddingBatch> {
        let vectors = texts.iter().map(|text| {
            let values: Vec<f64> = Sha256::digest(text)[..8].iter().map(|byte| f64::from(*byte) - 127.5).collect();
            let norm = values.iter().map(|v| v * v).sum::<f64>().sqrt();
            values.into_iter().map(|v| v / norm).collect()
        });
        Ok(EmbeddingBatch { vectors: vectors.collect(), dimension: 8 })
    }
}
