from __future__ import annotations

import math
import re

from clipvault.providers.base import EmbeddingProvider
from clipvault.storage import Storage
from clipvault.filters import filtered


def _cosine(left: list[float], right: list[float]) -> float:
    if len(left) != len(right) or not left:
        return -1.0
    numerator = sum(a * b for a, b in zip(left, right))
    left_norm = math.sqrt(sum(value * value for value in left))
    right_norm = math.sqrt(sum(value * value for value in right))
    return numerator / (left_norm * right_norm) if left_norm and right_norm else -1.0


_FILLER = set("a an the this that show me find my clip clips of for in on to at and with then where which from it is".split())
_FIELDS = ("game", "filename", "tags", "onscreen_text", "notable", "transcript",
           "summary", "characters", "locations")


def _words(text: str) -> list[str]:
    return re.findall(r"[^\W_]+", text.casefold())


def _phrase(text: str, phrase: str) -> bool:
    return f" {phrase} " in f" {' '.join(_words(text))} "


class SearchService:
    def __init__(self, storage: Storage, embeddings: EmbeddingProvider | None):
        self.storage = storage
        self.embedding_provider = embeddings
        self.warning = ""

    def search(self, query: str, limit: int = 30) -> list[dict]:
        self.warning = ""
        query = query.strip()
        words = _words(query)
        if not words or limit <= 0:
            return []
        phrase = " ".join(words)
        exact = len(query) > 1 and (query[0], query[-1]) in {('"', '"'), ("“", "”")}
        if not exact:
            results = filtered(self.storage, query, limit)
            if results is not None:
                return results
        terms = list(dict.fromkeys(w for w in words if w not in _FILLER)) or words
        # Quoted phrases are literal, including common words in spoken dialogue.
        hits = self.storage.fts_search(phrase if exact else " ".join(terms[:48]),
                                       max(100, limit), phrase=exact)
        lexical = {row["id"]: rank for rank, row in enumerate(hits)}
        similarities = {}
        if not exact and self.embedding_provider is not None:
            try:
                vector = self.embedding_provider.embed([query]).vectors[0]
            except (ImportError, RuntimeError, OSError, ValueError) as exc:
                # Keep the full-text index usable on machines without Metal.
                self.warning = f"Keyword search only. {exc}"
            else:
                similarities = {i: _cosine(vector, v) for i, v in self.storage.embeddings()}
        # A nearest neighbour always exists, even for nonsense. Require strong
        # independent evidence before adding a semantic-only match.
        extra = []
        if len(terms) > 1:
            extra = [i for i, score in sorted(similarities.items(), key=lambda v: -v[1])
                     if i not in lexical and score >= (0.66 if len(terms) == 2 else 0.60)][:max(50, limit)]
        candidates = hits + self.storage.clips_by_ids(extra)
        results = []
        for row in candidates:
            key = row["id"]
            sources = [row[field] for field in _FIELDS]
            tokens = set(_words(" ".join(sources)))
            coverage = sum(t in tokens for t in terms) / len(terms)
            spoken = _phrase(row["transcript"], phrase)
            literal = spoken or any(_phrase(field, phrase) for field in sources)
            if exact and not literal:
                continue
            if (not literal and len(terms) > 1 and coverage < 0.5
                    and key in similarities and similarities[key] < 0.56):
                continue
            score = 0.0
            matched = []
            if key in lexical:
                matched.append("keyword")
                score += 0.18 / (1 + lexical[key] / 8) + 0.11 * coverage
                if literal:
                    score += 0.5 if spoken and len(words) > 1 else 0.35
            if key in similarities:
                matched.append("semantic")
                score += 3.0 * max(0, similarities[key] - 0.49)
            # Prefer explicit UI labels and confirmed event tags over incidental words.
            evidence = set(_words(" ".join(row[k] for k in ("notable", "tags", "onscreen_text"))))
            score += 0.08 * sum(term in evidence for term in terms)
            row.update(search_score=score, matched_by=matched, matched_speech=spoken)
            results.append(row)
        return self.storage.with_highlights(sorted(results, key=lambda row: -row["search_score"])[:limit])
