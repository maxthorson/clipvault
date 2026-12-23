//! `search.py`: keyword and meaning search in one ranked list.

use cv_core::{EmbeddingProvider, Object, Result};

use crate::Storage;

/// The clips, and a warning if only keywords could be used. Python keeps the warning in
/// `SearchService.warning`. Its default limit is 30.
pub fn search(
    storage: &Storage,
    embeddings: Option<&dyn EmbeddingProvider>,
    query: &str,
    limit: usize,
) -> Result<(Vec<Object>, String)> {
    todo!()
}
