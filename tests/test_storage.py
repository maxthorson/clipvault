from pathlib import Path

from clipvault.domain import JobState
from clipvault.fingerprint import fingerprint_file
from clipvault.storage import Storage


def test_discovery_creates_one_clip_and_job(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    fingerprint = fingerprint_file(source)

    clip_id, job_id, created = storage.discover_clip(source, fingerprint)
    second_clip, second_job, second_created = storage.discover_clip(source, fingerprint)

    assert created is True
    assert second_created is False
    assert (clip_id, job_id) == (second_clip, second_job)
    assert storage.get_job(job_id)["state"] == JobState.QUEUED.value


def test_settings_round_trip_json(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    storage.set_setting("games", ["com.example.game"])
    assert storage.get_setting("games") == ["com.example.game"]
