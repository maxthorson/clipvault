from __future__ import annotations

import hashlib
from pathlib import Path


FINGERPRINT_VERSION = "sha256-edge-1m-v1"
CHUNK_SIZE = 1024 * 1024


def fingerprint_file(path: Path) -> str:
    """Fingerprint size plus the first and last MiB without modifying the file."""
    size = path.stat().st_size
    digest = hashlib.sha256()
    digest.update(FINGERPRINT_VERSION.encode("ascii"))
    digest.update(str(size).encode("ascii"))
    with path.open("rb") as source:
        digest.update(source.read(CHUNK_SIZE))
        if size > CHUNK_SIZE * 2:
            source.seek(-CHUNK_SIZE, 2)
            digest.update(source.read(CHUNK_SIZE))
    return f"{FINGERPRINT_VERSION}:{digest.hexdigest()}"
