from pathlib import Path
from types import SimpleNamespace

import pytest

from clipvault.model_downloads import (
    InsufficientDiskSpace,
    ModelDownloadError,
    ModelDownloadManager,
    ModelSpec,
    OfflineModelError,
    default_models_root,
)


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
