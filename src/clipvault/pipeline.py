from __future__ import annotations

import hashlib
import subprocess
from clipvault import activity, games, hud, places, recorders, speech
import json
import shutil
import struct
from pathlib import Path
from typing import Any, Callable

from clipvault.domain import ClipEvidence, JobState, ProbeResult, ProviderIdentity
from clipvault.media import FFmpegMedia, MediaError, TIMELINE_SAMPLE_INTERVAL_SECONDS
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
SYNTHESIS_VERSION = "synthesis-v7-context"
PROBE_VERSION = "media-v3:"


class IndexingCancelled(Exception):
    """Cooperative stop requested at a durable pipeline boundary."""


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


def _hud_text_matches(artifact: dict | None, fingerprint: str, game: str) -> bool:
    """Whether the on-screen text already read from this file can be used again."""
    return bool(
        artifact
        and artifact["input_fingerprint"] == fingerprint
        and str(artifact["prompt_version"]).startswith(f"{hud.VERSION}:{places.VERSION}:")
        and artifact["payload"].get("ocr")
        and artifact["payload"].get("raw")
        and artifact["payload"].get("game") == game.casefold()
    )


def _synthesis_checkpoint_version(
    vision: ProviderIdentity, transcription: ProviderIdentity, taxonomy_checkpoint: str,
    vision_checkpoint: str,
) -> str:
    return "|".join((
        SYNTHESIS_VERSION,
        vision_checkpoint,
        vision.provider,
        vision.model_id,
        vision.model_revision,
        transcription.provider,
        transcription.model_id,
        transcription.model_revision,
        taxonomy_checkpoint,
    ))


def _vision_checkpoint_version(
    known_game: str, chunk_size: int, frame_width: int | str
) -> str:
    return "|".join((
        VISION_PROMPT_VERSION,
        f"game={known_game.casefold()}",
        f"chunk={chunk_size}",
        f"sample-interval={TIMELINE_SAMPLE_INTERVAL_SECONDS}",
        f"frame-width={frame_width}",
    ))


def _earlier_game_stands(artifact: dict | None, fingerprint: str, identity: ProviderIdentity,
                         suffix: str, label: str) -> tuple[bool, bool]:
    """Whether an older identification is of the same footage, and whether it can be kept."""
    for older in games.COMPATIBLE:
        # The oldest versions did not mark the label.
        prompts = {older + suffix, older + suffix + label} if older != "game-id-v2" else {older + suffix}
        if any(_artifact_matches(artifact, fingerprint, identity, prompt) for prompt in prompts):
            return True, (artifact["prompt_version"] == older + suffix + label or older == "game-id-v2"
                          ) and games.settled(artifact["payload"], older)
    return False, False


def _taxonomy_checkpoint_version(
    taxonomy: TaxonomyEngine,
    vision: ProviderIdentity,
    vision_checkpoint: str,
    game: str,
) -> str:
    definition = json.dumps(taxonomy.definition(), sort_keys=True, separators=(",", ":"))
    definition_hash = hashlib.sha256(definition.encode("utf-8")).hexdigest()[:16]
    return "|".join((
        taxonomy.version,
        taxonomy.decision_provider.identity,
        taxonomy.novelty_provider.identity,
        f"definition={definition_hash}",
        f"game={game.casefold()}",
        vision_checkpoint,
        vision.provider,
        vision.model_id,
        vision.model_revision,
    ))


def _evidence_from_payload(payload: dict[str, Any]) -> ClipEvidence:
    return ClipEvidence(**{
        key: payload[key]
        for key in ClipEvidence.__dataclass_fields__
        if key in payload
    })


def _visual_moment(evidence: ClipEvidence, start: float, end: float) -> dict[str, Any]:
    title = (
        next((value for value in evidence.notable if value.strip()), "")
        or evidence.action.strip()
        or evidence.scene.strip()
        or "Visual moment"
    )
    return {
        "start": round(start, 3),
        "end": round(end, 3),
        "title": title,
        "kind": "visual",
    }


def _transcript_segments(transcripts: list) -> list[dict[str, Any]]:
    segments = [
        {"start": round(value["start"], 3), "end": round(value["end"], 3), "text": value["text"], "track": track}
        for track, transcript in enumerate(transcripts) for value in transcript.segments
    ]
    return sorted(segments, key=lambda value: (value["start"], value["track"], value["end"]))


class IndexEngine:
    def __init__(
        self, storage: Storage, media: FFmpegMedia, vision: VisionProvider,
        transcription: TranscriptionProvider, embeddings: EmbeddingProvider,
        taxonomy: TaxonomyEngine | None = None,
        shadow_taxonomies: tuple[TaxonomyEngine, ...] = (),
        progress: Callable[[dict[str, Any]], None] | None = None,
        vision_chunk_size: int = VISION_CHUNK_SIZE,
        should_cancel: Callable[[], bool] | None = None,
        log: Any = None,
    ):
        if vision_chunk_size < 1:
            raise ValueError("vision_chunk_size must be positive")
        self.storage = storage
        self.media = media
        self.vision = vision
        self.transcription = transcription
        self.embeddings = embeddings
        self.taxonomy = taxonomy or TaxonomyEngine()
        self.shadow_taxonomies = shadow_taxonomies
        self.progress = progress or (lambda _event: None)
        self.vision_chunk_size = vision_chunk_size
        self.should_cancel = should_cancel or (lambda: False)
        self.log = log

    def _check_cancel(self) -> None:
        if self.should_cancel():
            raise IndexingCancelled("indexing cancelled by user")

    def _transition_job(
        self, job_id: int, state: JobState, *, error_code: str = "",
        error_message: str = "", increment_attempt: bool = False,
    ) -> None:
        self.storage.transition_job(
            job_id, state, error_code=error_code, error_message=error_message,
            increment_attempt=increment_attempt,
        )
        self.progress({"phase": "jobStage", "jobId": job_id, "state": state.value})

    def _stills(self, source: Path, folder: Path, frames: list[Path]):
        """Full-size versions of some of the sampled frames, for games.identify."""
        def stills(chosen):
            times = [frames.index(path) * TIMELINE_SAMPLE_INTERVAL_SECONDS for path in chosen]
            try:
                return self.media.extract_stills(source, folder, times)
            except MediaError:
                return []  # The clip was readable a moment ago. Its game stays unknown.
        return stills

    def run_job(self, job_id: int) -> dict:
        job = self.storage.get_job(job_id)
        if not job:
            raise KeyError(f"unknown job {job_id}")
        source = Path(job["filepath"])
        clip_id = job["clip_id"]
        fingerprint = job["fingerprint"]
        work_dir = self.storage.data_dir / "temp" / f"job-{job_id}"
        run = activity.Run(self.storage, job, self.log)
        try:
            if not source.exists():
                self._transition_job(
                    job_id, JobState.UNAVAILABLE,
                    error_code="source_missing", error_message=str(source),
                )
                run.missing()
                return self.storage.get_job(job_id)

            self._transition_job(job_id, JobState.PROBING, increment_attempt=True)
            run.enter("probing")
            self._check_cancel()
            probe_artifact = self.storage.get_artifact(clip_id, "probe")
            # Recorder support changed how other apps' files are read. SteelSeries
            # files read the same, so their older results stand.
            if (_artifact_matches(probe_artifact, fingerprint, SYSTEM_IDENTITY, PROBE_VERSION + source.name)
                    or (_artifact_matches(probe_artifact, fingerprint, SYSTEM_IDENTITY, "media-v2:" + source.name)
                        and probe_artifact["payload"]["recording"].get("media", {}).get("recorder")
                        == "SteelSeries Moments")):
                probe_payload = probe_artifact["payload"]
                probe = ProbeResult(
                    duration=float(probe_payload["duration"]),
                    audio_streams=int(probe_payload["audio_streams"]),
                    recording=probe_payload["recording"],
                )
            else:
                run.work()
                probe = self.media.probe(source)
                self.storage.put_artifact(
                    clip_id, "probe", fingerprint, SYSTEM_IDENTITY,
                    {"duration": probe.duration, "audio_streams": probe.audio_streams,
                     "recording": probe.recording}, prompt_version=PROBE_VERSION + source.name,
                )

            thumbnail = self.storage.thumbnail_file(clip_id)
            if not thumbnail.exists():
                # First, so that the clip has a picture even if a later stage fails.
                # A clip without one is still worth finding, so this never stops it.
                try:
                    self.media.extract_thumbnail(source, thumbnail, probe.duration)
                except (MediaError, OSError) as error:
                    run.no_picture(error)
            known_game = game_from_filename(job["filename"])
            unnamed = False
            frames = None
            if isinstance(self.media, FFmpegMedia):
                run.enter("game")
                suffix = f":{source.name}:{self.media.frame_width}"
                label = games.label_key(source.name, probe.recording)
                version = games.VERSION + suffix + label
                cached_game = self.storage.get_artifact(clip_id, "game-identification")
                earlier, stands = _earlier_game_stands(
                    cached_game, fingerprint, self.vision.identity, suffix, label)
                if _artifact_matches(cached_game, fingerprint, self.vision.identity, version) or stands:
                    identification = cached_game["payload"]
                else:
                    run.work()
                    self._check_cancel()
                    self._transition_job(job_id, JobState.EXTRACTING_FRAMES)
                    frames = self.media.extract_frames(source, work_dir / "frames", probe.duration)
                    self._check_cancel()
                    self._transition_job(job_id, JobState.ANALYZING_VISION)
                    identification = games.identify(source.name, probe.recording, frames,
                                                    self.vision, self._check_cancel,
                                                    previous=cached_game["payload"] if earlier else None,
                                                    folders=recorders.nearest_folders(source),
                                                    stills=self._stills(source, work_dir / "game", frames))
                    self.storage.put_artifact(clip_id, "game-identification", fingerprint,
                                              self.vision.identity, identification, prompt_version=version)
                known_game = identification["game"]
                unnamed = known_game == "Unknown"
            elif known_game == "Unknown" and probe.recording.get("game"):
                known_game = probe.recording["game"].title()
            run.enter("vision")
            vision_checkpoint = _vision_checkpoint_version(
                known_game,
                self.vision_chunk_size,
                getattr(self.media, "frame_width", "provider-default"),
            )
            vision_artifact = self.storage.get_artifact(clip_id, "vision")
            naming = unnamed and not _artifact_matches(
                vision_artifact, fingerprint, self.vision.identity, vision_checkpoint)
            if naming:  # Results made before the question changed stay valid.
                vision_checkpoint += "|naming"
            if (
                _artifact_matches(
                    vision_artifact, fingerprint, self.vision.identity, vision_checkpoint
                )
                and "moments" in vision_artifact["payload"]
            ):
                evidence_payload = vision_artifact["payload"]
                evidence = _evidence_from_payload(evidence_payload)
                segment_evidence = []
                for i in range(1, evidence_payload.get("segment_count", 0) + 1):
                    segment = self.storage.get_artifact(clip_id, f"vision-segment-{i:06d}")
                    if _artifact_matches(segment, fingerprint, self.vision.identity, vision_checkpoint):
                        segment_evidence.append(_evidence_from_payload(segment["payload"]))
                    else:
                        segment_evidence.append(ClipEvidence())
            else:
                run.work()
                if frames is None:
                    self._transition_job(job_id, JobState.EXTRACTING_FRAMES)
                    frames = self.media.extract_frames(source, work_dir / "frames", probe.duration)
                    self._transition_job(job_id, JobState.ANALYZING_VISION)
                groups = [
                    frames[index : index + self.vision_chunk_size]
                    for index in range(0, len(frames), self.vision_chunk_size)
                ]
                segment_evidence = []
                for index, group in enumerate(groups, start=1):
                    self._check_cancel()
                    segment_stage = f"vision-segment-{index:06d}"
                    segment_artifact = self.storage.get_artifact(clip_id, segment_stage)
                    cached = _artifact_matches(
                        segment_artifact,
                        fingerprint,
                        self.vision.identity,
                        vision_checkpoint,
                    )
                    if cached:
                        part = _evidence_from_payload(segment_artifact["payload"])
                    else:
                        about = (games.NAME_IT if naming else f"Identified game: {known_game}.")
                        rule = ("" if naming else
                                "Use that game value or Unknown; do not substitute another title. ")
                        part = self.vision.analyze(
                            group,
                            f"{VISION_PROMPT}\n{about} {games.instruction(known_game)} {rule}"
                            f"Segment {index} of {len(groups)}; preserve chronology.",
                        )
                        self.storage.put_artifact(
                            clip_id,
                            segment_stage,
                            fingerprint,
                            self.vision.identity,
                            {
                                **part.to_dict(),
                                "segment_index": index,
                                "segment_count": len(groups),
                                "sample_count": len(group),
                            },
                            prompt_version=vision_checkpoint,
                        )
                    segment_evidence.append(part)
                    self.progress({
                        "phase": "visionSegment",
                        "jobId": job_id,
                        "completed": index,
                        "total": len(groups),
                        "sampleCount": len(frames),
                        "cached": cached,
                    })
                    # The segment is safely committed before honoring a stop.
                    self._check_cancel()
                evidence = merge_clip_evidence(segment_evidence)
                self.storage.put_artifact(
                    clip_id, "vision", fingerprint, self.vision.identity,
                    {
                        **evidence.to_dict(),
                        "timeline_sample_interval_seconds": TIMELINE_SAMPLE_INTERVAL_SECONDS,
                        "sample_count": len(frames),
                        "segment_count": len(groups),
                        "moments": [
                            _visual_moment(
                                part,
                                (index - 1)
                                * self.vision_chunk_size
                                * TIMELINE_SAMPLE_INTERVAL_SECONDS,
                                min(
                                    probe.duration,
                                    index
                                    * self.vision_chunk_size
                                    * TIMELINE_SAMPLE_INTERVAL_SECONDS,
                                ),
                            )
                            for index, part in enumerate(segment_evidence, start=1)
                        ],
                    },
                    prompt_version=vision_checkpoint,
                )

            if unnamed:
                identification = games.from_segments(identification, segment_evidence)
                known_game = identification["game"]

            run.enter("audio")
            transcript_artifact = self.storage.get_artifact(clip_id, "transcript")
            names = probe.recording.get("tracks", [])
            version = transcript_artifact["prompt_version"] if transcript_artifact else ""
            if (
                _artifact_matches(transcript_artifact, fingerprint, self.transcription.identity, version)
                and speech.usable(transcript_artifact["payload"], version, probe.audio_streams, names)
            ):
                transcript_text = str(transcript_artifact["payload"]["text"])
                transcript_segments = [part for part in transcript_artifact["payload"]["segments"]
                                       if speech.has_words(part.get("text"))]
                transcript_text = transcript_text if speech.has_words(transcript_text) else ""
            else:
                run.work()
                self._check_cancel()
                self._transition_job(job_id, JobState.EXTRACTING_AUDIO)
                audio_paths = self.media.extract_audio(source, work_dir / "audio", probe.audio_streams)
                if len(audio_paths) != probe.audio_streams:
                    raise RuntimeError("Not all audio tracks could be extracted")
                # Tracks without sound, and those FFmpeg could not read to the end.
                trouble = dict(getattr(self.media, "audio_trouble", {}))
                self._transition_job(job_id, JobState.TRANSCRIBING)
                transcripts, noise = speech.listen(
                    audio_paths, names, self.transcription.transcribe, duration=probe.duration,
                    skip={track for track, kind in trouble.items() if kind != "partial"},
                    check=self._check_cancel,
                )
                transcript_segments = _transcript_segments(transcripts)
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
                    {
                        "text": transcript_text,
                        "segments": transcript_segments,
                        "tracks": len(audio_paths),
                        "language": speech.LANGUAGE,
                        # Never reused, so that a retry reads these tracks again.
                        "unread": sorted(track for track, kind in trouble.items() if kind != "silent"),
                    },
                    prompt_version=speech.VERSION,
                )
                run.sound(noise, trouble)

            taxonomy_game = known_game if isinstance(self.media, FFmpegMedia) or known_game != "Unknown" else evidence.game
            run.enter("synthesis")
            self._check_cancel()
            taxonomy_identity = ProviderIdentity(
                "clipvault-taxonomy", self.taxonomy.decision_provider.identity
            )
            taxonomy_checkpoint = _taxonomy_checkpoint_version(
                self.taxonomy, self.vision.identity, vision_checkpoint, taxonomy_game
            )
            taxonomy_artifact = self.storage.get_artifact(clip_id, "taxonomy")
            if (
                _artifact_matches(
                    taxonomy_artifact,
                    fingerprint,
                    taxonomy_identity,
                    taxonomy_checkpoint,
                )
                and "assignments" in taxonomy_artifact["payload"]
            ):
                taxonomy_payload = taxonomy_artifact["payload"]
            else:
                run.work()
                taxonomy_payload = self.taxonomy.classify(evidence, taxonomy_game).to_dict()
                self.storage.register_taxonomy(self.taxonomy.version, self.taxonomy.definition())
                self.storage.replace_tag_assignments(
                    clip_id, self.taxonomy.version, taxonomy_payload["assignments"]
                )
                self.storage.record_tag_proposals(
                    clip_id, self.taxonomy.version, taxonomy_payload["proposals"]
                )
                self.storage.put_artifact(
                    clip_id, "taxonomy", fingerprint, taxonomy_identity, taxonomy_payload,
                    prompt_version=taxonomy_checkpoint,
                )
            for shadow in self.shadow_taxonomies:
                try:
                    self._check_cancel()
                    shadow_identity = ProviderIdentity(
                        "clipvault-taxonomy-shadow", shadow.decision_provider.identity
                    )
                    shadow_checkpoint = _taxonomy_checkpoint_version(
                        shadow, self.vision.identity, vision_checkpoint, taxonomy_game
                    )
                    shadow_artifact = self.storage.get_artifact(clip_id, "taxonomy-shadow")
                    if (
                        _artifact_matches(
                            shadow_artifact,
                            fingerprint,
                            shadow_identity,
                            shadow_checkpoint,
                        )
                        and "assignments" in shadow_artifact["payload"]
                    ):
                        continue
                    shadow_result = shadow.classify(evidence, taxonomy_game)
                    shadow_payload = shadow_result.to_dict()
                    self.storage.register_taxonomy(shadow.version, shadow.definition())
                    self.storage.replace_tag_assignments(
                        clip_id, shadow.version, shadow_payload["assignments"]
                    )
                    self.storage.record_tag_proposals(
                        clip_id, shadow.version, shadow_payload["proposals"]
                    )
                    self.storage.put_artifact(
                        clip_id, "taxonomy-shadow", fingerprint, shadow_identity,
                        shadow_payload, prompt_version=shadow_checkpoint,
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

            facts = None
            if isinstance(self.media, FFmpegMedia):
                run.enter("hud")
                self._check_cancel()
                previous = self.storage.get_artifact(clip_id, "hud")
                segment_key = hashlib.sha256(json.dumps([
                    (part.onscreen_text, part.locations, part.notable) for part in segment_evidence
                ]).encode()).hexdigest()[:16]
                hud_version = f"{hud.VERSION}:{places.VERSION}:{vision_checkpoint}:{segment_key}:{bool(hud.ocr_path())}"
                if unnamed and known_game != "Unknown":  # The vision checkpoint still says unknown.
                    hud_version += f":game={known_game.casefold()}"
                if _artifact_matches(previous, fingerprint, SYSTEM_IDENTITY, hud_version):
                    facts = previous["payload"]
                else:
                    run.work()
                    facts = {"events": [], "map": "", "ocr": False}
                    interval = self.vision_chunk_size * TIMELINE_SAMPLE_INTERVAL_SECONDS
                    if _hud_text_matches(previous, fingerprint, taxonomy_game):
                        # Reading the text is slow and does not depend on the vision
                        # model. Only the rules that compare the two run again.
                        raw = previous["payload"]["raw"]
                        facts = dict(hud.analyze(hud.unpack(raw), taxonomy_game,
                                                 segments=segment_evidence, interval=interval), raw=raw)
                    elif hud.ocr_path():
                        self.progress({"phase": "hud", "jobId": job_id})
                        reader = FFmpegMedia(self.media.ffmpeg, self.media.ffprobe, frame_width=1920)
                        samples = reader.extract_frames(source, work_dir / "hud", probe.duration)
                        try:
                            facts = hud.scan(
                                samples, taxonomy_game, self._check_cancel, segments=segment_evidence,
                                interval=interval,
                            )
                        except (subprocess.SubprocessError, OSError) as error:
                            self.progress({"phase": "hudFailed", "message": str(error)})
                            run.hud_failed(error)
                    else:
                        run.skip()
                    if facts["ocr"]:
                        self.storage.put_artifact(clip_id, "hud", fingerprint, SYSTEM_IDENTITY,
                                                  facts, prompt_version=hud_version)

                facts = hud.corroborate(facts, segment_evidence,
                                        self.vision_chunk_size * TIMELINE_SAMPLE_INTERVAL_SECONDS)
                facts["game_source"] = identification["source"]
            run.enter("synthesis")
            synthesis_checkpoint = _synthesis_checkpoint_version(
                self.vision.identity,
                self.transcription.identity,
                taxonomy_checkpoint,
                vision_checkpoint,
            )
            if facts is not None:
                value = json.dumps([probe.recording, facts, transcript_text], sort_keys=True)
                synthesis_checkpoint += "|" + hashlib.sha256(value.encode()).hexdigest()[:20]
            synthesis_artifact = self.storage.get_artifact(clip_id, "synthesis")
            if _artifact_matches(
                synthesis_artifact, fingerprint, SYSTEM_IDENTITY, synthesis_checkpoint
            ):
                metadata = synthesis_artifact["payload"]
            else:
                run.work()
                self._check_cancel()
                self._transition_job(job_id, JobState.SYNTHESIZING)
                metadata = synthesize(
                    job["filename"], evidence, transcript_text, probe.duration, str(thumbnail),
                    governed_tags=list(taxonomy_payload.get("tags", [])),
                )
                if facts is not None:
                    metadata = hud.describe(metadata, taxonomy_game, probe.recording, facts, probe.duration)
                self.storage.put_artifact(
                    clip_id, "synthesis", fingerprint, SYSTEM_IDENTITY, metadata,
                    prompt_version=synthesis_checkpoint,
                )

            run.enter("embedding")
            self._check_cancel()
            self._transition_job(job_id, JobState.EMBEDDING)
            embedding_artifact = self.storage.get_artifact(clip_id, "embedding")
            if _artifact_matches(
                embedding_artifact, fingerprint, self.embeddings.identity, synthesis_checkpoint
            ):
                dimension = int(embedding_artifact["dimension"])
                vector = list(struct.unpack(f"<{dimension}f", embedding_artifact["vector"]))
            else:
                run.work()
                document = str(metadata["summary"])
                if facts is not None and transcript_text:
                    document += " Spoken: " + transcript_text
                embedded = self.embeddings.embed([document])
                vector = embedded.vectors[0]
                self.storage.put_artifact(
                    clip_id, "embedding", fingerprint, self.embeddings.identity,
                    {"dimension": embedded.dimension},
                    prompt_version=synthesis_checkpoint,
                    vector=vector,
                )
            self.storage.complete_clip(clip_id, metadata, vector)
            self._transition_job(job_id, JobState.COMPLETE)
            run.complete(metadata)
            return self.storage.get_job(job_id)
        except IndexingCancelled:
            self._transition_job(job_id, JobState.CANCELLED)
            run.cancelled()
            return self.storage.get_job(job_id)
        except Exception as error:
            self._transition_job(
                job_id, JobState.FAILED_RETRYABLE,
                error_code=type(error).__name__, error_message=str(error),
            )
            run.failed(error)
            return self.storage.get_job(job_id)
        finally:
            run.close()
            if work_dir.exists():
                shutil.rmtree(work_dir, ignore_errors=True)

    def run_queued(self) -> list[dict]:
        jobs = self.storage.list_jobs([JobState.QUEUED, JobState.FAILED_RETRYABLE])
        return [self.run_job(job["id"]) for job in jobs]
