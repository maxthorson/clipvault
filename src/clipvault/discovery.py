from __future__ import annotations

import sqlite3
import time
from dataclasses import dataclass
from pathlib import Path

from clipvault import recorders
from clipvault.domain import JobState
from clipvault.fingerprint import FINGERPRINT_VERSION, fingerprint_file
from clipvault.storage import Storage


SKIP_DIRECTORIES = {"thumbs", "thumbnail", "thumbnails", ".recycle", "$recycle.bin", "system volume information"}
FORMATS = ("MP4", "MOV", "M4V", "MKV", "WebM", "FLV", "TS")
SUPPORTED_VIDEO_EXTENSIONS = frozenset(f".{name.lower()}" for name in FORMATS)
# These can be read while they are still being written, so half a clip looks whole.
STREAMED = frozenset({".mkv", ".webm", ".flv", ".ts"})
STEAM_PIECES = frozenset({".mpd", ".m4s"})


def _is_video(path: Path) -> bool:
    suffix = path.suffix.lower()
    if suffix != ".ts":
        return suffix in SUPPORTED_VIDEO_EXTENSIONS
    # TypeScript shares this extension. A transport stream repeats 0x47 every 188 bytes.
    try:
        with path.open("rb") as source:
            head = source.read(189)
    except OSError:
        return False
    return len(head) == 189 and head[0] == head[188] == 0x47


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
        self.notices: list[str] = []  # What the last folder scan could not add.

    def find_videos(self, root: Path) -> list[Path]:
        if not root.exists() or not root.is_dir():
            raise ValueError(f"clip folder does not exist: {root}")
        results = []
        steam = 0
        for path in root.rglob("*"):
            if any(part.lower() in SKIP_DIRECTORIES for part in path.parts):
                continue
            if path.name == "session.mpd":
                steam += 1
            elif (path.suffix.lower() in SUPPORTED_VIDEO_EXTENSIONS and path.is_file()
                    and not recorders.skipped(path) and _is_video(path)):
                results.append(path)
        self.notices = [recorders.steam_notice(steam)] if steam else []
        return sorted(results)

    def find_mp4s(self, root: Path) -> list[Path]:
        """Backward-compatible alias for callers predating multi-format support."""
        return self.find_videos(root)

    def scan(self, root: Path, *, assume_stable: bool = False, now: float | None = None) -> list[int]:
        timestamp = time.monotonic() if now is None else now
        present = set(self.find_videos(root))
        known = self._known_files(root)
        discovered_jobs = self._scan_paths(
            present - known, assume_stable=assume_stable, timestamp=timestamp,
            include_existing=False,
        )
        self._observations = {path: value for path, value in self._observations.items() if path in present}
        return discovered_jobs

    def _known_files(self, root: Path) -> set[Path]:
        """Files the library already holds exactly as they are now.

        The folder is checked every few seconds. Fingerprinting every clip each time
        keeps an external drive busy, and the app waits behind it.
        """
        base = root.resolve()
        with self.storage.connect() as connection:
            rows = connection.execute(
                """SELECT c.filepath,c.size,c.mtime FROM clips c JOIN jobs j ON j.clip_id=c.id
                WHERE c.availability='available' AND j.state!=? AND c.fingerprint LIKE ?""",
                (JobState.UNAVAILABLE.value, FINGERPRINT_VERSION + ":%"),
            ).fetchall()
        known = set()
        for filepath, size, mtime in rows:
            try:
                path = root / Path(filepath).relative_to(base)
                stat = path.stat()
            except (OSError, ValueError):
                continue
            if stat.st_size == size and stat.st_mtime == mtime:
                known.add(path)
        return known

    def scan_files(
        self, paths: list[Path], *, assume_stable: bool = False, now: float | None = None
    ) -> list[int]:
        """Discover only the explicitly supplied supported video files.

        Existing jobs are returned as well as newly-created jobs so a bounded
        selection can be used to exercise the resumable pipeline again.
        """
        unique_paths = sorted({path.expanduser().resolve() for path in paths})
        if not unique_paths:
            raise ValueError("choose at least one video clip")
        for path in unique_paths:
            if not path.exists() or not path.is_file():
                raise ValueError(f"clip does not exist: {path}")
            if path.suffix.lower() in STEAM_PIECES:
                raise ValueError(f"Steam recordings come in pieces. {recorders.STEAM_HELP}")
            if not _is_video(path):
                supported = ", ".join(sorted(SUPPORTED_VIDEO_EXTENSIONS))
                raise ValueError(f"clip format is not supported ({supported}): {path}")
            if any(part.lower() in SKIP_DIRECTORIES for part in path.parts):
                raise ValueError(f"clip is inside a skipped directory: {path}")
        # A whole Medal folder can be selected at once, sound files included.
        clips = [path for path in unique_paths if not recorders.sound_only(path)]
        if not clips:
            raise ValueError("these files only hold a clip's sound. Choose the clip itself")
        timestamp = time.monotonic() if now is None else now
        return self._scan_paths(
            clips, assume_stable=assume_stable, timestamp=timestamp,
            include_existing=True,
        )

    def _scan_paths(
        self, paths: set[Path] | list[Path], *, assume_stable: bool,
        timestamp: float, include_existing: bool,
    ) -> list[int]:
        discovered_jobs = []
        growing = unread = 0
        for path in paths:
            try:
                stat = path.stat()
            except OSError:
                if include_existing:
                    raise
                unread += 1
                continue
            if (not include_existing and path.suffix.lower() in STREAMED
                    and 0 <= time.time() - stat.st_mtime < self.stable_seconds):
                growing += 1
                continue
            previous = self._observations.get(path)
            if previous is None or previous.size != stat.st_size or previous.mtime != stat.st_mtime:
                self._observations[path] = Observation(stat.st_size, stat.st_mtime, timestamp)
                if not assume_stable:
                    continue
            observation = self._observations[path]
            if not assume_stable and timestamp - observation.unchanged_since < self.stable_seconds:
                continue
            try:
                fingerprint = fingerprint_file(path)
                _, job_id, created = self.storage.discover_clip(
                    path, fingerprint, requeue_unavailable=True
                )
            except (OSError, sqlite3.IntegrityError):
                if include_existing:
                    raise
                unread += 1  # One bad file must not hide the others.
                continue
            if created or include_existing:
                discovered_jobs.append(job_id)
        if growing:
            self.notices.append(("1 recording is" if growing == 1 else f"{growing} recordings are")
                                + " still being saved. Scan again in a minute.")
        if unread:
            self.notices.append(("1 file" if unread == 1 else f"{unread} files")
                                + " could not be read. Check the drive, then scan again.")
        return discovered_jobs
