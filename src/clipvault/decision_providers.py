from __future__ import annotations

import json
import math
import threading
from pathlib import Path
from typing import Any

from clipvault.providers.base import LOADING, EmbeddingProvider
from clipvault.taxonomy import CandidateScore, EvidenceContext, TagDecision, TagDefinition


def evidence_text(context: EvidenceContext, *, max_chars: int = 1200) -> str:
    """Build a bounded head/tail summary that fits Laya's state-token budget."""
    payload: dict[str, Any] = {"game": context.game}
    field_order = (
        "action", "onscreen_text", "scene", "locations", "notable", "tags", "characters"
    )
    for key in field_order:
        clauses = _evidence_clauses(context.fields.get(key, ()))
        if clauses:
            payload[key] = clauses
    while True:
        rendered = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
        if len(rendered) <= max_chars:
            return rendered
        removable = [key for key in reversed(field_order) if len(payload.get(key, ())) > 1]
        if removable:
            key = removable[0]
            values = payload[key]
            del values[len(values) // 2]
            continue
        droppable = [key for key in reversed(field_order) if key in payload]
        if droppable:
            del payload[droppable[0]]
            continue
        # Preserve valid JSON even with an unexpectedly small caller budget.
        payload["game"] = str(payload["game"])[:max(0, max_chars - 11)]
        rendered = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
        return rendered if len(rendered) <= max_chars else "{}"


def _evidence_clauses(values: tuple[str, ...], limit: int = 10) -> list[str]:
    clauses = []
    seen: set[str] = set()
    for value in values:
        for clause in str(value).split("|"):
            cleaned = " ".join(clause.split()).strip()[:120]
            normalized = cleaned.casefold()
            if cleaned and normalized not in seen:
                clauses.append(cleaned)
                seen.add(normalized)
    if len(clauses) <= limit:
        return clauses
    half = limit // 2
    return clauses[:half] + clauses[-(limit - half):]


def candidate_description(candidate: TagDefinition) -> str:
    name = candidate.name.replace("-", " ")
    aliases = ", ".join(candidate.aliases)
    return f"{name}: {aliases}" if aliases else name


class EmbeddingCandidateRetriever:
    """Rank controlled tags using the existing local embedding provider."""

    identity = "bge-candidate-retrieval-v2"

    def __init__(self, embeddings: EmbeddingProvider):
        self.embeddings = embeddings
        self._candidate_cache: dict[tuple[tuple[str, tuple[str, ...]], ...], list[list[float]]] = {}

    def rank(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[CandidateScore]:
        if not candidates:
            return []
        cache_key = tuple((candidate.path, candidate.aliases) for candidate in candidates)
        candidate_vectors = self._candidate_cache.get(cache_key)
        if candidate_vectors is None:
            descriptions = [candidate_description(candidate) for candidate in candidates]
            candidate_vectors = self.embeddings.embed(descriptions).vectors
            self._candidate_cache[cache_key] = candidate_vectors
        query_batch = self.embeddings.embed([evidence_text(context)])
        if not query_batch.vectors:
            return []
        query = query_batch.vectors[0]
        return sorted(
            (
                CandidateScore(
                    path=candidate.path,
                    score=max(0.0, min(1.0, _cosine(query, vector))),
                    provider=self.identity,
                )
                for candidate, vector in zip(candidates, candidate_vectors, strict=False)
            ),
            key=lambda value: value.score,
            reverse=True,
        )


class LayaMLXDecisionProvider:
    """Typed, non-generative decisions through a locally loaded Laya-MLX agent."""

    EXCLUSIVE_FAMILIES = {"perspective", "mode"}

    def __init__(self, model_path: str | Path | None = None, *, agent: Any | None = None):
        if agent is None and model_path is None:
            raise ValueError("model_path is required when no Laya agent is supplied")
        self._model_path = str(model_path) if model_path is not None else None
        self._agent = agent
        self._load_lock = threading.Lock()
        self.identity = "laya-typed-decisions-mlx-v2"

    def _ensure_loaded(self) -> None:
        if self._agent is not None:
            return
        with self._load_lock:
            if self._agent is not None:
                return
            try:
                with LOADING:
                    import laya_mlx as laya
            except ImportError as error:
                raise RuntimeError(
                    "Laya-MLX is not installed; install Clipvault's decision-model extra"
                ) from error
            self._agent = laya.load(self._model_path, dtype="float16")

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
        self._ensure_loaded()
        if family in self.EXCLUSIVE_FAMILIES:
            return self._decide_choice(family, candidates, context)
        questions = {
            candidate.path: {
                "type": "noul",
                "instructions": (
                    f"Does the grounded clip evidence support the tag "
                    f"'{candidate.path}' meaning {candidate_description(candidate)}?"
                ),
            }
            for candidate in candidates
        }
        result = self._agent.predict(evidence_text(context), questions)
        answers = result.get("answers", {}) if isinstance(result, dict) else {}
        decisions = []
        for candidate in candidates:
            confidence = _answer_probability(answers.get(candidate.path))
            if confidence is None:
                continue
            decisions.append(TagDecision(
                path=candidate.path,
                confidence=round(confidence, 4),
                evidence=(f"laya:{candidate.path}",),
                provider=self.identity,
            ))
        return decisions

    def _decide_choice(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
        question_key = f"{family}-choice"
        result = self._agent.predict(evidence_text(context), {
            question_key: {
                "type": "choice",
                "instructions": f"Which {family} tag is best supported by the grounded evidence?",
                "criteria": {
                    candidate.path: candidate_description(candidate)
                    for candidate in candidates
                },
            }
        })
        answers = result.get("answers", {}) if isinstance(result, dict) else {}
        answer = answers.get(question_key, {})
        probabilities = answer.get("probabilities", {}) if isinstance(answer, dict) else {}
        return [
            TagDecision(
                path=candidate.path,
                confidence=round(max(0.0, min(1.0, float(probabilities[candidate.path]))), 4),
                evidence=(f"laya-choice:{candidate.path}",),
                provider=self.identity,
            )
            for candidate in candidates
            if isinstance(probabilities.get(candidate.path), (int, float))
        ]


class GLiClassDecisionProvider:
    """Dynamic multi-label classification using a local GLiClass checkpoint."""

    def __init__(
        self,
        model_path: str | Path | None = None,
        *,
        pipeline: Any | None = None,
        device: str = "mps",
    ):
        if pipeline is None and model_path is None:
            raise ValueError("model_path is required when no GLiClass pipeline is supplied")
        self._model_path = str(model_path) if model_path is not None else None
        self._device = device
        self._pipeline = pipeline
        self._load_lock = threading.Lock()
        self.identity = "gliclass-local-v2"

    def _ensure_loaded(self) -> None:
        if self._pipeline is not None:
            return
        with self._load_lock:
            if self._pipeline is not None:
                return
            try:
                with LOADING:
                    from gliclass import GLiClassModel, ZeroShotClassificationPipeline
                    from transformers import AutoTokenizer
            except ImportError as error:
                raise RuntimeError(
                    "GLiClass is not installed; install Clipvault's decision-model extra"
                ) from error
            model = GLiClassModel.from_pretrained(self._model_path, local_files_only=True)
            tokenizer = AutoTokenizer.from_pretrained(self._model_path, local_files_only=True)
            self._pipeline = ZeroShotClassificationPipeline(
                model, tokenizer, classification_type="multi-label", device=self._device
            )

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
        self._ensure_loaded()
        labels = [candidate.path for candidate in candidates]
        output = self._pipeline(evidence_text(context), labels, threshold=0.0)
        rows = output[0] if output and isinstance(output[0], list) else output
        scores = {
            str(row.get("label")): float(row.get("score", 0.0))
            for row in rows or []
            if isinstance(row, dict)
        }
        return [
            TagDecision(
                path=candidate.path,
                confidence=round(scores[candidate.path], 4),
                evidence=(f"gliclass:{candidate.path}",),
                provider=self.identity,
            )
            for candidate in candidates
            if candidate.path in scores
        ]


def _answer_probability(answer: Any) -> float | None:
    if isinstance(answer, (int, float)):
        return max(0.0, min(1.0, float(answer)))
    if not isinstance(answer, dict):
        return None
    for key in ("noul", "probability", "confidence", "score"):
        value = answer.get(key)
        if isinstance(value, (int, float)):
            return max(0.0, min(1.0, float(value)))
    return None


def _cosine(left: list[float], right: list[float]) -> float:
    if len(left) != len(right) or not left:
        return 0.0
    numerator = sum(a * b for a, b in zip(left, right, strict=False))
    left_norm = math.sqrt(sum(value * value for value in left))
    right_norm = math.sqrt(sum(value * value for value in right))
    if not left_norm or not right_norm:
        return 0.0
    return numerator / (left_norm * right_norm)
