//! `titles.py`: the title of a clip.

use cv_core::{Json, Object};

pub fn clip_title(game: &str, name: &str, when: &str, events: &[Json], facts: &Object) -> String {
    todo!()
}

/// "match", "round" or "" for a result.
pub fn level(event: &Object) -> &'static str {
    todo!()
}
