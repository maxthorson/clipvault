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
    engine = IndexEngine(
        storage, FakeMedia(), FakeVisionProvider(),
        FakeTranscriptionProvider(), FakeEmbeddingProvider(),
    )

    completed = engine.run_job(job_id)

    assert completed["state"] == JobState.COMPLETE.value
    clips = storage.list_clips()
    assert clips[0]["game"] == "Valorant"
    assert clips[0]["transcript"]
    assert storage.get_artifact(clips[0]["id"], "taxonomy")["payload"]["version"]
    assert not (storage.data_dir / "temp" / f"job-{job_id}").exists()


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
