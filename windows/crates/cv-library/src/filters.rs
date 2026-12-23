//! `filters.py`: answers searches that stored facts settle, such as "valorant aces last week".

use cv_core::{Object, Result};

use crate::Storage;

/// The matching clips, or None if the query needs the text search.
pub fn filtered(storage: &Storage, query: &str, limit: usize) -> Result<Option<Vec<Object>>> {
    todo!()
}
