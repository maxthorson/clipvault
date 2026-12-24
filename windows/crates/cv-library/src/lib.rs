//! The library: database, files on disk, search, folders, activity and logs.
//! Modules carry the names of the Python files they port.

use std::sync::Arc;

use cv_core::Json;

/// A pattern of `cv_rules::re` that is compiled on first use: `re!(full, r"\d+")`
macro_rules! re {
    ($kind:ident, $pattern:expr) => {{
        static PATTERN: std::sync::LazyLock<cv_rules::re::Pattern> =
            std::sync::LazyLock::new(|| cv_rules::re::$kind($pattern));
        &*PATTERN
    }};
}

pub mod activity;
pub mod discovery;
pub mod fake_mode;
pub mod filters;
pub mod fingerprint;
pub mod logbook;
pub mod monitoring;
pub mod organize;
mod moment;
pub mod paths;
pub mod recorders;
pub mod recording;
pub mod search;
pub mod speech;
pub mod storage;

pub use logbook::Logbook;
pub use storage::Storage;

/// `emit(event, payload)`: sends an event to the app.
pub type Emit = Arc<dyn Fn(&str, Json) + Send + Sync>;
/// `time.monotonic`: seconds from any fixed moment. Tests pass their own.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
