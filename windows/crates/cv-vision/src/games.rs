//! `games.py`, the part that looks at pictures. The rules are in `cv_rules::games`.

use std::path::PathBuf;

use cv_core::Result;

/// The game whose interface these frames show, or "" below its threshold or with
/// fewer than 9 frames. Always one of `cv_rules::games::LAYOUT_TITLES`.
pub fn visual_vote(frames: &[PathBuf]) -> Result<String> {
    todo!()
}
