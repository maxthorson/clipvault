//! `organize.py`, the part that uses the database. The rules are in `cv_rules::organize`.

use std::collections::BTreeSet;

use cv_core::Result;

use crate::Storage;

/// (clip id, game, rules) for every finished clip.
pub fn finished(db: &rusqlite::Connection) -> Result<Vec<(i64, String, BTreeSet<String>)>> {
    todo!()
}

/// Creates the automatic folders this library is missing. Returns their ids.
pub fn generate(storage: &Storage) -> Result<Vec<i64>> {
    todo!()
}
