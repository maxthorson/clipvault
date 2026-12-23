use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{ClipEvidence, EmbeddingBatch, Object, ProviderIdentity, Result, Transcript};

/// Called between steps. Returns `EngineError::cancelled()` once the user stops the batch.
pub trait Cancel: Sync {
    fn check(&self) -> Result<()>;
}

/// The default `check_cancel=lambda: None`.
pub struct NeverCancel;

impl Cancel for NeverCancel {
    fn check(&self) -> Result<()> {
        Ok(())
    }
}

/// `on_event(kind, **facts)`. Kinds: loaded, unloaded, repaired, truncated, ignored, noise.
/// Facts are plain numbers and the model's name. Never pass model output, speech or paths.
pub type EventHook = Arc<dyn Fn(&str, &Object) + Send + Sync>;

// The defaults below suit a provider with nothing to load, such as the fake ones.

pub trait VisionProvider: Send + Sync {
    fn identity(&self) -> ProviderIdentity;
    fn analyze(&self, images: &[PathBuf], prompt: &str) -> Result<ClipEvidence>;
    fn set_event_hook(&self, _hook: EventHook) {}
    fn load(&self) -> Result<()> {
        Ok(())
    }
    fn unload(&self) {}
    fn is_loaded(&self) -> bool {
        true
    }
}

pub trait TranscriptionProvider: Send + Sync {
    fn identity(&self) -> ProviderIdentity;
    /// Python's default language is "en".
    fn transcribe(&self, audio: &Path, language: &str) -> Result<Transcript>;
    fn set_event_hook(&self, _hook: EventHook) {}
    fn load(&self) -> Result<()> {
        Ok(())
    }
    fn unload(&self) {}
    fn is_loaded(&self) -> bool {
        true
    }
}

pub trait EmbeddingProvider: Send + Sync {
    fn identity(&self) -> ProviderIdentity;
    fn embed(&self, texts: &[String]) -> Result<EmbeddingBatch>;
    fn set_event_hook(&self, _hook: EventHook) {}
    fn load(&self) -> Result<()> {
        Ok(())
    }
    fn unload(&self) {}
    fn is_loaded(&self) -> bool {
        true
    }
}
