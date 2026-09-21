from pathlib import Path

import pytest

from clipvault import PROTOCOL_VERSION
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage


def test_handshake_and_game_gate(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    result = backend.dispatch("handshake", {"protocolVersion": PROTOCOL_VERSION})
    assert result["protocolVersion"] == PROTOCOL_VERSION
    backend.dispatch("setGameActivity", {"active": True})
    assert backend.dispatch("processQueueNow", {}) == {"started": False, "reason": "game_running"}


def test_handshake_rejects_other_protocol(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    with pytest.raises(ValueError):
        backend.dispatch("handshake", {"protocolVersion": 999})
