from __future__ import annotations

import threading
from pathlib import Path
from typing import Protocol

from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity, Transcript

# Hold this while importing a model library. Several of them share transformers, and two
# threads that import it for the first time together break it: a search made as a scan
# starts then fails the clip.
LOADING = threading.RLock()


def no_event(kind: str, **facts: object) -> None:
    """Default for a provider's on_event hook.

    Providers report loaded, unloaded, repaired, truncated, ignored and noise with
    plain numbers. Never pass model output, speech or paths to it.
    """


class VisionProvider(Protocol):
    identity: ProviderIdentity

    def analyze(self, images: list[Path], prompt: str) -> ClipEvidence: ...


class TranscriptionProvider(Protocol):
    identity: ProviderIdentity

    def transcribe(self, audio: Path, language: str = "en") -> Transcript: ...


class EmbeddingProvider(Protocol):
    identity: ProviderIdentity

    def embed(self, texts: list[str]) -> EmbeddingBatch: ...
