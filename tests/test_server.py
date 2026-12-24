from pathlib import Path
import threading

import pytest

from clipvault import PROTOCOL_VERSION
from clipvault.domain import ClipEvidence, JobState
from clipvault.providers.fake import (
    FakeEmbeddingProvider,
    FakeTranscriptionProvider,
    FakeVisionProvider,
)
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia


def test_handshake_and_game_gate(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    result = backend.dispatch("handshake", {"protocolVersion": PROTOCOL_VERSION})
    assert result["protocolVersion"] == PROTOCOL_VERSION
    assert result["schemaVersion"] == 5
    backend.dispatch("setGameActivity", {"active": True})
    assert backend.dispatch("processQueueNow", {}) == {"started": False, "reason": "game_running"}


def test_handshake_rejects_other_protocol(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    with pytest.raises(ValueError):
        backend.dispatch("handshake", {"protocolVersion": 999})


def test_model_status_does_not_initialize_providers(tmp_path: Path):
    calls = []

    def providers():
        calls.append(True)
        return fake_provider_factory()

    backend = Backend(Storage(tmp_path / "data"), providers)
    statuses = backend.dispatch("getModelStatus", {})
    assert {row["key"] for row in statuses} == {
        "vision", "transcription", "embedding",
        "decision-primary", "decision-challenger",
    }
    assert calls == []


def test_missing_optional_council_packages_disable_shadow_cleanly(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
):
    backend = Backend(Storage(tmp_path / "data"))
    monkeypatch.setattr("clipvault.server.importlib.util.find_spec", lambda _name: None)
    emitted = []
    backend.emit = lambda event, payload: emitted.append((event, payload))

    assert backend.shadow_taxonomies(object()) == ()
    assert emitted == []


def test_download_models_forwards_progress_events(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    emitted = []

    class Downloads:
        def download_all(self, keys, progress):
            assert keys == ["vision"]
            progress({"phase": "downloading", "key": "vision"})
            return [{"key": "vision", "state": "ready"}]

    backend.model_downloads = Downloads()
    backend.emit = lambda event, payload: emitted.append((event, payload))

    result = backend.dispatch("downloadModels", {"keys": ["vision"]})

    assert result == {
        "status": "complete",
        "models": [{"key": "vision", "state": "ready"}],
    }
    assert emitted == [
        ("modelDownloadProgress", {"phase": "downloading", "key": "vision"})
    ]


def test_models_can_be_loaded_and_unloaded_explicitly(tmp_path: Path):
    providers = []

    class ResidentProvider:
        is_loaded = False

        def load(self):
            self.is_loaded = True

        def unload(self):
            self.is_loaded = False

    def provider_factory():
        values = tuple(ResidentProvider() for _ in range(3))
        providers.extend(values)
        return values

    backend = Backend(Storage(tmp_path / "data"), provider_factory)

    assert backend.dispatch("getModelRuntimeStatus", {})["state"] == "unloaded"
    loaded = backend.dispatch("loadModels", {})
    assert loaded["state"] == "loaded"
    assert loaded["loadedCount"] == 3
    assert all(provider.is_loaded for provider in providers)

    unloaded = backend.dispatch("unloadModels", {})
    assert unloaded["state"] == "unloaded"
    assert unloaded["loadedCount"] == 0
    assert all(not provider.is_loaded for provider in providers)


def test_folder_protocol_and_library_stats(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    clip_id, job_id, _ = storage.discover_clip(source, "fingerprint")
    storage.transition_job(job_id, JobState.COMPLETE)

    folder = backend.dispatch("createFolder", {"name": "Highlights"})
    assert folder["clip_count"] == 0
    assert backend.dispatch("assignClipToFolder", {
        "clipId": clip_id, "folderId": folder["id"],
    })["assigned"] is True
    assert backend.dispatch("listFolders", {})[1]["clip_count"] == 1
    assert backend.dispatch("listClips", {"folderId": folder["id"]})[0]["id"] == clip_id
    assert backend.dispatch("getLibraryStats", {})["clipCount"] == 1


def test_scan_records_portable_timestamp_for_status_ui(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    clips = tmp_path / "clips"
    clips.mkdir()

    result = backend.dispatch("scanLibrary", {"folder": str(clips), "assumeStable": True})

    assert result["scannedAt"]
    assert backend.dispatch("getLibraryStats", {})["lastScanAt"] == result["scannedAt"]


def test_selected_scan_processes_only_requested_jobs(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    backend.media = FakeMedia()
    selected = tmp_path / "selected.mp4"
    unrelated = tmp_path / "unrelated.mp4"
    selected.write_bytes(b"selected")
    unrelated.write_bytes(b"unrelated")
    _, unrelated_job_id, _ = storage.discover_clip(unrelated, "unrelated-fingerprint")

    scan = backend.dispatch("scanFiles", {
        "paths": [str(selected)], "assumeStable": True,
    })
    result = backend.dispatch("processJobs", {"jobIds": scan["jobIds"]})

    assert result["started"] is True
    assert [job["id"] for job in result["jobs"]] == scan["jobIds"]
    assert storage.get_job(scan["jobIds"][0])["state"] == JobState.COMPLETE.value
    assert storage.get_job(unrelated_job_id)["state"] == JobState.QUEUED.value


def test_async_batch_can_cancel_after_durable_vision_segment(tmp_path: Path):
    entered = threading.Event()
    release = threading.Event()
    finished = threading.Event()

    class BlockingVision:
        identity = FakeVisionProvider.identity

        def analyze(self, images, prompt):
            entered.set()
            assert release.wait(2)
            return ClipEvidence(scene="completed segment")

    storage = Storage(tmp_path / "data")
    backend = Backend(
        storage,
        lambda: (BlockingVision(), FakeTranscriptionProvider(), FakeEmbeddingProvider()),
    )
    backend.media = FakeMedia()
    backend.emit = lambda event, payload: (
        finished.set() if event == "batchChanged" and payload.get("state") == "finished" else None
    )
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    clip_id, job_id, _ = storage.discover_clip(source, "async-cancel")

    started = backend.dispatch("startInitialIndexAsync", {})
    assert started["started"] is True
    assert entered.wait(2)
    assert backend.dispatch("cancelBatch", {}) == {"cancellationRequested": True}
    release.set()
    assert finished.wait(2)

    assert storage.get_job(job_id)["state"] == JobState.CANCELLED.value
    assert storage.get_artifact(clip_id, "vision-segment-000001") is not None

    # The next scan picks the stopped clip up again.
    result = backend.dispatch("processQueueNow", {})
    assert [job["state"] for job in result["jobs"]] == [JobState.COMPLETE.value]


def test_export_clip_copies_source_without_modifying_it(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    source = tmp_path / "source.mp4"
    destination = tmp_path / "exports" / "copy.mp4"
    destination.parent.mkdir()
    source.write_bytes(b"source clip")
    clip_id, _, _ = storage.discover_clip(source, "export-fingerprint")

    result = backend.dispatch("exportClip", {
        "clipId": clip_id,
        "destination": str(destination),
    })

    assert result["format"] == "original"
    assert destination.read_bytes() == b"source clip"
    assert source.read_bytes() == b"source clip"


def test_original_export_preserves_non_mp4_container(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    source = tmp_path / "source.mov"
    destination = tmp_path / "copy.mov"
    source.write_bytes(b"source clip")
    clip_id, _, _ = storage.discover_clip(source, "mov-export-fingerprint")

    result = backend.dispatch("exportClip", {
        "clipId": clip_id,
        "destination": str(destination),
    })

    assert result["format"] == "original"
    assert destination.read_bytes() == source.read_bytes()


def only_old_video_model(backend, monkeypatch):
    """A library whose video model was replaced by an update, with the other two in place."""
    downloads = backend.model_downloads

    def snapshot(repo_id, **kwargs):
        if "Qwen" in repo_id:
            raise FileNotFoundError(repo_id)
        return str(downloads.cache_dir)

    downloads._snapshot_download = snapshot
    (downloads.cache_dir / "models--mlx-community--Qwen2.5-VL-7B-Instruct-4bit" / "snapshots" / "old").mkdir(parents=True)
    (downloads.cache_dir / "models--mlx-community--Qwen2.5-VL-7B-Instruct-4bit" / "snapshots" / "old" / "config.json").touch()

    class Search(FakeEmbeddingProvider):
        is_loaded = False

        def __init__(self, path):
            super().__init__()

        def embed(self, texts):
            self.is_loaded = True
            return super().embed(texts)

        def unload(self):
            self.is_loaded = False

    monkeypatch.setattr("clipvault.providers.mlx.MLXEmbeddingProvider", Search)


def test_old_video_model_still_searches_and_asks_for_the_new_one(tmp_path: Path, monkeypatch):
    storage = Storage(tmp_path / "data")
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    _, job_id, _ = storage.discover_clip(source, "print")
    first = Backend(storage, fake_provider_factory)
    first.media = FakeMedia()
    first.dispatch("processQueueNow", {})
    assert storage.get_job(job_id)["state"] == JobState.COMPLETE

    # The results stand in for real ones, which an engine with real models keeps.
    monkeypatch.setattr("clipvault.fake_mode.discard_results", lambda _storage: 0)
    backend = Backend(storage)
    only_old_video_model(backend, monkeypatch)
    vision = next(row for row in backend.dispatch("getModelStatus", {}) if row["key"] == "vision")
    assert vision["state"] == "missing" and "replaces Qwen2.5-VL 7B" in vision["notice"]

    found = backend.dispatch("searchWithStatus", {"query": "clip"})
    assert [clip["id"] for clip in found["clips"]] == [1] and found["warning"] == ""
    logged = lambda: [entry for entry in backend.dispatch("listLogs", {})["entries"]
                      if entry["source"] == "models" and entry["level"] != "info"]
    assert logged() == []
    runtime = backend.dispatch("getModelRuntimeStatus", {})
    assert [m["key"] for m in runtime["models"] if m["loaded"]] == ["embedding"]
    backend.dispatch("unloadModels", {})
    assert backend.dispatch("getModelRuntimeStatus", {})["state"] == "unloaded"

    for method, params in (("processJobs", {"jobIds": [job_id]}), ("loadModels", {})):
        with pytest.raises(RuntimeError, match="replaces Qwen2.5-VL 7B"):
            backend.dispatch(method, params)
    assert {(entry["code"], entry["action"]) for entry in logged()} == {("models_missing", "downloadModels")}
    assert storage.get_job(job_id)["state"] == JobState.COMPLETE
    assert len(backend.dispatch("listClips", {})) == 1


def test_a_search_keeps_its_model_while_indexing_starts(tmp_path: Path, monkeypatch):
    """The new video model can arrive while a search is still using the search model."""
    backend = Backend(Storage(tmp_path / "data"))
    only_old_video_model(backend, monkeypatch)
    search = backend.search_model()
    search.embed(["clip"])
    backend.provider_factory = fake_provider_factory

    assert backend.providers()[2] is search and search.is_loaded
    assert backend.search_model() is search
    backend.dispatch("unloadModels", {})
    assert not search.is_loaded


def test_missing_search_model_is_named_as_the_reason(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"))

    def missing(repo_id, **kwargs):
        raise FileNotFoundError(repo_id)

    backend.model_downloads._snapshot_download = missing
    assert "BGE Small" in backend.dispatch("searchWithStatus", {"query": "clip"})["warning"]
    assert backend.dispatch("listLogs", {})["entries"][0]["code"] == "search_words_only"
