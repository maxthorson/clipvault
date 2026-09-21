from __future__ import annotations

import shutil
from pathlib import Path

from clipvault.domain import JobState, ProviderIdentity
from clipvault.media import FFmpegMedia
from clipvault.providers.base import EmbeddingProvider, TranscriptionProvider, VisionProvider
from clipvault.storage import Storage
from clipvault.synthesis import VISION_PROMPT, VISION_PROMPT_VERSION, synthesize


SYSTEM_IDENTITY = ProviderIdentity("clipvault", "pipeline")


class IndexEngine:
    def __init__(
        self, storage: Storage, media: FFmpegMedia, vision: VisionProvider,
        transcription: TranscriptionProvider, embeddings: EmbeddingProvider,
    ):
        self.storage = storage
        self.media = media
        self.vision = vision
        self.transcription = transcription
        self.embeddings = embeddings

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
            probe = self.media.probe(source)
            self.storage.put_artifact(
                clip_id, "probe", fingerprint, SYSTEM_IDENTITY,
                {"duration": probe.duration, "audio_streams": probe.audio_streams},
            )

            self.storage.transition_job(job_id, JobState.EXTRACTING_FRAMES)
            frames = self.media.extract_frames(source, work_dir / "frames", probe.duration)
            thumbnail = self.media.extract_thumbnail(
                source, self.storage.data_dir / "thumbnails" / f"{clip_id}.jpg", probe.duration
            )

            self.storage.transition_job(job_id, JobState.ANALYZING_VISION)
            evidence = self.vision.analyze(frames, VISION_PROMPT)
            self.storage.put_artifact(
                clip_id, "vision", fingerprint, self.vision.identity,
                evidence.to_dict(), prompt_version=VISION_PROMPT_VERSION,
            )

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

            self.storage.transition_job(job_id, JobState.SYNTHESIZING)
            metadata = synthesize(job["filename"], evidence, transcript_text, probe.duration, str(thumbnail))
            self.storage.put_artifact(clip_id, "synthesis", fingerprint, SYSTEM_IDENTITY, metadata)

            self.storage.transition_job(job_id, JobState.EMBEDDING)
            embedded = self.embeddings.embed([str(metadata["summary"])])
            vector = embedded.vectors[0]
            self.storage.put_artifact(
                clip_id, "embedding", fingerprint, self.embeddings.identity,
                {"dimension": embedded.dimension}, vector=vector,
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
