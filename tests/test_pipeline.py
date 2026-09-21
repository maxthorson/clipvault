from pathlib import Path

from clipvault.domain import JobState, ProbeResult
from clipvault.fingerprint import fingerprint_file
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.storage import Storage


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
    assert not (storage.data_dir / "temp" / f"job-{job_id}").exists()
