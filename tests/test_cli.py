import io
import json
from pathlib import Path

from clipvault.cli import run
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia


def test_cli_configure_scan_index_and_status_without_ui(tmp_path: Path) -> None:
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    backend.media = FakeMedia()
    clips = tmp_path / "clips"
    clips.mkdir()
    (clips / "VALORANT__2026-09-22__12-00-00.mov").write_bytes(b"clip")

    assert run(["configure", str(clips)], backend=backend, stdout=io.StringIO()) == 0
    indexed = io.StringIO()
    assert run(["--json", "index", "--scan"], backend=backend, stdout=indexed) == 0
    result = json.loads(indexed.getvalue())
    assert result["started"] is True
    assert [job["state"] for job in result["jobs"]] == ["complete"]

    status = io.StringIO()
    assert run(["--json", "status"], backend=backend, stdout=status) == 0
    payload = json.loads(status.getvalue())
    assert payload["library"]["clipCount"] == 1
    assert payload["jobs"] == {"complete": 1}


def test_cli_jobs_supports_state_filter(tmp_path: Path) -> None:
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    storage.discover_clip(source, "queued-clip")

    output = io.StringIO()
    run(["--json", "jobs", "--state", "queued"], backend=backend, stdout=output)

    jobs = json.loads(output.getvalue())
    assert len(jobs) == 1
    assert jobs[0]["state"] == "queued"
