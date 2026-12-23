//! `taxonomy.py`: the fixed tag list and the keyword rules. The council is not part of this engine.

use cv_core::{ClipEvidence, Json, Object};

pub const VERSION: &str = "controlled-visual-v3";
pub const DECISION_PROVIDER: &str = "keyword-decision-v1";
pub const NOVELTY_PROVIDER: &str = "none";

/// `TaxonomyEngine().definition()`
pub fn definition() -> Json {
    todo!()
}

/// `classify(...).to_dict()`: version, tags, assignments, proposals, reviews.
pub fn classify(evidence: &ClipEvidence, game: &str) -> Object {
    todo!()
}
