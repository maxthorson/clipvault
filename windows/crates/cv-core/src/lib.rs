//! What every other crate shares: the types, the provider traits, the error type,
//! and the parts of Python's text and JSON behaviour the engine depends on.

mod error;
mod provider;
pub mod pyjson;
pub mod pytext;
mod types;

pub use error::{EngineError, Result};
pub use provider::{Cancel, EmbeddingProvider, EventHook, NeverCancel, TranscriptionProvider, VisionProvider};
pub use types::{ClipEvidence, EmbeddingBatch, JobState, ProbeResult, ProviderIdentity, Sample, Transcript};

/// Keeps keys in insertion order, like a Python dict.
pub type Json = serde_json::Value;
pub type Object = serde_json::Map<String, Json>;

/// `clipvault.__version__`
pub const VERSION: &str = "0.1.0";
pub const PROTOCOL_VERSION: i64 = 1;
/// Part of every job's identity. Raising it queues the whole library again.
pub const PIPELINE_VERSION: &str = "2";
