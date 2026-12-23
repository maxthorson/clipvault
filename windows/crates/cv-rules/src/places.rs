//! `places.py` and the voting half of `minimap.py`: maps, areas, modes and other context.

use cv_core::pytext::Counter;
use cv_core::{ClipEvidence, Object, Sample};
use indexmap::IndexMap;

pub const VERSION: &str = "context-2";

/// Not the same as `games::key`: it drops accents and apostrophes.
pub fn key(value: &str) -> String {
    todo!()
}

/// The catalog a game uses.
pub fn game_key(game: &str) -> String {
    todo!()
}

/// `MAPS`: the known maps of each game, by its lower case name.
pub fn maps() -> &'static IndexMap<String, Vec<String>> {
    todo!()
}

/// `minimap.consensus`: the one map that at least two minimaps matched.
pub fn consensus(samples: &[Sample]) -> String {
    todo!()
}

/// The map and other context the samples prove.
pub fn read(game: &str, samples: &[Sample], counts: &Counter<String>) -> Object {
    todo!()
}

/// The map its location labels allow, or the few that remain possible.
pub fn infer(callouts: &Counter<String>) -> (String, Vec<String>) {
    todo!()
}

pub fn describe(game: &str, name: &str, info: &Object) -> Object {
    todo!()
}

/// Every stored context value a search may name.
pub fn labels(row: &Object) -> Vec<String> {
    todo!()
}

/// What ended the player, only from a printed vocabulary.
pub fn killer(game: &str, text: &str) -> String {
    todo!()
}

/// Whether a printed heading may be the map of a game without a catalog.
pub fn titled(game: &str, place: &str, segments: &[ClipEvidence]) -> bool {
    todo!()
}
