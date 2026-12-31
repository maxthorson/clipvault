from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import time
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Callable, Iterable

from clipvault.providers.mlx import VISION_MODEL, VISION_REVISION


ProgressCallback = Callable[[dict[str, Any]], None]


def default_models_root() -> Path:
    if override := os.environ.get("CLIPVAULT_DATA_DIR"):
        return Path(override) / "models"
    application_support = Path.home() / "Library" / "Application Support"
    canonical = application_support / "Clipvault" / "models"
    legacy = application_support / "ClipVault" / "models"
    return legacy if legacy.exists() and not canonical.exists() else canonical


def progress_bar_type(callback: ProgressCallback, key: str):
    """Create a Hugging Face-compatible tqdm class that relays file progress."""
    from tqdm.auto import tqdm

    class ModelProgressBar(tqdm):
        _last_emit_at = 0.0

        def update(self, amount: int | float = 1):
            displayed = super().update(amount)
            now = time.monotonic()
            description = str(self.desc or "")
            finished = bool(self.total and self.n >= self.total)
            if (
                str(self.unit or "") == "B"
                and description.startswith("Downloading bytes")
                and (finished or now - self._last_emit_at >= 0.5)
            ):
                self._last_emit_at = now
                callback({
                    "phase": "fileProgress",
                    "key": key,
                    "description": description,
                    "completedUnits": int(self.n),
                    "totalUnits": int(self.total or 0),
                    "unit": "B",
                })
            return displayed

    return ModelProgressBar


@dataclass(frozen=True)
class ModelSpec:
    key: str
    display_name: str
    repo_id: str
    revision: str | None = None
    ignore_patterns: tuple[str, ...] = ("*.onnx", "*.gguf", "*.bin")
    download_size: str = ""


# Models used by earlier versions. Clips made with them stay in the library.
RETIRED_MODELS = {
    "vision": {"mlx-community/Qwen2.5-VL-7B-Instruct-4bit": "Qwen2.5-VL 7B 4-bit"},
}

DEFAULT_MODELS = (
    ModelSpec("vision", "Qwen3.5 9B 4-bit", VISION_MODEL, VISION_REVISION, download_size="6 GB"),
    ModelSpec("transcription", "Whisper large-v3-turbo", "mlx-community/whisper-large-v3-turbo"),
    ModelSpec("embedding", "BGE Small English v1.5", "BAAI/bge-small-en-v1.5"),
    ModelSpec("decision-primary", "Laya typed decisions (MLX)", "aac6fef/laya-mlx"),
    ModelSpec("decision-challenger", "GLiClass Edge v3", "knowledgator/gliclass-edge-v3.0"),
)


def model_names() -> dict[str, str]:
    """The name shown for each model id a clip or a log entry can mention."""
    names = {repo_id: name for retired in RETIRED_MODELS.values() for repo_id, name in retired.items()}
    names.update((spec.repo_id, spec.display_name) for spec in DEFAULT_MODELS)
    names["bge-small"] = names["BAAI/bge-small-en-v1.5"]
    return names


# Where the commit of each model without a fixed revision is written down the first time it is found, so
# later lookups and downloads keep using that commit instead of whatever the model's owner publishes next.
REVISIONS_FILE = "model-revisions.json"
_COMMIT = re.compile(r"[0-9a-f]{40}")


class ModelDownloadError(RuntimeError):
    pass


class OfflineModelError(ModelDownloadError):
    pass


class InsufficientDiskSpace(ModelDownloadError):
    pass


class ModelDownloadManager:
    """Own explicit, resumable Hugging Face model downloads for Clipvault."""

    def __init__(
        self,
        root: Path,
        specs: Iterable[ModelSpec] = DEFAULT_MODELS,
        *,
        snapshot_download: Callable[..., Any] | None = None,
        disk_usage: Callable[[Path], Any] = shutil.disk_usage,
        sleep: Callable[[float], None] = time.sleep,
    ):
        self.root = root.expanduser().resolve()
        self.cache_dir = self.root / "huggingface"
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.specs = {spec.key: spec for spec in specs}
        self._snapshot_download = snapshot_download
        self._disk_usage = disk_usage
        self._sleep = sleep
        self._recorded = self._read_recorded()

    def _read_recorded(self) -> dict[str, str]:
        try:
            data = json.loads((self.root / REVISIONS_FILE).read_text())
        except (OSError, ValueError):
            return {}
        if not isinstance(data, dict):
            return {}
        return {str(repo): str(sha) for repo, sha in data.items() if _COMMIT.fullmatch(str(sha))}

    def revision(self, key: str) -> str | None:
        """The commit a model is fixed to: its spec's own, or the one first found on this computer."""
        spec = self._spec(key)
        return spec.revision or self._recorded.get(spec.repo_id)

    def _remember(self, spec: ModelSpec, path: Any) -> None:
        if spec.revision or spec.repo_id in self._recorded:
            return
        commit = Path(str(path)).name
        if not _COMMIT.fullmatch(commit):
            return
        self._recorded[spec.repo_id] = commit
        target = self.root / REVISIONS_FILE
        temporary = target.with_suffix(".tmp")
        temporary.write_text(json.dumps(self._recorded, indent=2, sort_keys=True) + "\n")
        os.replace(temporary, target)

    @staticmethod
    def offline_requested() -> bool:
        truthy = {"1", "true", "yes", "on"}
        return any(
            os.environ.get(name, "").casefold() in truthy
            for name in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "CLIPVAULT_OFFLINE")
        )

    def _download(self, repo_id: str, **kwargs: Any) -> Any:
        if self._snapshot_download is None:
            from huggingface_hub import snapshot_download

            self._snapshot_download = snapshot_download
        return self._snapshot_download(repo_id, **kwargs)

    def local_path(self, key: str) -> Path:
        spec = self._spec(key)
        try:
            value = self._download(
                spec.repo_id,
                revision=self.revision(key),
                cache_dir=self.cache_dir,
                local_files_only=True,
                ignore_patterns=list(spec.ignore_patterns),
            )
        except Exception as error:
            raise ModelDownloadError(
                self.upgrade_notice(key)
                or f"{spec.display_name} is not downloaded. Open Settings and download models first."
            ) from error
        self._remember(spec, value)
        return Path(value)

    def upgrade_notice(self, key: str) -> str:
        """Explain a missing model to someone who still has the one it replaced."""
        spec = self._spec(key)
        for repo_id, name in RETIRED_MODELS.get(key, {}).items():
            snapshots = self.cache_dir / f"models--{repo_id.replace('/', '--')}" / "snapshots"
            if snapshots.is_dir() and any(snapshots.iterdir()):
                size = f" (about {spec.download_size})" if spec.download_size else ""
                return (f"{spec.display_name} is not downloaded. It replaces {name}. Download it in Settings{size} "
                        "to index new clips. Clips you already have keep working.")
        return ""

    def status(self) -> list[dict[str, Any]]:
        rows = []
        for spec in self.specs.values():
            try:
                path = self.local_path(spec.key)
                state, message = "ready", "Available offline"
            except ModelDownloadError as error:
                path, state, message = None, "missing", str(error)
            rows.append({
                **asdict(spec),
                "revision": self.revision(spec.key),
                "state": state,
                "local_path": str(path) if path else "",
                "message": message,
                "notice": "" if path else self.upgrade_notice(spec.key),
            })
        return rows

    def plan(self, keys: Iterable[str] | None = None) -> list[dict[str, Any]]:
        selected = self._selected(keys)
        if self.offline_requested():
            ready = {row["key"]: row for row in self.status()}
            missing = [spec.display_name for spec in selected if ready[spec.key]["state"] != "ready"]
            if missing:
                raise OfflineModelError("Offline mode is enabled and models are missing: " + ", ".join(missing))
            return []
        plans = []
        for spec in selected:
            files = self._download(
                spec.repo_id,
                revision=self.revision(spec.key),
                cache_dir=self.cache_dir,
                dry_run=True,
                ignore_patterns=list(spec.ignore_patterns),
            )
            required = sum(
                int(getattr(item, "file_size", 0) or 0)
                for item in files
                if not bool(getattr(item, "is_cached", False))
            )
            plans.append({"key": spec.key, "repo_id": spec.repo_id, "required_bytes": required})
        required = sum(item["required_bytes"] for item in plans)
        free = int(self._disk_usage(self.cache_dir).free)
        reserve = max(2_000_000_000, required // 10)
        if required + reserve > free:
            raise InsufficientDiskSpace(
                f"Models need {required:,} bytes plus {reserve:,} bytes of working space; "
                f"only {free:,} bytes are free."
            )
        return plans

    def download_all(
        self,
        keys: Iterable[str] | None = None,
        *,
        progress: ProgressCallback | None = None,
        retries: int = 3,
    ) -> list[dict[str, Any]]:
        selected = self._selected(keys)
        callback = progress or (lambda _event: None)
        plan_rows = self.plan(spec.key for spec in selected)
        if self.offline_requested():
            callback({"phase": "complete", "completedBytes": 0, "totalBytes": 0})
            return self.status()
        plans = {item["key"]: item for item in plan_rows}
        total = sum(item["required_bytes"] for item in plans.values())
        completed = 0
        callback({"phase": "planned", "requiredBytes": total, "modelCount": len(selected)})
        for index, spec in enumerate(selected, 1):
            planned = plans[spec.key]["required_bytes"]
            callback({
                "phase": "downloading", "key": spec.key, "displayName": spec.display_name,
                "modelIndex": index, "modelCount": len(selected), "requiredBytes": planned,
                "completedBytes": completed, "totalBytes": total,
            })
            for attempt in range(1, retries + 1):
                try:
                    value = self._download(
                        spec.repo_id,
                        revision=self.revision(spec.key),
                        cache_dir=self.cache_dir,
                        local_files_only=False,
                        ignore_patterns=list(spec.ignore_patterns),
                        tqdm_class=progress_bar_type(callback, spec.key),
                    )
                    self._remember(spec, value)
                    break
                except Exception as error:
                    if attempt >= retries:
                        callback({"phase": "failed", "key": spec.key, "message": str(error)})
                        raise ModelDownloadError(
                            f"Failed to download {spec.display_name} after {retries} attempts: {error}"
                        ) from error
                    callback({
                        "phase": "retrying", "key": spec.key, "attempt": attempt + 1,
                        "maxAttempts": retries, "message": str(error),
                    })
                    self._sleep(float(2 ** (attempt - 1)))
            completed += planned
            callback({
                "phase": "modelComplete", "key": spec.key, "displayName": spec.display_name,
                "modelIndex": index, "modelCount": len(selected), "completedBytes": completed,
                "totalBytes": total,
            })
        callback({"phase": "complete", "completedBytes": completed, "totalBytes": total})
        return self.status()

    def _spec(self, key: str) -> ModelSpec:
        try:
            return self.specs[key]
        except KeyError as error:
            raise ValueError(f"unknown model key: {key}") from error

    def _selected(self, keys: Iterable[str] | None) -> list[ModelSpec]:
        if keys is None:
            return list(self.specs.values())
        values = list(dict.fromkeys(keys))
        return [self._spec(key) for key in values]


def main() -> int:
    parser = argparse.ArgumentParser(description="Explicitly download Clipvault's pinned local models.")
    parser.add_argument(
        "--root",
        type=Path,
        default=default_models_root(),
        help="Model storage root (defaults to Clipvault Application Support).",
    )
    parser.add_argument(
        "keys",
        nargs="*",
        choices=tuple(spec.key for spec in DEFAULT_MODELS),
        help="Optional model keys; omission downloads all MVP models.",
    )
    args = parser.parse_args()
    manager = ModelDownloadManager(args.root)
    statuses = manager.download_all(
        args.keys or None,
        progress=lambda event: print(json.dumps(event), flush=True),
    )
    print(json.dumps({"models": statuses}), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
