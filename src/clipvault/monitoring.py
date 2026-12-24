from __future__ import annotations

import threading
import time
from pathlib import Path
from typing import Callable

from clipvault.discovery import DiscoveryService
from clipvault.domain import JobState
from clipvault.storage import Storage


class BackgroundCoordinator:
    """Polls for stable clips and runs them after the post-game cooldown."""

    def __init__(
        self, storage: Storage, discovery: DiscoveryService,
        process_queue: Callable[[], object], emit: Callable[[str, dict], None],
        *, poll_seconds: float = 5.0, cooldown_seconds: float = 60.0,
        clock: Callable[[], float] = time.monotonic,
        pictures: Callable[[], object] | None = None,
    ):
        self.storage = storage
        self.discovery = discovery
        self.process_queue = process_queue
        self.emit = emit
        self.poll_seconds = poll_seconds
        self.cooldown_seconds = cooldown_seconds
        self.clock = clock
        self.pictures = pictures
        self._game_active = bool(storage.get_setting("gameActive", False))
        self._inactive_since = None if self._game_active else self.clock()
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._source_unavailable = False

    def set_game_active(self, active: bool) -> None:
        if active:
            self._inactive_since = None
        elif self._game_active or self._inactive_since is None:
            self._inactive_since = self.clock()
        self._game_active = active

    def tick(self) -> None:
        folder = self.storage.get_setting("clipsFolder", "")
        if folder:
            source = Path(folder)
            if not source.is_dir():
                if not self._source_unavailable:
                    self.emit("sourceAvailability", {
                        "available": False,
                        "path": str(source),
                        "message": "The configured clips folder is unavailable.",
                    })
                self._source_unavailable = True
                return
            if self._source_unavailable:
                self.emit("sourceAvailability", {
                    "available": True,
                    "path": str(source),
                    "message": "The configured clips folder is available again.",
                })
            self._source_unavailable = False
            jobs = self.discovery.scan(source)
            if jobs:
                self.emit("libraryChanged", {"newJobIds": jobs})
        if self.pictures and not self._game_active and not self.storage.get_setting("paused", False):
            self.pictures()
        watched_games = self.storage.get_setting("gameBundleIDs", [])
        queued = self.storage.list_jobs([JobState.QUEUED, JobState.FAILED_RETRYABLE])
        ready = (
            bool(watched_games) and bool(queued) and not self._game_active
            and not self.storage.get_setting("paused", False)
            and self._inactive_since is not None
            and self.clock() - self._inactive_since >= self.cooldown_seconds
        )
        if ready:
            self.emit("batchChanged", {"state": "starting", "count": len(queued)})
            result = self.process_queue()
            self.emit("batchChanged", {"state": "finished", "result": result})
            self._inactive_since = self.clock()

    @property
    def stopping(self) -> bool:
        return self._stop.is_set()

    def start(self) -> None:
        if self._thread and self._thread.is_alive():
            return
        self._stop.clear()

        def loop():
            while not self._stop.wait(self.poll_seconds):
                try:
                    self.tick()
                except Exception as error:
                    self.emit("backendError", {"code": type(error).__name__, "message": str(error)})

        self._thread = threading.Thread(target=loop, name="clipvault-monitor", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()
        if self._thread and self._thread is not threading.current_thread():
            self._thread.join(timeout=self.poll_seconds + 1)
