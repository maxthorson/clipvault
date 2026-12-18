from __future__ import annotations

import hashlib
import math
from pathlib import Path

from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity, Transcript


class FakeVisionProvider:
    identity = ProviderIdentity("fake", "fake-vision-v1")

    def analyze(self, images: list[Path], prompt: str) -> ClipEvidence:
        return ClipEvidence(scene=f"{len(images)} sampled frames", tags=["test-clip"])


class FakeTranscriptionProvider:
    identity = ProviderIdentity("fake", "fake-whisper-v1")

    def transcribe(self, audio: Path, language: str = "en") -> Transcript:
        text = f"transcript for {audio.stem}"
        return Transcript(
            text=text,
            language=language,
            segments=[{"start": 0.5, "end": 2.0, "text": text}],
        )


class FakeEmbeddingProvider:
    identity = ProviderIdentity("fake", "fake-embedding-v1")

    def __init__(self, dimension: int = 8):
        self.dimension = dimension

    def embed(self, texts: list[str]) -> EmbeddingBatch:
        vectors = []
        for value in texts:
            digest = hashlib.sha256(value.encode("utf-8")).digest()
            vector = [float(digest[i]) - 127.5 for i in range(self.dimension)]
            norm = math.sqrt(sum(v * v for v in vector)) or 1.0
            vectors.append([v / norm for v in vector])
        return EmbeddingBatch(vectors=vectors, dimension=self.dimension)
