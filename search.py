"""
search.py
Handles all search modes:
  - Keyword (FTS5): instant, for short/specific queries
  - Semantic: embedding cosine similarity, for natural language
  - Combined: both merged, deduped, and ranked
"""

import numpy as np
import database as db
import ai_analyzer as ai


def is_natural_language(query: str) -> bool:
    """
    Heuristic: if query has 3+ words, treat as natural language
    and run semantic search in addition to FTS.
    """
    return len(query.strip().split()) >= 3


def keyword_search(query: str, limit: int = 30) -> list:
    """Instant FTS5 full-text search."""
    if not query.strip():
        return []
    # Try exact phrase first, fall back to individual terms
    results = db.fts_search(f'"{query}"', limit)
    if not results:
        # Build OR query from individual words
        words   = [w for w in query.split() if len(w) > 1]
        fts_q   = " OR ".join(words)
        results = db.fts_search(fts_q, limit)
    return results


def semantic_search(query: str, limit: int = 20) -> list:
    """
    Embedding-based semantic similarity search.
    Runs on CPU — typically 1-3 seconds for 2000 clips.
    """
    ids, matrix = db.get_all_embeddings()
    if not ids or matrix.size == 0:
        return []

    query_vec = ai.get_embedding(query)
    scores    = ai.cosine_similarity_matrix(query_vec, matrix)

    # Get top results above threshold
    threshold = 0.25
    top_idxs  = np.argsort(scores)[::-1]
    top_ids   = [ids[i] for i in top_idxs if scores[i] >= threshold][:limit]
    top_scores = {ids[i]: float(scores[i]) for i in top_idxs if scores[i] >= threshold}

    clips = db.get_clips_by_ids(top_ids)
    for c in clips:
        c["semantic_score"] = top_scores.get(c["id"], 0.0)

    return clips


def combined_search(query: str, limit: int = 30) -> list:
    """
    Run both FTS and semantic search, merge results.
    FTS hits are prioritized (they score higher in the final ranking).
    """
    if not query.strip():
        return []

    fts_results = keyword_search(query, limit)
    fts_ids     = {c["id"] for c in fts_results}

    all_results = list(fts_results)

    if is_natural_language(query):
        sem_results = semantic_search(query, limit)
        for c in sem_results:
            if c["id"] not in fts_ids:
                all_results.append(c)

    # Deduplicate preserving order
    seen = set()
    final = []
    for c in all_results:
        if c["id"] not in seen:
            seen.add(c["id"])
            final.append(c)

    return final[:limit]
