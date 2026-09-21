from __future__ import annotations

import shutil
import struct
from pathlib import Path
from typing import Any, Callable

from clipvault.domain import ClipEvidence, JobState, ProbeResult, ProviderIdentity
from clipvault.media import FFmpegMedia, TIMELINE_SAMPLE_INTERVAL_SECONDS
from clipvault.providers.base import EmbeddingProvider, TranscriptionProvider, VisionProvider
from clipvault.storage import Storage
from clipvault.synthesis import (
    VISION_PROMPT,
    VISION_PROMPT_VERSION,
    game_from_filename,
    merge_clip_evidence,
    synthesize,
)
from clipvault.taxonomy import TaxonomyEngine


SYSTEM_IDENTITY = ProviderIdentity("clipvault", "pipeline")
VISION_CHUNK_SIZE = 6
SYNTHESIS_VERSION = "synthesis-v2-upstream-aware"


def _artifact_matches(artifact: dict | None, fingerprint: str, identity: ProviderIdentity, prompt: str = "") -> bool:
    return bool(
        artifact
        and artifact["input_fingerprint"] == fingerprint
        and artifact["provider"] == identity.provider
        and artifact["model_id"] == identity.model_id
        and artifact["model_revision"] == identity.model_revision
        and artifact["quantization"] == identity.quantization
        and artifact["prompt_version"] == prompt
    )


def _synthesis_checkpoint_version(
    vision: ProviderIdentity, transcription: ProviderIdentity, taxonomy_version: str
) -> str:
    return "|".join((
        SYNTHESIS_VERSION,
        VISION_PROMPT_VERSION,
        vision.provider,
        vision.model_id,
        vision.model_revision,
        transcription.provider,
        transcription.model_id,
        transcription.model_revision,
        taxonomy_version,
    ))


class IndexEngine:
    def __init__(
        self, storage: Storage, media: FFmpegMedia, vision: VisionProvider,
        transcription: TranscriptionProvider, embeddings: EmbeddingProvider,
        taxonomy: TaxonomyEngine | None = None,
        shadow_taxonomies: tuple[TaxonomyEngine, ...] = (),
        progress: Callable[[dict[str, Any]], None] | None = None,
    ):
        self.storage = storage
        self.media = media
        self.vision = vision
        self.transcription = transcription
        self.embeddings = embeddings
        self.taxonomy = taxonomy or TaxonomyEngine()
        self.shadow_taxonomies = shadow_taxonomies
        self.progress = progress or (lambda _event: None)

    def run_job(self, job_id: int) -> dict:
        job = self.storage.get_job(job_id)
        if not job:
            raise KeyError(f"unknown job {job_id}")
        source = Path(job["filepath"])
        clip_id = job["clip_id"]
        fingerprint = job["fingerprint"]
        work_dir = self.storage.data_dir / "temp" / f"job-{job_id}"
        try:
            if not source.exists():
                self.storage.transition_job(job_id, JobState.UNAVAILABLE, error_code="source_missing", error_message=str(source))
                return self.storage.get_job(job_id)

            self.storage.transition_job(job_id, JobState.PROBING, increment_attempt=True)
            probe_artifact = self.storage.get_artifact(clip_id, "probe")
            if _artifact_matches(probe_artifact, fingerprint, SYSTEM_IDENTITY):
                probe_payload = probe_artifact["payload"]
                probe = ProbeResult(
                    duration=float(probe_payload["duration"]),
                    audio_streams=int(probe_payload["audio_streams"]),
                )
            else:
                probe = self.media.probe(source)
                self.storage.put_artifact(
                    clip_id, "probe", fingerprint, SYSTEM_IDENTITY,
                    {"duration": probe.duration, "audio_streams": probe.audio_streams},
                )

            thumbnail = self.storage.data_dir / "thumbnails" / f"{clip_id}.jpg"
            known_game = game_from_filename(job["filename"])
            vision_artifact = self.storage.get_artifact(clip_id, "vision")
            if _artifact_matches(vision_artifact, fingerprint, self.vision.identity, VISION_PROMPT_VERSION):
                evidence_payload = vision_artifact["payload"]
                evidence = ClipEvidence(**{
                    key: evidence_payload[key]
                    for key in ClipEvidence.__dataclass_fields__
                    if key in evidence_payload
                })
            else:
                self.storage.transition_job(job_id, JobState.EXTRACTING_FRAMES)
                frames = self.media.extract_frames(source, work_dir / "frames", probe.duration)
                thumbnail = self.media.extract_thumbnail(source, thumbnail, probe.duration)
                self.storage.transition_job(job_id, JobState.ANALYZING_VISION)
                groups = [
                    frames[index : index + VISION_CHUNK_SIZE]
                    for index in range(0, len(frames), VISION_CHUNK_SIZE)
                ]
                segment_evidence = []
                for index, group in enumerate(groups, start=1):
                    segment_evidence.append(self.vision.analyze(
                        group,
                        f"{VISION_PROMPT}\nFilename game context: {known_game}. "
                        f"Use that game value or Unknown; do not substitute another title. "
                        f"Segment {index} of {len(groups)}; preserve chronology.",
                    ))
                    self.progress({
                        "phase": "visionSegment",
                        "jobId": job_id,
                        "completed": index,
                        "total": len(groups),
                        "sampleCount": len(frames),
                    })
                evidence = merge_clip_evidence(segment_evidence)
                self.storage.put_artifact(
                    clip_id, "vision", fingerprint, self.vision.identity,
                    {
                        **evidence.to_dict(),
                        "timeline_sample_interval_seconds": TIMELINE_SAMPLE_INTERVAL_SECONDS,
                        "sample_count": len(frames),
                        "segment_count": len(groups),
                    },
                    prompt_version=VISION_PROMPT_VERSION,
                )

            transcript_artifact = self.storage.get_artifact(clip_id, "transcript")
            if _artifact_matches(transcript_artifact, fingerprint, self.transcription.identity):
                transcript_text = str(transcript_artifact["payload"]["text"])
            else:
                self.storage.transition_job(job_id, JobState.EXTRACTING_AUDIO)
                audio_paths = self.media.extract_audio(source, work_dir / "audio", probe.audio_streams)
                self.storage.transition_job(job_id, JobState.TRANSCRIBING)
                transcripts = [self.transcription.transcribe(path, "en") for path in audio_paths]
                seen: set[str] = set()
                text_parts = []
                for transcript in transcripts:
                    cleaned = transcript.text.strip()
                    if cleaned and cleaned.casefold() not in seen:
                        seen.add(cleaned.casefold())
                        text_parts.append(cleaned)
                transcript_text = " | ".join(text_parts)
                self.storage.put_artifact(
                    clip_id, "transcript", fingerprint, self.transcription.identity,
                    {"text": transcript_text, "tracks": len(audio_paths), "language": "en"},
                )

            taxonomy_game = known_game if known_game != "Unknown" else evidence.game
            taxonomy_result = self.taxonomy.classify(evidence, taxonomy_game)
            taxonomy_payload = taxonomy_result.to_dict()
            taxonomy_identity = ProviderIdentity(
                "clipvault-taxonomy", self.taxonomy.decision_provider.identity
            )
            self.storage.register_taxonomy(self.taxonomy.version, self.taxonomy.definition())
            self.storage.replace_tag_assignments(
                clip_id, self.taxonomy.version, taxonomy_payload["assignments"]
            )
            self.storage.record_tag_proposals(
                clip_id, self.taxonomy.version, taxonomy_payload["proposals"]
            )
            self.storage.put_artifact(
                clip_id, "taxonomy", fingerprint, taxonomy_identity, taxonomy_payload,
                prompt_version=self.taxonomy.version,
            )
            for shadow in self.shadow_taxonomies:
                try:
                    shadow_result = shadow.classify(evidence, taxonomy_game)
                    shadow_payload = shadow_result.to_dict()
                    shadow_identity = ProviderIdentity(
                        "clipvault-taxonomy-shadow", shadow.decision_provider.identity
                    )
                    self.storage.register_taxonomy(shadow.version, shadow.definition())
                    self.storage.replace_tag_assignments(
                        clip_id, shadow.version, shadow_payload["assignments"]
                    )
                    self.storage.record_tag_proposals(
                        clip_id, shadow.version, shadow_payload["proposals"]
                    )
                    self.storage.put_artifact(
                        clip_id, "taxonomy-shadow", fingerprint, shadow_identity,
                        shadow_payload, prompt_version=shadow.version,
                    )
                    self.progress({
                        "phase": "taxonomyShadow",
                        "jobId": job_id,
                        "version": shadow.version,
                        "assignmentCount": len(shadow_result.assignments),
                        "reviewCount": len(shadow_result.reviews),
                    })
                except Exception as error:
                    # Shadow evaluation must never make an otherwise healthy
                    # indexing job fail or alter the active controlled tags.
                    self.progress({
                        "phase": "taxonomyShadowFailed",
                        "jobId": job_id,
                        "version": shadow.version,
                        "error": type(error).__name__,
                        "message": str(error),
                    })

            synthesis_checkpoint = _synthesis_checkpoint_version(
                self.vision.identity, self.transcription.identity, self.taxonomy.version
            )
            synthesis_artifact = self.storage.get_artifact(clip_id, "synthesis")
            if _artifact_matches(
                synthesis_artifact, fingerprint, SYSTEM_IDENTITY, synthesis_checkpoint
            ):
                metadata = synthesis_artifact["payload"]
            else:
                self.storage.transition_job(job_id, JobState.SYNTHESIZING)
                if not thumbnail.exists():
                    thumbnail = self.media.extract_thumbnail(source, thumbnail, probe.duration)
                metadata = synthesize(
                    job["filename"], evidence, transcript_text, probe.duration, str(thumbnail),
                    governed_tags=taxonomy_result.tags,
                )
                self.storage.put_artifact(
                    clip_id, "synthesis", fingerprint, SYSTEM_IDENTITY, metadata,
                    prompt_version=synthesis_checkpoint,
                )

            self.storage.transition_job(job_id, JobState.EMBEDDING)
            embedding_artifact = self.storage.get_artifact(clip_id, "embedding")
            if _artifact_matches(
                embedding_artifact, fingerprint, self.embeddings.identity, synthesis_checkpoint
            ):
                dimension = int(embedding_artifact["dimension"])
                vector = list(struct.unpack(f"<{dimension}f", embedding_artifact["vector"]))
            else:
                embedded = self.embeddings.embed([str(metadata["summary"])])
                vector = embedded.vectors[0]
                self.storage.put_artifact(
                    clip_id, "embedding", fingerprint, self.embeddings.identity,
                    {"dimension": embedded.dimension},
                    prompt_version=synthesis_checkpoint,
                    vector=vector,
                )
            self.storage.complete_clip(clip_id, metadata, vector)
            self.storage.transition_job(job_id, JobState.COMPLETE)
            return self.storage.get_job(job_id)
        except Exception as error:
            self.storage.transition_job(
                job_id, JobState.FAILED_RETRYABLE,
                error_code=type(error).__name__, error_message=str(error),
            )
            return self.storage.get_job(job_id)
        finally:
            if work_dir.exists():
                shutil.rmtree(work_dir, ignore_errors=True)

    def run_queued(self) -> list[dict]:
        jobs = self.storage.list_jobs([JobState.QUEUED, JobState.FAILED_RETRYABLE])
        return [self.run_job(job["id"]) for job in jobs]
