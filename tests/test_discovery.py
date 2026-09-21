from pathlib import Path

from clipvault.discovery import DiscoveryService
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
