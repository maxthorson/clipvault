from __future__ import annotations

from dataclasses import asdict, dataclass, field
from enum import StrEnum
from typing import Any


class JobState(StrEnum):
    DISCOVERED = "discovered"
    WAITING_FOR_STABLE_FILE = "waiting_for_stable_file"
    QUEUED = "queued"
    PROBING = "probing"
    EXTRACTING_FRAMES = "extracting_frames"
    ANALYZING_VISION = "analyzing_vision"
    EXTRACTING_AUDIO = "extracting_audio"
    TRANSCRIBING = "transcribing"
    SYNTHESIZING = "synthesizing"
    EMBEDDING = "embedding"
    COMPLETE = "complete"
    CANCELLED = "cancelled"
    FAILED_RETRYABLE = "failed_retryable"
    FAILED_TERMINAL = "failed_terminal"
    UNAVAILABLE = "unavailable"


TERMINAL_STATES = {
    JobState.COMPLETE,
    JobState.CANCELLED,
    JobState.FAILED_TERMINAL,
    JobState.UNAVAILABLE,
}


@dataclass(slots=True)
class ProviderIdentity:
    provider: str
    model_id: str
    model_revision: str = ""
    quantization: str = ""


@dataclass(slots=True)
class ClipEvidence:
    game: str = "Unknown"
    scene: str = ""
    action: str = ""
    characters: list[str] = field(default_factory=list)
    locations: list[str] = field(default_factory=list)
    onscreen_text: list[str] = field(default_factory=list)
    notable: list[str] = field(default_factory=list)
    tags: list[str] = field(default_factory=list)
    raw: str = ""

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)


@dataclass(slots=True)
class Transcript:
    text: str
    language: str = "en"
    segments: list[dict[str, Any]] = field(default_factory=list)


@dataclass(slots=True)
class EmbeddingBatch:
    vectors: list[list[float]]
    dimension: int


@dataclass(slots=True)
class ProbeResult:
    duration: float
    audio_streams: int
    recording: dict[str, Any] = field(default_factory=dict)
