from pathlib import Path

import pytest

from clipvault import PROTOCOL_VERSION
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage


def test_handshake_and_game_gate(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    result = backend.dispatch("handshake", {"protocolVersion": PROTOCOL_VERSION})
    assert result["protocolVersion"] == PROTOCOL_VERSION
    assert result["schemaVersion"] == 2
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
