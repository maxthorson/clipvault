//! The library: database, files on disk, search, folders, activity and logs.
//! Modules carry the names of the Python files they port.

// Remove once nothing here is a stub.
#![allow(unused_variables)]

use std::sync::Arc;

use cv_core::Json;

pub mod activity;
pub mod discovery;
pub mod filters;
pub mod fingerprint;
pub mod logbook;
pub mod monitoring;
pub mod organize;
mod moment;
mod paths;
pub mod recorders;
pub mod recording;
pub mod search;
pub mod storage;

pub use logbook::Logbook;
pub use storage::Storage;

/// `emit(event, payload)`: sends an event to the app.
pub type Emit = Arc<dyn Fn(&str, Json) + Send + Sync>;
/// `time.monotonic`: seconds from any fixed moment. Tests pass their own.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
