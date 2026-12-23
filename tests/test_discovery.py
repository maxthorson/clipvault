import re
from pathlib import Path

import pytest

from clipvault.discovery import SUPPORTED_VIDEO_EXTENSIONS, DiscoveryService
from clipvault.domain import JobState
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage


def test_scan_requires_stability_and_deduplicates(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    library = tmp_path / "library"
    library.mkdir()
    clip = library / "GAME__2026-09-20__12-00-00.mp4"
    clip.write_bytes(b"video")
    discovery = DiscoveryService(storage, stable_seconds=30)

    assert discovery.scan(library, now=0) == []
    jobs = discovery.scan(library, now=31)
    assert len(jobs) == 1
    assert discovery.scan(library, now=62) == []


def test_scan_skips_thumbnail_directories(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    library = tmp_path / "library"
    (library / "thumbnails").mkdir(parents=True)
    (library / "thumbnails" / "ignored.mp4").write_bytes(b"video")
    assert DiscoveryService(storage).scan(library, assume_stable=True) == []


def test_scan_accepts_common_mac_video_containers(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    library = tmp_path / "library"
    library.mkdir()
    for name in ("first.mp4", "second.mov", "third.m4v"):
        (library / name).write_bytes(name.encode())
    (library / "unsupported.avi").write_bytes(b"unsupported")

    jobs = DiscoveryService(storage).scan(library, assume_stable=True)

    assert len(jobs) == 3
    assert {job["filename"] for job in storage.list_jobs()} == {
        "first.mp4", "second.mov", "third.m4v",
    }


def test_the_import_error_names_every_format_discovery_accepts(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    with pytest.raises(ValueError):
        backend.dispatch("scanFiles", {"paths": [str(tmp_path / "notes.txt")]})
    message = backend.dispatch("listLogs", {})["entries"][0]["message"]
    named = {f".{word.lower()}" for word in re.findall(r"\w+", message)}
    assert SUPPORTED_VIDEO_EXTENSIONS <= named and ".mkv" in named


def test_scan_files_is_bounded_and_returns_existing_jobs(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    first = tmp_path / "first.mp4"
    second = tmp_path / "second.mp4"
    first.write_bytes(b"first")
    second.write_bytes(b"second")
    discovery = DiscoveryService(storage)

    first_jobs = discovery.scan_files([first], assume_stable=True)

    assert len(first_jobs) == 1
    assert [job["filename"] for job in storage.list_jobs()] == ["first.mp4"]
    assert discovery.scan_files([first], assume_stable=True) == first_jobs
    assert storage.list_jobs()[0]["filename"] != second.name


def test_rediscovered_unavailable_clip_is_requeued(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    library = tmp_path / "library"
    library.mkdir()
    clip = library / "clip.mov"
    clip.write_bytes(b"clip")
    discovery = DiscoveryService(storage)
    [job_id] = discovery.scan(library, assume_stable=True)
    storage.transition_job(
        job_id,
        JobState.UNAVAILABLE,
        error_code="source_missing",
        error_message=str(clip),
    )

    assert discovery.scan(library, assume_stable=True) == [job_id]
    assert storage.get_job(job_id)["state"] == JobState.QUEUED.value
