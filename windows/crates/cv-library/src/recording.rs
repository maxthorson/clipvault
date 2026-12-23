//! `recording.py`: the game, map, date, tracks and media facts of a recording.

use std::path::Path;

use cv_core::{Json, Object};

/// `{game, map, recorded_at, date_source, tracks, media}`. `probe` is what ffprobe printed.
pub fn recording_info(path: &Path, probe: &Json) -> Object {
    todo!()
}
