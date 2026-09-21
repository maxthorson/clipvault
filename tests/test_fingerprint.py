from pathlib import Path

from clipvault.fingerprint import fingerprint_file


def test_fingerprint_changes_when_file_changes(tmp_path: Path):
    clip = tmp_path / "clip.mp4"
    clip.write_bytes(b"a" * 100)
    first = fingerprint_file(clip)
    clip.write_bytes(b"b" * 100)
    assert fingerprint_file(clip) != first
