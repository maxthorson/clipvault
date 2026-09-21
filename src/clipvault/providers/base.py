from __future__ import annotations

from pathlib import Path
from typing import Protocol

from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity, Transcript


class VisionProvider(Protocol):
    identity: ProviderIdentity

    def analyze(self, images: list[Path], prompt: str) -> ClipEvidence: ...


class TranscriptionProvider(Protocol):
    identity: ProviderIdentity

    def transcribe(self, audio: Path, language: str = "en") -> Transcript: ...


class EmbeddingProvider(Protocol):
    identity: ProviderIdentity

    def embed(self, texts: list[str]) -> EmbeddingBatch: ...
