from pathlib import Path

from clipvault.discovery import DiscoveryService
from clipvault.fingerprint import fingerprint_file
from clipvault.monitoring import BackgroundCoordinator
from clipvault.storage import Storage


def test_coordinator_waits_for_game_exit_and_cooldown(tmp_path: Path):
    now = [0.0]
    storage = Storage(tmp_path / "data")
    storage.set_setting("gameBundleIDs", ["com.example.game"])
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    storage.discover_clip(source, fingerprint_file(source))
    calls = []
    coordinator = BackgroundCoordinator(
        storage, DiscoveryService(storage), lambda: calls.append("processed"),
        lambda _event, _payload: None, clock=lambda: now[0], cooldown_seconds=60,
    )

    coordinator.set_game_active(True)
    coordinator.tick()
    assert calls == []
    coordinator.set_game_active(False)
    now[0] = 59
    coordinator.tick()
    assert calls == []
    now[0] = 60
    coordinator.tick()
    assert calls == ["processed"]


def test_coordinator_reports_source_disconnect_and_reconnect_once(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    source = tmp_path / "removable-drive"
    storage.set_setting("clipsFolder", str(source))
    events = []
    coordinator = BackgroundCoordinator(
        storage,
        DiscoveryService(storage),
        lambda: None,
        lambda event, payload: events.append((event, payload)),
    )

    coordinator.tick()
    coordinator.tick()
    source.mkdir()
    coordinator.tick()

    availability = [payload for event, payload in events if event == "sourceAvailability"]
    assert [value["available"] for value in availability] == [False, True]
