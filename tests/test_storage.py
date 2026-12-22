import sqlite3
from pathlib import Path

import pytest

from clipvault.domain import JobState
from clipvault.fingerprint import fingerprint_file
from clipvault.storage import Storage


def test_connection_context_closes_connection(tmp_path: Path) -> None:
    storage = Storage(tmp_path / "data")

    with storage.connect() as connection:
        connection.execute("SELECT 1").fetchone()

    with pytest.raises(sqlite3.ProgrammingError, match="closed database"):
        connection.execute("SELECT 1")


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


def test_reopening_storage_recovers_interrupted_job_as_retryable(tmp_path: Path) -> None:
    data_dir = tmp_path / "data"
    storage = Storage(data_dir)
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    _, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
    storage.transition_job(job_id, JobState.ANALYZING_VISION, increment_attempt=True)

    reopened = Storage(data_dir)
    job = reopened.get_job(job_id)

    assert job["state"] == JobState.FAILED_RETRYABLE.value
    assert job["error_code"] == "interrupted"
    assert "saved checkpoints" in job["error_message"]
    assert job["attempt_count"] == 1


def test_taxonomy_schema_preserves_quarantined_proposals_and_support(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    first = tmp_path / "first.mp4"
    second = tmp_path / "second.mp4"
    first.write_bytes(b"first")
    second.write_bytes(b"second")
    first_clip, _, _ = storage.discover_clip(first, fingerprint_file(first))
    second_clip, _, _ = storage.discover_clip(second, fingerprint_file(second))
    definition = {"version": "test-v1", "tags": []}
    proposal = [{
        "normalized_name": "gravity-globe",
        "parent_path": "event",
        "definition": "Entering a gravity globe",
        "aliases": [],
        "evidence": ["action:gravity globe"],
    }]

    storage.register_taxonomy("test-v1", definition)
    storage.replace_tag_assignments(first_clip, "test-v1", [{
        "path": "event/exploration",
        "confidence": 0.9,
        "evidence": ["scene:exploration"],
        "provider": "test",
    }])
    storage.record_tag_proposals(first_clip, "test-v1", proposal)
    storage.record_tag_proposals(first_clip, "test-v1", proposal)
    storage.record_tag_proposals(second_clip, "test-v1", proposal)

    assignments = storage.list_tag_assignments(first_clip, "test-v1")
    with storage.connect() as connection:
        schema_version = connection.execute("PRAGMA user_version").fetchone()[0]
        saved = dict(connection.execute("SELECT * FROM tag_proposals").fetchone())
    assert schema_version == 5
    assert assignments[0]["tag_path"] == "event/exploration"
    assert assignments[0]["evidence"] == ["scene:exploration"]
    assert saved["state"] == "proposed"
    assert saved["support_count"] == 2


def test_version_one_database_migrates_to_taxonomy_schema(tmp_path: Path):
    data_dir = tmp_path / "data"
    original = Storage(data_dir)
    with original.connect() as connection:
        connection.executescript("""
            DROP TABLE clip_folders;
            DROP TABLE folders;
            DROP TABLE tag_proposal_support;
            DROP TABLE tag_proposals;
            DROP TABLE tag_assignments;
            DROP TABLE taxonomy_versions;
            PRAGMA user_version=1;
        """)

    migrated = Storage(data_dir)

    with migrated.connect() as connection:
        version = connection.execute("PRAGMA user_version").fetchone()[0]
        tables = {
            row[0]
            for row in connection.execute("SELECT name FROM sqlite_master WHERE type='table'")
        }
    assert version == 5
    assert {
        "taxonomy_versions", "tag_assignments", "tag_proposals",
        "folders", "clip_folders",
    } <= tables


def test_folders_organize_clips_without_changing_source_records(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    first = tmp_path / "first.mp4"
    second = tmp_path / "second.mp4"
    first.write_bytes(b"first")
    second.write_bytes(b"second")
    first_id, first_job, _ = storage.discover_clip(first, fingerprint_file(first))
    second_id, second_job, _ = storage.discover_clip(second, fingerprint_file(second))
    storage.transition_job(first_job, JobState.COMPLETE)
    storage.transition_job(second_job, JobState.COMPLETE)

    folder = storage.create_folder("Highlights")
    storage.assign_clip_to_folder(first_id, folder["id"])
    storage.assign_clip_to_folder(first_id, folder["id"])

    assert storage.list_folders()[1]["clip_count"] == 1
    assert [row["id"] for row in storage.list_clips(folder_id=folder["id"])] == [first_id]
    assert {row["id"] for row in storage.list_clips()} == {first_id, second_id}

    renamed = storage.rename_folder(folder["id"], "Best plays")
    assert renamed["name"] == "Best plays"
    storage.remove_clip_from_folder(first_id, folder["id"])
    assert storage.list_clips(folder_id=folder["id"]) == []
    storage.delete_folder(folder["id"])
    assert [row["kind"] for row in storage.list_folders()] == ["favorites"]


def test_unchanged_scan_preserves_clip_recency(tmp_path):
    storage = Storage(tmp_path / "data")
    path = tmp_path / "quiet.mp4"
    path.write_bytes(b"quiet")
    cid, jid, _ = storage.discover_clip(path, "quiet")
    with storage.connect() as db:
        db.execute("UPDATE clips SET updated_at='2026-01-01' WHERE id=?", (cid,))
    assert storage.discover_clip(path, "quiet") == (cid, jid, False)
    assert storage.get_clip(cid)["updated_at"] == "2026-01-01"
