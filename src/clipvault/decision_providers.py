from __future__ import annotations

import json
import math
from pathlib import Path
from typing import Any

from clipvault.providers.base import EmbeddingProvider
from clipvault.taxonomy import CandidateScore, EvidenceContext, TagDecision, TagDefinition


def evidence_text(context: EvidenceContext) -> str:
    """Serialize only grounded clip evidence for local decision models."""
    payload: dict[str, Any] = {"game": context.game}
    payload.update({key: list(values) for key, values in context.fields.items() if values})
    return json.dumps(payload, ensure_ascii=False, separators=(",", ":"))


def candidate_description(candidate: TagDefinition) -> str:
    name = candidate.name.replace("-", " ")
    aliases = ", ".join(candidate.aliases)
    return f"{name}: {aliases}" if aliases else name


class EmbeddingCandidateRetriever:
    """Rank controlled tags using the existing local embedding provider."""

    identity = "bge-candidate-retrieval-v1"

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

    def __init__(self, model_path: str | Path | None = None, *, agent: Any | None = None):
        if agent is None:
            if model_path is None:
                raise ValueError("model_path is required when no Laya agent is supplied")
            try:
                import laya_mlx as laya
            except ImportError as error:
                raise RuntimeError(
                    "Laya-MLX is not installed; install ClipVault's decision-model extra"
                ) from error
            agent = laya.load(str(model_path), dtype="float16")
        self._agent = agent
        self.identity = "laya-mlx-local-v1"

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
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
            if confidence is None or confidence < candidate.minimum_confidence:
                continue
            decisions.append(TagDecision(
                path=candidate.path,
                confidence=round(confidence, 4),
                evidence=(f"laya:{candidate.path}",),
                provider=self.identity,
            ))
        return decisions


class GLiClassDecisionProvider:
    """Dynamic multi-label classification using a local GLiClass checkpoint."""

    def __init__(
        self,
        model_path: str | Path | None = None,
        *,
        pipeline: Any | None = None,
        device: str = "mps",
    ):
        if pipeline is None:
            if model_path is None:
                raise ValueError("model_path is required when no GLiClass pipeline is supplied")
            try:
                from gliclass import GLiClassModel, ZeroShotClassificationPipeline
                from transformers import AutoTokenizer
            except ImportError as error:
                raise RuntimeError(
                    "GLiClass is not installed; install ClipVault's decision-model extra"
                ) from error
            model = GLiClassModel.from_pretrained(str(model_path), local_files_only=True)
            tokenizer = AutoTokenizer.from_pretrained(str(model_path), local_files_only=True)
            pipeline = ZeroShotClassificationPipeline(
                model, tokenizer, classification_type="multi-label", device=device
            )
        self._pipeline = pipeline
        self.identity = "gliclass-local-v1"

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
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
            if scores.get(candidate.path, 0.0) >= candidate.minimum_confidence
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
