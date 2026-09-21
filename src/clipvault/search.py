from __future__ import annotations

import math

from clipvault.providers.base import EmbeddingProvider
from clipvault.storage import Storage


def _cosine(left: list[float], right: list[float]) -> float:
    if len(left) != len(right) or not left:
        return -1.0
    numerator = sum(a * b for a, b in zip(left, right))
    left_norm = math.sqrt(sum(value * value for value in left))
    right_norm = math.sqrt(sum(value * value for value in right))
    return numerator / (left_norm * right_norm) if left_norm and right_norm else -1.0


class SearchService:
    def __init__(self, storage: Storage, embeddings: EmbeddingProvider):
        self.storage = storage
        self.embedding_provider = embeddings

    def search(self, query: str, limit: int = 30) -> list[dict]:
        query = query.strip()
        if not query:
            return []
        fts = self.storage.fts_search(query, 50)
        query_vector = self.embedding_provider.embed([query]).vectors[0]
        semantic = sorted(
            ((clip_id, _cosine(query_vector, vector)) for clip_id, vector in self.storage.embeddings()),
            key=lambda item: item[1], reverse=True,
        )[:50]

        scores: dict[int, float] = {}
        explanations: dict[int, set[str]] = {}
        for rank, clip in enumerate(fts, start=1):
            scores[clip["id"]] = scores.get(clip["id"], 0) + 1 / (60 + rank)
            explanations.setdefault(clip["id"], set()).add("keyword")
        for rank, (clip_id, _) in enumerate(semantic, start=1):
            scores[clip_id] = scores.get(clip_id, 0) + 1 / (60 + rank)
            explanations.setdefault(clip_id, set()).add("semantic")
        ids = sorted(scores, key=scores.get, reverse=True)[:limit]
        clips = self.storage.clips_by_ids(ids)
        for clip in clips:
            clip["search_score"] = scores[clip["id"]]
            clip["matched_by"] = sorted(explanations[clip["id"]])
        return clips
