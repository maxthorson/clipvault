import json
import os
import re
import threading
from pathlib import Path

import pytest

from clipvault.discovery import SUPPORTED_VIDEO_EXTENSIONS, DiscoveryService
from clipvault.domain import JobState
from clipvault.fingerprint import fingerprint_file
from clipvault.server import Backend, fake_provider_factory, serve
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


def test_the_folder_check_leaves_known_files_alone(tmp_path: Path, monkeypatch):
    storage = Storage(tmp_path / "data")
    library = tmp_path / "library"
    library.mkdir()
    (library / "one.mp4").write_bytes(b"one")
    (library / "two.mp4").write_bytes(b"two")
    DiscoveryService(storage).scan(library, assume_stable=True)
    jobs = {job["filename"]: job["id"] for job in storage.list_jobs()}
    first, second = jobs["one.mp4"], jobs["two.mp4"]
    read = []
    monkeypatch.setattr("clipvault.discovery.fingerprint_file",
                        lambda path: read.append(path.name) or fingerprint_file(path))
    # A new service is a new launch. It must not read the whole library again either.
    service = DiscoveryService(storage, stable_seconds=0)
    assert service.scan(library) == service.scan(library) == []
    assert read == []

    # A changed file and one the engine lost are both read again.
    (library / "two.mp4").write_bytes(b"two, longer")
    service.scan(library)
    assert service.scan(library) == [second] and read == ["two.mp4"]
    storage.transition_job(first, JobState.UNAVAILABLE)
    service.scan(library)
    assert service.scan(library) == [first] and read == ["two.mp4", "one.mp4"]


def test_slow_requests_do_not_hold_up_the_others(tmp_path: Path, monkeypatch, capsys):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    release = threading.Event()
    slow = ["exportClip", "scanLibrary", "searchWithStatus"]
    for name in ("export_clip", "scan_library", "search_with_status"):
        monkeypatch.setattr(backend, name, lambda _params: {"waited": release.wait(10)})

    def requests():
        for number, method in enumerate([*slow, "getSettings"], 1):
            yield json.dumps({"id": number, "method": method})
        yield json.dumps({"id": 5, "method": "listFolders"})
        said.append(capsys.readouterr().out)
        release.set()
        yield json.dumps({"id": 6, "method": "shutdown"})

    said = []
    monkeypatch.setattr("sys.stdin", requests())
    serve(backend)
    assert [json.loads(line)["id"] for line in said[0].splitlines()] == [4, 5]


def _entry(storage):
    with storage.connect() as connection:
        rows = connection.execute("SELECT id,filepath,filename,availability FROM clips").fetchall()
    assert len(rows) == 1  # Two copies of one file are still one clip.
    return tuple(rows[0])


@pytest.fixture
def copies(tmp_path: Path):
    """A clip that is already in the library, and a later copy of the same file."""
    library = (tmp_path / "library").resolve()
    library.mkdir()
    original, copy = library / "original.mp4", library / "a-copy.mp4"
    original.write_bytes(b"made-up video")
    storage = Storage(tmp_path / "data")
    discovery = DiscoveryService(storage)
    assert len(discovery.scan(library, assume_stable=True)) == 1
    copy.write_bytes(original.read_bytes())
    os.utime(copy, (1_700_000_000, 1_700_000_000))
    return storage, discovery, library, original, copy


def test_repeated_scans_keep_the_first_of_two_identical_files(copies):
    storage, discovery, library, original, _ = copies
    before = _entry(storage)
    assert before[1:3] == (str(original), original.name)

    seen = []
    for _ in range(4):
        assert discovery.scan(library, assume_stable=True) == []
        seen.append(_entry(storage)[2])

    assert seen == [original.name] * 4
    assert _entry(storage) == before


def test_choosing_the_copy_by_hand_keeps_the_original(copies):
    storage, discovery, _, _, copy = copies
    before = _entry(storage)
    assert len(discovery.scan_files([copy], assume_stable=True)) == 1
    assert _entry(storage) == before


def test_a_copy_takes_over_when_the_original_is_deleted(copies):
    storage, discovery, library, original, copy = copies
    clip = _entry(storage)[0]
    original.unlink()
    for _ in range(3):
        assert discovery.scan(library, assume_stable=True) == []
        assert _entry(storage) == (clip, str(copy), copy.name, "available")


def test_a_moved_original_is_followed(copies):
    storage, discovery, library, original, copy = copies
    clip = _entry(storage)[0]
    copy.unlink()
    moved = library / "folder" / "renamed.mp4"
    moved.parent.mkdir()
    original.rename(moved)
    for _ in range(3):
        assert discovery.scan(library, assume_stable=True) == []
        assert _entry(storage) == (clip, str(moved), moved.name, "available")
