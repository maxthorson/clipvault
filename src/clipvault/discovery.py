from __future__ import annotations

import time
from dataclasses import dataclass
from pathlib import Path

from clipvault.fingerprint import fingerprint_file
from clipvault.storage import Storage


SKIP_DIRECTORIES = {"thumbs", "thumbnail", "thumbnails", ".recycle", "$recycle.bin", "system volume information"}


@dataclass(slots=True)
class Observation:
    size: int
    mtime: float
    unchanged_since: float


class DiscoveryService:
    def __init__(self, storage: Storage, stable_seconds: float = 30.0):
        self.storage = storage
        self.stable_seconds = stable_seconds
        self._observations: dict[Path, Observation] = {}

    def find_mp4s(self, root: Path) -> list[Path]:
        if not root.exists() or not root.is_dir():
            raise ValueError(f"clip folder does not exist: {root}")
        results = []
        for path in root.rglob("*"):
            if any(part.lower() in SKIP_DIRECTORIES for part in path.parts):
                continue
            if path.is_file() and path.suffix.lower() == ".mp4":
                results.append(path)
        return sorted(results)

    def scan(self, root: Path, *, assume_stable: bool = False, now: float | None = None) -> list[int]:
        timestamp = time.monotonic() if now is None else now
        discovered_jobs = []
        present = set(self.find_mp4s(root))
        for path in present:
            stat = path.stat()
            previous = self._observations.get(path)
            if previous is None or previous.size != stat.st_size or previous.mtime != stat.st_mtime:
                self._observations[path] = Observation(stat.st_size, stat.st_mtime, timestamp)
                if not assume_stable:
                    continue
            observation = self._observations[path]
            if not assume_stable and timestamp - observation.unchanged_since < self.stable_seconds:
                continue
            fingerprint = fingerprint_file(path)
            _, job_id, created = self.storage.discover_clip(path, fingerprint)
            if created:
                discovered_jobs.append(job_id)
        self._observations = {path: value for path, value in self._observations.items() if path in present}
        return discovered_jobs
