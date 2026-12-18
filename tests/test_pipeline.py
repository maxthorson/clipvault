from pathlib import Path

from clipvault.domain import ClipEvidence, JobState, ProbeResult, ProviderIdentity
from clipvault.fingerprint import fingerprint_file
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.storage import Storage
from clipvault.taxonomy import TagDecision, TaxonomyEngine


class FakeMedia:
    def probe(self, path: Path) -> ProbeResult:
        return ProbeResult(duration=12.5, audio_streams=2)

    def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
        output_dir.mkdir(parents=True)
        frames = []
        for index in range(6):
            frame = output_dir / f"frame-{index}.jpg"
            frame.write_bytes(b"frame")
            frames.append(frame)
        return frames

    def extract_audio(self, path: Path, output_dir: Path, stream_count: int) -> list[Path]:
        output_dir.mkdir(parents=True)
        tracks = []
        for index in range(stream_count):
            track = output_dir / f"track-{index}.wav"
            track.write_bytes(b"audio")
            tracks.append(track)
        return tracks

    def extract_thumbnail(self, path: Path, output: Path, duration: float) -> Path:
        output.write_bytes(b"thumbnail")
        return output


class TrackingVisionProvider:
    identity = FakeVisionProvider.identity

    def __init__(self):
        self.batch_sizes = []

    def analyze(self, images: list[Path], prompt: str) -> ClipEvidence:
        self.batch_sizes.append(len(images))
        return ClipEvidence(scene=f"segment {len(self.batch_sizes)}", tags=["test-clip"])


def test_full_pipeline_completes_and_cleans_temp_files(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    _, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    progress = []
    engine = IndexEngine(
        storage, FakeMedia(), FakeVisionProvider(),
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
        progress=progress.append,
    )

    completed = engine.run_job(job_id)

    assert completed["state"] == JobState.COMPLETE.value
    clips = storage.list_clips()
    assert clips[0]["game"] == "Valorant"
    assert clips[0]["transcript"]
    assert storage.get_artifact(clips[0]["id"], "taxonomy")["payload"]["version"]
    detail = storage.get_clip_detail(clips[0]["id"])
    assert detail["moments"][0]["start"] == 0
    assert detail["transcript_segments"][0]["start"] == 0.5
    assert detail["transcript_segments"][0]["track"] == 0
    assert not (storage.data_dir / "temp" / f"job-{job_id}").exists()
    stages = [event["state"] for event in progress if event["phase"] == "jobStage"]
    assert stages[0] == JobState.PROBING.value
    assert stages[-1] == JobState.COMPLETE.value
    assert JobState.TRANSCRIBING.value in stages


def test_pipeline_analyzes_every_timeline_frame_in_bounded_chunks(tmp_path: Path):
    class ThirteenFrameMedia(FakeMedia):
        def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
            output_dir.mkdir(parents=True)
            frames = []
            for index in range(13):
                frame = output_dir / f"frame-{index:06d}.jpg"
                frame.write_bytes(b"frame")
                frames.append(frame)
            return frames

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    _, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    vision = TrackingVisionProvider()
    engine = IndexEngine(
        storage, ThirteenFrameMedia(), vision,
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
    )

    completed = engine.run_job(job_id)

    assert completed["state"] == JobState.COMPLETE.value
    assert vision.batch_sizes == [6, 6, 1]


def test_retry_resumes_after_last_completed_vision_segment(tmp_path: Path):
    class ThirteenFrameMedia(FakeMedia):
        def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
            output_dir.mkdir(parents=True)
            frames = []
            for index in range(13):
                frame = output_dir / f"frame-{index:06d}.jpg"
                frame.write_bytes(b"frame")
                frames.append(frame)
            return frames

    class FailsOnceOnSecondSegment:
        identity = FakeVisionProvider.identity

        def __init__(self):
            self.segments = []
            self.failed = False

        def analyze(self, images: list[Path], prompt: str) -> ClipEvidence:
            segment = int(prompt.split("Segment ", 1)[1].split(" ", 1)[0])
            self.segments.append(segment)
            if segment == 2 and not self.failed:
                self.failed = True
                raise RuntimeError("synthetic vision interruption")
            return ClipEvidence(scene=f"segment {segment}", tags=["test-clip"])

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    clip_id, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    vision = FailsOnceOnSecondSegment()
    first_progress = []
    first = IndexEngine(
        storage, ThirteenFrameMedia(), vision,
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
        progress=first_progress.append,
    )

    failed = first.run_job(job_id)
    assert failed["state"] == JobState.FAILED_RETRYABLE.value
    assert storage.get_artifact(clip_id, "vision-segment-000001") is not None

    retry_progress = []
    retry = IndexEngine(
        storage, ThirteenFrameMedia(), vision,
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
        progress=retry_progress.append,
    )
    completed = retry.run_job(job_id)

    assert completed["state"] == JobState.COMPLETE.value
    assert vision.segments == [1, 2, 2, 3]
    segment_events = [
        event for event in retry_progress if event["phase"] == "visionSegment"
    ]
    assert [event["cached"] for event in segment_events] == [True, False, False]


def test_cancellation_keeps_completed_segment_and_retry_resumes(tmp_path: Path):
    class TwelveFrameMedia(FakeMedia):
        def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
            output_dir.mkdir(parents=True)
            frames = []
            for index in range(12):
                frame = output_dir / f"frame-{index:06d}.jpg"
                frame.write_bytes(b"frame")
                frames.append(frame)
            return frames

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    clip_id, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    vision = TrackingVisionProvider()
    cancelled = IndexEngine(
        storage,
        TwelveFrameMedia(),
        vision,
        FakeTranscriptionProvider(),
        FakeEmbeddingProvider(),
        should_cancel=lambda: len(vision.batch_sizes) >= 1,
    ).run_job(job_id)

    assert cancelled["state"] == JobState.CANCELLED.value
    assert vision.batch_sizes == [6]
    assert storage.get_artifact(clip_id, "vision-segment-000001") is not None

    storage.transition_job(job_id, JobState.QUEUED)
    completed = IndexEngine(
        storage,
        TwelveFrameMedia(),
        vision,
        FakeTranscriptionProvider(),
        FakeEmbeddingProvider(),
    ).run_job(job_id)

    assert completed["state"] == JobState.COMPLETE.value
    assert vision.batch_sizes == [6, 6]


def test_retry_reuses_completed_stage_artifacts(tmp_path: Path):
    class FailingEmbedding(FakeEmbeddingProvider):
        def embed(self, texts: list[str]):
            raise RuntimeError("synthetic late failure")

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    _, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    vision = TrackingVisionProvider()
    failed_engine = IndexEngine(
        storage, FakeMedia(), vision, FakeTranscriptionProvider(), FailingEmbedding()
    )

    failed = failed_engine.run_job(job_id)
    calls_after_failure = list(vision.batch_sizes)
    retry_engine = IndexEngine(
        storage, FakeMedia(), vision, FakeTranscriptionProvider(), FakeEmbeddingProvider()
    )
    completed = retry_engine.run_job(job_id)

    assert failed["state"] == JobState.FAILED_RETRYABLE.value
    assert completed["state"] == JobState.COMPLETE.value
    assert vision.batch_sizes == calls_after_failure


def test_upstream_vision_change_invalidates_synthesis_and_embedding(tmp_path: Path):
    class ChangedVisionProvider:
        identity = ProviderIdentity("fake", "changed-vision-v2")

        def analyze(self, images: list[Path], prompt: str) -> ClipEvidence:
            return ClipEvidence(scene="changed scene with exploration", tags=["exploration"])

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    clip_id, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    first = IndexEngine(
        storage, FakeMedia(), FakeVisionProvider(),
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
    )
    changed = IndexEngine(
        storage, FakeMedia(), ChangedVisionProvider(),
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
    )

    assert first.run_job(job_id)["state"] == JobState.COMPLETE.value
    assert changed.run_job(job_id)["state"] == JobState.COMPLETE.value

    clip = storage.get_clip(clip_id)
    assert "changed scene" in clip["summary"]
    assert "exploration" in clip["tags"]


def test_shadow_taxonomy_is_audited_without_changing_active_tags(tmp_path: Path):
    class ShadowProvider:
        identity = "shadow-test"

        def decide(self, family, candidates, context):
            if family != "gameplay":
                return []
            return [TagDecision("gameplay/combat", 0.99, ("shadow",), self.identity)]

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    clip_id, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    shadow = TaxonomyEngine(decision_provider=ShadowProvider(), version="shadow-v1")
    engine = IndexEngine(
        storage, FakeMedia(), FakeVisionProvider(),
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
        shadow_taxonomies=(shadow,),
    )

    completed = engine.run_job(job_id)

    assert completed["state"] == JobState.COMPLETE.value
    assert storage.list_tag_assignments(clip_id, "controlled-visual-v1") == []
    assert [row["tag_path"] for row in storage.list_tag_assignments(clip_id, "shadow-v1")] == [
        "gameplay/combat"
    ]
    assert storage.get_artifact(clip_id, "taxonomy-shadow")["payload"]["tags"] == ["combat"]


def test_completed_job_reuses_active_and_shadow_taxonomy_artifacts(tmp_path: Path):
    class CountingProvider:
        def __init__(self, identity: str):
            self.identity = identity
            self.calls = 0

        def decide(self, family, candidates, context):
            self.calls += 1
            return []

    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    _, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    active_provider = CountingProvider("active-counting-v1")
    shadow_provider = CountingProvider("shadow-counting-v1")
    engine = IndexEngine(
        storage,
        FakeMedia(),
        FakeVisionProvider(),
        FakeTranscriptionProvider(),
        FakeEmbeddingProvider(),
        taxonomy=TaxonomyEngine(
            decision_provider=active_provider, version="active-cache-v1"
        ),
        shadow_taxonomies=(TaxonomyEngine(
            decision_provider=shadow_provider, version="shadow-cache-v1"
        ),),
    )

    assert engine.run_job(job_id)["state"] == JobState.COMPLETE.value
    first_calls = (active_provider.calls, shadow_provider.calls)
    assert first_calls[0] > 0
    assert first_calls[1] > 0

    assert engine.run_job(job_id)["state"] == JobState.COMPLETE.value
    assert (active_provider.calls, shadow_provider.calls) == first_calls
