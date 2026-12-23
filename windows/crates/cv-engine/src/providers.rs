//! `providers/`: the models behind the traits of cv-core, and fakes for tests.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cv_core::{
    ClipEvidence, EmbeddingBatch, EmbeddingProvider, ProviderIdentity, Result, Transcript, TranscriptionProvider,
    VisionProvider,
};

use crate::models::ModelPlan;

/// One set of models. They load when first used.
#[derive(Clone)]
pub struct Providers {
    pub vision: Arc<dyn VisionProvider>,
    pub transcription: Arc<dyn TranscriptionProvider>,
    pub embedding: Arc<dyn EmbeddingProvider>,
}

pub type ProviderFactory = Box<dyn Fn() -> Result<Providers> + Send + Sync>;

/// `CLIPVAULT_FAKE_PROVIDERS=1`: fixed answers that match Python's fakes.
pub fn fake() -> Providers {
    todo!()
}

/// Reads a model's answer, repairing one that was cut off. ValueError if it holds no object.
pub fn parse_evidence(raw: &str) -> Result<ClipEvidence> {
    todo!()
}

/// The vision model, in a llama.cpp process.
pub struct LlamaVision;

impl LlamaVision {
    pub fn new(program: &Path, plan: &ModelPlan) -> Self {
        todo!()
    }
}

impl VisionProvider for LlamaVision {
    fn identity(&self) -> ProviderIdentity {
        todo!()
    }
    fn analyze(&self, images: &[PathBuf], prompt: &str) -> Result<ClipEvidence> {
        todo!()
    }
}

/// The speech model, in a whisper.cpp process.
pub struct WhisperCli;

impl WhisperCli {
    pub fn new(program: &Path, model: &Path) -> Self {
        todo!()
    }
}

impl TranscriptionProvider for WhisperCli {
    fn identity(&self) -> ProviderIdentity {
        todo!()
    }
    fn transcribe(&self, audio: &Path, language: &str) -> Result<Transcript> {
        todo!()
    }
}

/// The search model, on the processor.
pub struct BgeCpu;

impl BgeCpu {
    pub fn new(folder: &Path) -> Self {
        todo!()
    }
}

impl EmbeddingProvider for BgeCpu {
    fn identity(&self) -> ProviderIdentity {
        todo!()
    }
    fn embed(&self, texts: &[String]) -> Result<EmbeddingBatch> {
        todo!()
    }
}
