import json
from pathlib import Path
from types import SimpleNamespace

import pytest

from clipvault.model_downloads import (
    DEFAULT_MODELS,
    RETIRED_MODELS,
    InsufficientDiskSpace,
    ModelDownloadError,
    ModelDownloadManager,
    ModelSpec,
    OfflineModelError,
    default_models_root,
    model_names,
)
from clipvault.providers import mlx


class FakeHub:
    def __init__(self, root: Path, *, failures: int = 0):
        self.root = root
        self.failures = failures
        self.downloaded: set[str] = set()
        self.calls: list[tuple[str, dict]] = []

    def __call__(self, repo_id: str, **kwargs):
        self.calls.append((repo_id, kwargs))
        if kwargs.get("dry_run"):
            return [SimpleNamespace(file_size=100, is_cached=repo_id in self.downloaded)]
        if kwargs.get("local_files_only"):
            if repo_id not in self.downloaded:
                raise FileNotFoundError(repo_id)
        elif self.failures:
            self.failures -= 1
            raise OSError("temporary network failure")
        else:
            self.downloaded.add(repo_id)
        path = self.root / repo_id.replace("/", "--")
        path.mkdir(parents=True, exist_ok=True)
        return str(path)


def manager(tmp_path: Path, hub: FakeHub, *, free: int = 3_000_000_000):
    return ModelDownloadManager(
        tmp_path / "models",
        (ModelSpec("test", "Test model", "owner/test"),),
        snapshot_download=hub,
        disk_usage=lambda _: SimpleNamespace(free=free),
        sleep=lambda _: None,
    )


def test_status_is_local_only_and_missing(tmp_path: Path):
    hub = FakeHub(tmp_path)
    rows = manager(tmp_path, hub).status()
    assert rows[0]["state"] == "missing"
    assert hub.calls[0][1]["local_files_only"] is True


def test_download_plans_retries_and_becomes_ready(tmp_path: Path):
    hub = FakeHub(tmp_path, failures=1)
    events = []
    rows = manager(tmp_path, hub).download_all(progress=events.append)
    assert rows[0]["state"] == "ready"
    assert [event["phase"] for event in events] == [
        "planned", "downloading", "retrying", "modelComplete", "complete",
    ]


def test_download_fails_before_transfer_when_disk_is_insufficient(tmp_path: Path):
    hub = FakeHub(tmp_path)
    with pytest.raises(InsufficientDiskSpace):
        manager(tmp_path, hub, free=100).download_all()
    assert not hub.downloaded


def test_offline_mode_never_attempts_network(tmp_path: Path, monkeypatch):
    hub = FakeHub(tmp_path)
    monkeypatch.setenv("CLIPVAULT_OFFLINE", "1")
    with pytest.raises(OfflineModelError):
        manager(tmp_path, hub).download_all()
    assert all(call[1].get("local_files_only") for call in hub.calls)


def test_offline_mode_accepts_an_already_cached_model(tmp_path: Path, monkeypatch):
    hub = FakeHub(tmp_path)
    hub.downloaded.add("owner/test")
    monkeypatch.setenv("CLIPVAULT_OFFLINE", "1")
    events = []
    rows = manager(tmp_path, hub).download_all(progress=events.append)
    assert rows[0]["state"] == "ready"
    assert events[-1]["phase"] == "complete"
    assert all(call[1].get("local_files_only") for call in hub.calls)


def test_local_path_has_actionable_error(tmp_path: Path):
    hub = FakeHub(tmp_path)
    with pytest.raises(ModelDownloadError, match="Open Settings"):
        manager(tmp_path, hub).local_path("test")


def test_default_models_root_honors_portable_data_override(tmp_path: Path, monkeypatch):
    monkeypatch.setenv("CLIPVAULT_DATA_DIR", str(tmp_path / "clipvault-data"))
    assert default_models_root() == tmp_path / "clipvault-data" / "models"


def test_vision_model_is_pinned_and_matches_the_provider():
    spec = DEFAULT_MODELS[0]
    assert (spec.key, spec.repo_id, spec.revision) == ("vision", mlx.VISION_MODEL, mlx.VISION_REVISION)
    assert len(spec.revision) == 40
    assert spec.revision[:12] in mlx.MLXVisionProvider("weights").identity.model_revision


def test_pinned_revision_is_used_for_every_lookup_and_download(tmp_path: Path):
    hub = FakeHub(tmp_path)
    downloads = ModelDownloadManager(
        tmp_path / "models", (ModelSpec("test", "Test model", "owner/test", "abc123"),),
        snapshot_download=hub, disk_usage=lambda _: SimpleNamespace(free=3_000_000_000))
    downloads.download_all()
    downloads.local_path("test")
    assert len(hub.calls) >= 4 and {call[1]["revision"] for call in hub.calls} == {"abc123"}


def old_vision_model(root: Path) -> None:
    repo_id = next(iter(RETIRED_MODELS["vision"]))
    snapshot = root / "huggingface" / f"models--{repo_id.replace('/', '--')}" / "snapshots" / "old"
    snapshot.mkdir(parents=True)
    (snapshot / "config.json").write_text("{}")


def test_someone_with_the_old_video_model_is_told_what_changed(tmp_path: Path):
    downloads = ModelDownloadManager(tmp_path, snapshot_download=FakeHub(tmp_path))
    before = {row["key"]: row for row in downloads.status()}
    assert before["vision"]["state"] == "missing" and before["vision"]["notice"] == ""

    old_vision_model(tmp_path)
    rows = {row["key"]: row for row in downloads.status()}
    assert rows["vision"]["state"] == "missing"
    assert "Qwen3.5 9B" in rows["vision"]["notice"] and "Qwen2.5-VL 7B" in rows["vision"]["notice"]
    assert "6 GB" in rows["vision"]["notice"] and "keep working" in rows["vision"]["notice"]
    assert rows["transcription"]["notice"] == ""

    downloads.download_all(["vision"])
    assert {row["key"]: row for row in downloads.status()}["vision"]["notice"] == ""


def test_an_unfinished_download_is_not_ready(tmp_path: Path):
    """The real hub client, offline, with the list of files it keeps beside a download."""
    pytest.importorskip("huggingface_hub")
    spec = DEFAULT_MODELS[0]
    downloads = ModelDownloadManager(tmp_path)
    folder = downloads.cache_dir / f"models--{spec.repo_id.replace('/', '--')}"
    snapshot = folder / "snapshots" / spec.revision
    with pytest.raises(ModelDownloadError):
        downloads.local_path("vision")
    snapshot.mkdir(parents=True)
    (folder / "trees").mkdir()
    (folder / "trees" / f"{spec.revision}.json").write_text(json.dumps({"format_version": 1, "files": {
        name: {"size": 2, "blob_id": "0" * 40} for name in ("config.json", "model.safetensors")}}))
    (snapshot / "config.json").write_text("{}")
    with pytest.raises(ModelDownloadError):
        downloads.local_path("vision")
    (snapshot / "model.safetensors").write_text("{}")
    assert downloads.local_path("vision") == snapshot


def test_models_of_older_clips_keep_a_readable_name():
    names = model_names()
    assert names["mlx-community/Qwen2.5-VL-7B-Instruct-4bit"] == "Qwen2.5-VL 7B 4-bit"
    assert names[mlx.VISION_MODEL] == "Qwen3.5 9B 4-bit"
    assert names[mlx.EMBEDDING_MODEL]


class CommitHub(FakeHub):
    """A hub that answers with a snapshot folder named for a commit, as the real one does."""

    def __init__(self, root: Path, commit: str):
        super().__init__(root)
        self.commit = commit

    def __call__(self, repo_id: str, **kwargs):
        super().__call__(repo_id, **kwargs)
        if kwargs.get("dry_run"):
            return [SimpleNamespace(file_size=100, is_cached=repo_id in self.downloaded)]
        path = self.root / "snapshots" / (kwargs.get("revision") or self.commit)
        path.mkdir(parents=True, exist_ok=True)
        return str(path)


def test_an_unpinned_model_keeps_the_commit_it_first_downloaded(tmp_path: Path):
    first, later = "a" * 40, "b" * 40
    hub = CommitHub(tmp_path, first)
    downloads = manager(tmp_path, hub)
    assert downloads.revision("test") is None
    downloads.download_all()
    assert downloads.revision("test") == first

    # The owner publishes a new commit; this computer keeps asking for the first one, even after a restart.
    hub.commit, hub.calls = later, []
    again = manager(tmp_path, hub)
    again.download_all()
    again.local_path("test")
    assert {call[1]["revision"] for call in hub.calls} == {first}
    assert {row["key"]: row for row in again.status()}["test"]["revision"] == first


def test_an_existing_download_is_pinned_without_the_network(tmp_path: Path):
    commit = "c" * 40
    hub = CommitHub(tmp_path, commit)
    hub.downloaded.add("owner/test")
    downloads = manager(tmp_path, hub)
    downloads.local_path("test")
    assert json.loads((tmp_path / "models" / "model-revisions.json").read_text()) == {"owner/test": commit}
    assert not any(call[1].get("local_files_only") is False for call in hub.calls)


def test_a_fixed_revision_is_never_replaced_by_a_recorded_one(tmp_path: Path):
    (tmp_path / "models").mkdir()
    (tmp_path / "models" / "model-revisions.json").write_text(json.dumps({"owner/test": "d" * 40}))
    downloads = ModelDownloadManager(
        tmp_path / "models", (ModelSpec("test", "Test model", "owner/test", "abc123"),),
        snapshot_download=CommitHub(tmp_path, "e" * 40), disk_usage=lambda _: SimpleNamespace(free=3_000_000_000))
    assert downloads.revision("test") == "abc123"


def test_a_damaged_revisions_file_is_ignored(tmp_path: Path):
    (tmp_path / "models").mkdir()
    (tmp_path / "models" / "model-revisions.json").write_text("{not json")
    assert manager(tmp_path, FakeHub(tmp_path)).revision("test") is None
