from __future__ import annotations

import gc
import importlib.util
import json
import os
import platform
import queue
import shutil
import sqlite3
import sys
import threading
import time
from collections import Counter
from datetime import datetime, timezone
from functools import partial
from pathlib import Path
from typing import Any, Callable

from clipvault import PROTOCOL_VERSION, __version__, activity, fake_mode, games, hud, logbook, organize
from clipvault.discovery import FORMATS, DiscoveryService
from clipvault.domain import JobState
from clipvault.media import FFmpegMedia, MediaError
from clipvault.model_downloads import ModelDownloadError, ModelDownloadManager
from clipvault.monitoring import BackgroundCoordinator
from clipvault.pipeline import IndexEngine, rules
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.search import SearchService
from clipvault.storage import SCHEMA_VERSION, Storage
from clipvault.taxonomy import TaxonomyEngine


def default_data_dir() -> Path:
    override = os.environ.get("CLIPVAULT_DATA_DIR")
    if override:
        return Path(override)
    canonical, legacy = fake_mode.standard_folders()
    return legacy if legacy.exists() and not canonical.exists() else canonical


# Playback copies are made again when needed, so only recent ones are kept.
PLAYBACK_BYTES = 10_000_000_000
# These can take seconds, and the app must keep getting answers meanwhile.
SLOW_METHODS = {"getPlayback", "exportClip", "downloadModels", "getModelStatus", "scanLibrary", "scanFiles"}
# These use the models, so they take turns on one thread of their own.
MODEL_METHODS = {"searchWithStatus", "loadModels", "unloadModels"}

# Stopping is for the whole scan, so the clip it interrupted is still wanted.
PENDING = (JobState.QUEUED, JobState.CANCELLED, JobState.FAILED_RETRYABLE)


class Backend:
    _provider_keys = ("vision", "transcription", "embedding")

    def __init__(
        self,
        storage: Storage,
        provider_factory: Callable[[], tuple] | None = None,
        taxonomy_factory: Callable[[Any], TaxonomyEngine] | None = None,
        shadow_taxonomy_factory: Callable[[Any], tuple[TaxonomyEngine, ...]] | None = None,
    ):
        self.storage = storage
        self.discovery = DiscoveryService(storage)
        self.media = FFmpegMedia()
        self.provider_factory = provider_factory or self._mlx_providers
        self.taxonomy_factory = taxonomy_factory or (lambda _embeddings: TaxonomyEngine())
        self.shadow_taxonomy_factory = shadow_taxonomy_factory or (
            self._available_mlx_taxonomies
            if provider_factory is None else (lambda _embeddings: ())
        )
        self.model_downloads = ModelDownloadManager(storage.data_dir / "models")
        self._providers = None
        self._providers_lock = threading.RLock()
        self._search_only = None
        self._taxonomy_engine = None
        self._shadow_taxonomy_engines = None
        self._batch_state_lock = threading.Lock()
        self._playback_lock = threading.Lock()
        self._batch_active = False
        self._batch_cancel = threading.Event()
        self._batch_thread: threading.Thread | None = None
        self.emit: Callable[[str, dict], None] = lambda _event, _payload: None
        self.log = logbook.Logbook(storage, lambda event, payload: self.emit(event, payload))
        self._last_background: tuple[str, list[int]] = ("", [])
        self._poll_error: tuple[str, float] = ("", 0.0)
        self.coordinator = BackgroundCoordinator(
            storage, self.discovery, lambda: self.process_queue({"background": True}),
            self._background_event, pictures=self.make_pictures,
        )
        self._no_picture: set[tuple] = set()
        self._outdated: set[int] = set()
        self._read_again: set[int] = set()
        self._dark: list[dict[str, Any]] | None = None
        for clip in storage.recovered:
            level, source, message, _, action = activity.PROBLEMS["interrupted"]
            self.log.add(level, source, "interrupted", message, clip=clip, action=action)
        self.test_models = provider_factory is fake_provider_factory
        if self.test_models:
            storage.set_setting(fake_mode.MARK, True)
        else:
            try:
                fake_mode.repair(storage, self.log)
            except sqlite3.Error as error:  # Another engine may be busy. The next start tries again.
                self.log.add("error", "library", "repair_failed",
                             "The library could not be checked for results that need to be made again. "
                             "Restart Clipvault to try again.", error=error)

    def make_pictures(self, seconds: float = 4.0) -> int:
        """Give clips without a picture one, a few at a time and newest first.

        This covers waiting clips, and clips whose picture was lost or never made. Runs
        between folder checks, so a large library does not hold anything else up.
        """
        if not (shutil.which(self.media.ffmpeg) and shutil.which(self.media.ffprobe)):
            return 0
        began, made = time.monotonic(), 0
        waiting = self.storage.clips_without_picture()
        if self._dark is None:
            # Pictures made before black frames were passed over get one more try.
            self._dark = [] if self.storage.get_setting("picturesChecked", False) else self.storage.dark_pictures()
        for clip in waiting + self._dark:
            key = clip["id"], clip["fingerprint"]
            source = Path(clip["filepath"])
            if key in self._no_picture or not source.is_file():
                continue
            if time.monotonic() - began > seconds or self.coordinator.stopping:
                break
            self._no_picture.add(key)  # One try for each start of the engine.
            try:
                duration = clip["duration"] or self.media.probe(source).duration
                self.media.extract_thumbnail(source, self.storage.thumbnail_file(clip["id"]), duration)
                made += 1
            except (MediaError, OSError, ValueError):
                continue
        else:
            self.storage.set_setting("picturesChecked", True)
        if made:
            self.emit("libraryChanged", {"newJobIds": []})
        return made

    def _background_event(self, event: str, payload: dict[str, Any]) -> None:
        self.emit(event, payload)
        if event == "sourceAvailability" and not payload["available"]:
            self.log.add("warning", "library", "folder_unavailable",
                         "The clips folder is not available, so new clips cannot be found. Its drive may be disconnected.",
                         action="chooseFolder")
        elif event == "sourceAvailability":
            self.log.add("info", "library", "folder_available", "The clips folder is available again.")
        elif event == "backendError":
            # The folder is checked every few seconds. Report a lasting problem now and then.
            said = f"{payload['code']}: {payload['message']}"
            previous, at = self._poll_error
            if said != previous or time.monotonic() - at > 600:
                self._poll_error = (said, time.monotonic())
                self.log.add("warning", "library", "check_failed",
                             "The last check for new clips did not finish. Clipvault will keep trying.",
                             said, action="rescan")

    def _mlx_providers(self):
        from clipvault.providers.mlx import MLXEmbeddingProvider, MLXTranscriptionProvider, MLXVisionProvider

        return (
            MLXVisionProvider(self.model_downloads.local_path("vision")),
            MLXTranscriptionProvider(self.model_downloads.local_path("transcription")),
            MLXEmbeddingProvider(self.model_downloads.local_path("embedding")),
        )

    def providers(self):
        # A search and a scan can both ask first. Two sets would load every model twice.
        with self._providers_lock:
            if self._providers is None:
                providers = self.provider_factory()
                if self._search_only is not None:
                    # A search may be using it on another thread, so keep it loaded.
                    providers = (*providers[:2], self._search_only)
                for key, provider in zip(self._provider_keys, providers, strict=False):
                    self._listen(key, provider)
                self._providers, self._search_only = providers, None
            return self._providers

    def _listen(self, key, provider) -> None:
        if hasattr(provider, "on_event"):
            provider.on_event = partial(logbook.model_event, self.log, key)

    def search_model(self):
        """The search model alone. It must work while a new video model is not downloaded yet."""
        with self._providers_lock:
            try:
                return self.providers()[2]
            except ModelDownloadError:
                model = self._search_only
                if model is None:
                    from clipvault.providers.mlx import MLXEmbeddingProvider

                    model = MLXEmbeddingProvider(self.model_downloads.local_path("embedding"))
                    self._listen("embedding", model)
                    self._search_only = model
                return model

    def taxonomy(self, embeddings) -> TaxonomyEngine:
        if self._taxonomy_engine is None:
            self._taxonomy_engine = self.taxonomy_factory(embeddings)
        return self._taxonomy_engine

    def _mlx_taxonomy(self, embeddings) -> TaxonomyEngine:
        from clipvault.decision_providers import (
            EmbeddingCandidateRetriever,
            GLiClassDecisionProvider,
            LayaMLXDecisionProvider,
        )
        from clipvault.taxonomy import COUNCIL_TAXONOMY_VERSION, CouncilDecisionProvider

        council = CouncilDecisionProvider(
            primary=LayaMLXDecisionProvider(self.model_downloads.local_path("decision-primary")),
            challenger=GLiClassDecisionProvider(
                self.model_downloads.local_path("decision-challenger")
            ),
            retriever=EmbeddingCandidateRetriever(embeddings),
        )
        return TaxonomyEngine(
            decision_provider=council, version=COUNCIL_TAXONOMY_VERSION
        )

    def _available_mlx_taxonomies(self, embeddings) -> tuple[TaxonomyEngine, ...]:
        """Enable the optional council only when its packages and models are present."""
        if any(importlib.util.find_spec(package) is None for package in ("laya_mlx", "gliclass")):
            return ()
        try:
            self.model_downloads.local_path("decision-primary")
            self.model_downloads.local_path("decision-challenger")
        except Exception:
            return ()
        return (self._mlx_taxonomy(embeddings),)

    def shadow_taxonomies(self, embeddings) -> tuple[TaxonomyEngine, ...]:
        if self._shadow_taxonomy_engines is None:
            try:
                self._shadow_taxonomy_engines = self.shadow_taxonomy_factory(embeddings)
            except Exception as error:
                self.emit("taxonomyShadowUnavailable", {
                    "error": type(error).__name__, "message": str(error),
                })
                self._shadow_taxonomy_engines = ()
        return self._shadow_taxonomy_engines

    def dispatch(self, method: str, params: dict[str, Any]) -> Any:
        handlers = {
            "handshake": self.handshake,
            "getSystemStatus": self.system_status,
            "getModelStatus": lambda _: self.model_downloads.status(),
            "getModelRuntimeStatus": lambda _: self.model_runtime_status(),
            "getSettings": lambda _: self.storage.all_settings(),
            "updateSettings": self.update_settings,
            "scanLibrary": self.scan_library,
            "scanFiles": self.scan_files,
            "startInitialIndex": self.process_queue,
            "startInitialIndexAsync": self.start_initial_index_async,
            "processQueueNow": self.process_queue,
            "processJobs": self.process_jobs,
            "processJobsAsync": self.process_jobs_async,
            "setGameActivity": self.set_game_activity,
            "pauseIndexing": lambda _: self._pause_indexing(),
            "resumeIndexing": lambda _: self._set_paused(False),
            "cancelBatch": self.cancel_batch,
            "retryJob": self.retry_job,
            "listJobs": lambda value: self.storage.list_jobs(value.get("states")),
            "listClips": self.list_clips,
            "getClip": lambda value: self.storage.get_clip_detail(int(value["clipId"])),
            "exportClip": self.export_clip,
            "getPlayback": self.get_playback,
            "getLibraryStats": lambda _: self.storage.library_stats(),
            "listFolders": lambda _: self.storage.list_folders(),
            "createFolder": lambda value: self.storage.create_folder(
                str(value.get("name") or ""), value.get("icon"), value.get("color")
            ),
            "updateFolder": lambda value: self.storage.update_folder(
                int(value["folderId"]), value.get("name"), value.get("icon"), value.get("color")
            ),
            "generateFolders": self.generate_folders,
            "removeAutoFolders": lambda value: {
                "removed": self.storage.remove_auto_folders(value.get("folderIds") or ())
            },
            "renameFolder": lambda value: self.storage.rename_folder(
                int(value["folderId"]), str(value.get("name") or "")
            ),
            "deleteFolder": self.delete_folder,
            "assignClipToFolder": self.assign_clip_to_folder,
            "removeClipFromFolder": self.remove_clip_from_folder,
            "setFavorite": self.set_favorite,
            "getJobActivity": lambda value: activity.job_activity(
                self.storage, self.log, int(value["jobId"])
            ),
            "listLogs": self.list_logs,
            "clearLogs": lambda _: self.log.clear(),
            "search": self.search,
            "searchWithStatus": self.search_with_status,
            "reconcileLibrary": self.scan_library,
            "downloadModels": self.download_models,
            "loadModels": self.load_models,
            "unloadModels": self.unload_models,
            "shutdown": self.shutdown,
        }
        try:
            handler = handlers[method]
        except KeyError as error:
            raise ValueError(f"unknown method: {method}") from error
        return handler(params)

    def handshake(self, params: dict[str, Any]) -> dict[str, Any]:
        requested = int(params.get("protocolVersion", PROTOCOL_VERSION))
        if requested != PROTOCOL_VERSION:
            raise ValueError(f"unsupported protocol version {requested}")
        return {
            "protocolVersion": PROTOCOL_VERSION,
            "engineVersion": __version__,
            "schemaVersion": SCHEMA_VERSION,
            "testModels": self.test_models,
        }

    def system_status(self, _: dict[str, Any]) -> dict[str, Any]:
        packages = {
            name: importlib.util.find_spec(module) is not None
            for name, module in {
                "mlx": "mlx", "mlx-vlm": "mlx_vlm", "mlx-whisper": "mlx_whisper",
                "mlx-embedding-models": "mlx_embedding_models",
            }.items()
        }
        return {
            "platform": platform.platform(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "ffmpeg": shutil.which("ffmpeg") is not None,
            "ffprobe": shutil.which("ffprobe") is not None,
            "packages": packages,
            "testModels": self.test_models,
        }

    def update_settings(self, params: dict[str, Any]) -> dict[str, Any]:
        for key, value in params.items():
            self.storage.set_setting(key, value)
        return self.storage.all_settings()

    def download_models(self, params: dict[str, Any]) -> dict[str, Any]:
        keys = params.get("keys")
        try:
            statuses = self.model_downloads.download_all(
                keys,
                progress=lambda payload: self.emit("modelDownloadProgress", payload),
            )
        except Exception as error:
            message = {
                "InsufficientDiskSpace": "The models were not downloaded because there is not enough free disk space.",
                "OfflineModelError": "The models were not downloaded because offline mode is on.",
            }.get(type(error).__name__, "The models were not downloaded. Check the internet connection, then download them again.")
            self.log.add("error", "models", "download_failed", message, action="downloadModels", error=error)
            raise
        return {"status": "complete", "models": statuses}

    def model_runtime_status(self) -> dict[str, Any]:
        if self._providers is None and self._search_only is not None:
            running = [("embedding", self._search_only)]
        else:
            running = zip(self._provider_keys, self._providers or (), strict=False)
        models = []
        for key, provider in running:
            models.append({
                "key": key,
                "loaded": bool(getattr(provider, "is_loaded", True)),
            })
        if len(models) < len(self._provider_keys):
            present = {item["key"] for item in models}
            models.extend(
                {"key": key, "loaded": False}
                for key in self._provider_keys if key not in present
            )
        loaded_count = sum(bool(item["loaded"]) for item in models)
        state = (
            "loaded" if loaded_count == len(self._provider_keys)
            else "unloaded" if loaded_count == 0
            else "partial"
        )
        return {"state": state, "loadedCount": loaded_count, "models": models}

    def load_models(self, _: dict[str, Any]) -> dict[str, Any]:
        with self._batch_state_lock:
            if self._batch_active:
                raise RuntimeError("models cannot be loaded while indexing is active")
        try:
            providers = self.providers()
            for provider in providers:
                load = getattr(provider, "load", None)
                if load is not None:
                    load()
        except Exception as error:
            self._log_start_failure(error, "The models could not be loaded")
            self._unload_models()
            raise
        return self.model_runtime_status()

    def unload_models(self, _: dict[str, Any]) -> dict[str, Any]:
        with self._batch_state_lock:
            if self._batch_active:
                raise RuntimeError("models cannot be unloaded while indexing is active")
        self._unload_models()
        return self.model_runtime_status()

    def _unload_models(self) -> None:
        providers = [*(self._providers or ()), *([self._search_only] if self._search_only else [])]
        self._providers = None
        self._search_only = None
        self._taxonomy_engine = None
        self._shadow_taxonomy_engines = None
        for provider in providers:
            unload = getattr(provider, "unload", None)
            if unload is not None:
                unload()
        gc.collect()
        mx = sys.modules.get("mlx.core")
        if mx is not None:
            mx.clear_cache()

    def _log_start_failure(self, error: Exception, what: str) -> None:
        code = activity.problem(error)
        reason, action = {
            "models_missing": ("because a model is not downloaded", "downloadModels"),
            "out_of_memory": ("because there was not enough free memory", "unloadModels"),
            "disk_full": ("because the disk is full", ""),
            "engine_incomplete": ("because part of the engine is not installed", ""),
        }.get(code, ("", ""))
        if code == "clip_failed":
            code = "start_failed"
        self.log.add("error", "models", code, " ".join(filter(None, (what, reason))) + ".",
                     action=action, error=error)

    def scan_library(self, params: dict[str, Any]) -> dict[str, Any]:
        try:
            return self._scan_library(params)
        except (OSError, ValueError) as error:
            self.log.add("warning", "library", "scan_failed",
                         "The clips folder could not be scanned. It may have moved, or its drive may be disconnected.",
                         action="chooseFolder", error=error)
            raise
        except Exception as error:
            self.log.add("warning", "library", "check_failed",
                         "The last check for new clips did not finish.", action="rescan", error=error)
            raise

    def _scan_library(self, params: dict[str, Any]) -> dict[str, Any]:
        folder = params.get("folder") or self.storage.get_setting("clipsFolder", "")
        if not folder:
            raise ValueError("clipsFolder is not configured")
        self.storage.set_setting("clipsFolder", folder)
        jobs = self.discovery.scan(Path(folder), assume_stable=bool(params.get("assumeStable", False)))
        scanned_at = datetime.now(timezone.utc).isoformat()
        self.storage.set_setting("lastScanAt", scanned_at)
        return {"newJobIds": jobs, "newCount": len(jobs), "scannedAt": scanned_at,
                "notices": self.discovery.notices}

    def scan_files(self, params: dict[str, Any]) -> dict[str, Any]:
        paths = params.get("paths")
        if not isinstance(paths, list) or not all(isinstance(path, str) for path in paths):
            raise ValueError("paths must be a list of clip file paths")
        try:
            jobs = self.discovery.scan_files(
                [Path(path) for path in paths],
                assume_stable=bool(params.get("assumeStable", False)),
            )
        except (OSError, ValueError) as error:
            self.log.add("warning", "library", "import_failed",
                         f"The chosen clips could not be added. {', '.join(FORMATS[:-1])} and {FORMATS[-1]} files "
                         "on a connected drive work.",
                         error=error)
            raise
        scanned_at = datetime.now(timezone.utc).isoformat()
        self.storage.set_setting("lastScanAt", scanned_at)
        return {"jobIds": jobs, "count": len(jobs), "scannedAt": scanned_at}

    def list_clips(self, params: dict[str, Any]) -> list[dict[str, Any]]:
        folder_id = params.get("folderId")
        return self.storage.list_clips(
            int(params.get("limit", 100)),
            int(params.get("offset", 0)),
            int(folder_id) if folder_id is not None else None,
        )

    def delete_folder(self, params: dict[str, Any]) -> dict[str, Any]:
        folder_id = int(params["folderId"])
        self.storage.delete_folder(folder_id)
        return {"deleted": True, "folderId": folder_id}

    def generate_folders(self, _: dict[str, Any]) -> dict[str, Any]:
        created = set(organize.generate(self.storage))
        folders = self.storage.list_folders()
        return {"created": [folder for folder in folders if folder["id"] in created], "folders": folders}

    def set_favorite(self, params: dict[str, Any]) -> dict[str, Any]:
        clip_id, favorite = int(params["clipId"]), bool(params.get("favorite", True))
        self.storage.set_favorite(clip_id, favorite)
        return {"clipId": clip_id, "favorite": favorite}

    def list_logs(self, params: dict[str, Any]) -> dict[str, Any]:
        return self.log.entries(
            level=params.get("level") or "", source=params.get("source") or "",
            clip_id=params.get("clipId"), before=params.get("before"),
            limit=int(params.get("limit") or 100),
        )

    def assign_clip_to_folder(self, params: dict[str, Any]) -> dict[str, Any]:
        clip_id = int(params["clipId"])
        folder_id = int(params["folderId"])
        self.storage.assign_clip_to_folder(clip_id, folder_id)
        return {"assigned": True, "clipId": clip_id, "folderId": folder_id}

    def remove_clip_from_folder(self, params: dict[str, Any]) -> dict[str, Any]:
        clip_id = int(params["clipId"])
        folder_id = int(params["folderId"])
        self.storage.remove_clip_from_folder(clip_id, folder_id)
        return {"removed": True, "clipId": clip_id, "folderId": folder_id}

    def export_clip(self, params: dict[str, Any]) -> dict[str, Any]:
        clip_id = int(params["clipId"])
        clip = self.storage.get_clip(clip_id)
        if clip is None:
            raise KeyError(f"unknown clip {clip_id}")
        source = Path(clip["filepath"]).resolve()
        destination = Path(str(params.get("destination", ""))).expanduser().resolve()
        if destination.suffix.casefold() != source.suffix.casefold():
            raise ValueError(
                f"original export must keep the {source.suffix or 'source'} file extension"
            )
        if not source.exists():
            raise FileNotFoundError(f"source clip is unavailable: {source}")
        if not destination.parent.exists() or not destination.parent.is_dir():
            raise ValueError(f"export folder does not exist: {destination.parent}")
        if source == destination:
            raise ValueError("export destination must differ from the source clip")
        if destination.exists() and not bool(params.get("overwrite", False)):
            raise FileExistsError(f"export destination already exists: {destination}")
        shutil.copy2(source, destination)
        return {
            "destination": str(destination),
            "bytes": destination.stat().st_size,
            "format": "original",
        }

    def get_playback(self, params: dict[str, Any]) -> dict[str, Any]:
        """Return a file macOS can play. The original is never changed, and export uses it."""
        clip_id = int(params["clipId"])
        clip = self.storage.get_clip(clip_id)
        if clip is None:
            raise KeyError(f"unknown clip {clip_id}")
        source = Path(clip["filepath"])
        if not source.is_file():
            raise FileNotFoundError(f"source clip is unavailable: {source}")
        with self._playback_lock:
            if self.media.plays_as_is(source):
                return {"path": str(source), "copied": False}
            folder = self.storage.data_dir / "playback"
            copy = folder / f"{clip_id}-{clip['fingerprint'].rsplit(':', 1)[-1][:16]}.mp4"
            if copy.is_file():
                copy.touch()
            else:
                folder.mkdir(exist_ok=True)
                for unfinished in folder.glob("*.partial"):  # Left when the app quit halfway.
                    unfinished.unlink()
                if shutil.disk_usage(folder).free < source.stat().st_size + 1_000_000_000:
                    raise RuntimeError("there is not enough free space to prepare this clip for playback")
                self.media.rewrap(source, copy)
            total = 0
            for old in sorted(folder.glob("*.mp4"), key=lambda p: p.stat().st_mtime, reverse=True):
                total += old.stat().st_size
                if total > PLAYBACK_BYTES and old != copy:
                    old.unlink()
        return {"path": str(copy), "copied": True}

    def set_game_activity(self, params: dict[str, Any]) -> dict[str, Any]:
        active = bool(params.get("active", False))
        self.storage.set_setting("gameActive", active)
        self.coordinator.set_game_active(active)
        return {"gameActive": active}

    def _set_paused(self, paused: bool) -> dict[str, Any]:
        self.storage.set_setting("paused", paused)
        return {"paused": paused}

    def _jobs_to_run(self) -> list[int]:
        """Waiting clips first. Then finished ones that were read with older rules."""
        jobs = self._waiting_jobs()
        # One try for each start of the engine, so a clip that fails is not tried for ever.
        # Without a text reader another look would find less than the first one did.
        again = [job for job in self.storage.outdated_jobs(rules()) if job not in self._read_again
                 ] if hud.ocr_path() or not isinstance(self.media, FFmpegMedia) else []
        self._outdated = set(again)
        if again:
            self.log.add("info", "pipeline", "rules_changed",
                         "Clips finished by an earlier version are read again, so that all clips follow the same rules. "
                         "They stay in the library meanwhile, and new clips go first.", activity.count(len(again), "clip"))
        return jobs + again

    def _waiting_jobs(self) -> list[int]:
        """New clips, including those whose drive has come back."""
        return [int(job["id"]) for job in self.storage.list_jobs((*PENDING, JobState.UNAVAILABLE))
                if job["state"] != JobState.UNAVAILABLE or Path(job["filepath"]).is_file()]

    def process_queue(self, params: dict[str, Any]) -> dict[str, Any]:
        return self._process_job_ids(self._jobs_to_run(), background=bool(params.get("background")))

    def start_initial_index_async(self, _: dict[str, Any]) -> dict[str, Any]:
        return self._start_async_batch(self._jobs_to_run())

    def process_jobs(self, params: dict[str, Any]) -> dict[str, Any]:
        return self._process_job_ids(self._validated_job_ids(params))

    def process_jobs_async(self, params: dict[str, Any]) -> dict[str, Any]:
        return self._start_async_batch(self._validated_job_ids(params))

    def _validated_job_ids(self, params: dict[str, Any]) -> list[int]:
        raw_ids = params.get("jobIds")
        if not isinstance(raw_ids, list) or not raw_ids:
            raise ValueError("jobIds must contain at least one job")
        if not all(isinstance(job_id, int) and not isinstance(job_id, bool) for job_id in raw_ids):
            raise ValueError("jobIds must contain integers")
        job_ids = list(dict.fromkeys(raw_ids))
        for job_id in job_ids:
            if self.storage.get_job(job_id) is None:
                raise KeyError(f"unknown job {job_id}")
        return job_ids

    def _batch_block_reason(self) -> str:
        if self.storage.get_setting("gameActive", False):
            return "game_running"
        if self.storage.get_setting("paused", False):
            return "paused"
        return ""

    def _claim_batch(self) -> bool:
        with self._batch_state_lock:
            if self._batch_active:
                return False
            self._batch_active = True
            self._batch_cancel.clear()
            return True

    def _release_batch(self) -> None:
        with self._batch_state_lock:
            self._batch_active = False
            self._batch_thread = None

    def _process_job_ids(self, job_ids: list[int], *, background: bool = False) -> dict[str, Any]:
        reason = self._batch_block_reason()
        if reason:
            return {"started": False, "reason": reason}
        if not job_ids:
            return {"started": True, "jobs": []}
        if not self._claim_batch():
            return {"started": False, "reason": "busy"}
        try:
            return self._run_claimed_job_ids(job_ids, background=background)
        finally:
            self._release_batch()

    def _run_claimed_job_ids(self, job_ids: list[int], *, background: bool = False) -> dict[str, Any]:
        token, stuck = self._last_background
        if not background or stuck != job_ids:
            token = logbook.stamp()
        with self.log.batch(token):
            began = time.monotonic()
            self.log.add("info", "pipeline", "batch_started",
                         f"Indexing started for {len(job_ids)} clip{'s' if len(job_ids) != 1 else ''}.")
            self._log_missing_tools()
            try:
                result = self._run_batch(job_ids)
            except Exception as error:
                self._log_start_failure(error, "Indexing could not start")
                raise
            self._log_batch(result, len(job_ids), time.monotonic() - began)
        # Clips that keep failing are retried in the background. Count those
        # attempts together so they do not bury everything else in the log.
        done = any(job["state"] == JobState.COMPLETE for job in result["jobs"])
        self._last_background = (token, [] if done else job_ids)
        return result

    @activity.quiet
    def _log_missing_tools(self) -> None:
        if not isinstance(self.media, FFmpegMedia):
            return
        if not (shutil.which(self.media.ffmpeg) and shutil.which(self.media.ffprobe)):
            self.log.add("error", "media", "ffmpeg_not_installed",
                         "FFmpeg is not installed, so clips cannot be opened.", action="installFFmpeg")
        if not hud.ocr_path():
            self.log.add("warning", "media", "tesseract_not_installed",
                         "Tesseract is not installed, so on-screen text such as kills and maps cannot be read.",
                         action="installTesseract")

    @activity.quiet
    def _log_batch(self, result: dict[str, Any], wanted: int, seconds: float) -> None:
        jobs = result["jobs"]
        states = Counter(str(job["state"]) for job in jobs)
        done, away = states[JobState.COMPLETE], states[JobState.UNAVAILABLE]
        failed = states[JobState.FAILED_RETRYABLE] + states[JobState.FAILED_TERMINAL]
        parts = [(n, said) for n, said in ((done, "is ready" if done == 1 else "are ready"),
                                           (failed, "did not finish"), (away, "could not be found")) if n]
        parts = [f"{n} {said}" if i else f"{activity.count(n, 'clip')} {said}" for i, (n, said) in enumerate(parts)]
        # Without a time here, repeated failures stay one entry with a count.
        spent = activity.length(seconds) if done and seconds >= 1 else ""
        message = ("Indexing was stopped" + (f" after {spent}" if spent else "") if result["cancelled"]
                   else "Indexing finished" + (f" in {spent}" if spent else ""))
        message += f". {', '.join(parts)}." if parts else ". No clip was finished."
        if spent and len(jobs) > 1 and seconds >= len(jobs):
            message += f" That is about {activity.length(seconds / len(jobs))} per clip."
        self.log.add("warning" if failed or away else "info", "pipeline", "batch_finished", message,
                     f"{len(jobs)} of {wanted} clips tried · {done} complete · {failed} failed · {away} unavailable · "
                     + activity.length(seconds), action="rescan" if failed or away else "")

    def _run_batch(self, job_ids: list[int]) -> dict[str, Any]:
        vision, transcription, embeddings = self.providers()
        engine = IndexEngine(
            self.storage, self.media, vision, transcription, embeddings,
            taxonomy=self.taxonomy(embeddings),
            shadow_taxonomies=self.shadow_taxonomies(embeddings),
            progress=self._index_progress,
            should_cancel=self._batch_cancel.is_set,
            log=self.log,
        )
        completed = []
        waiting, tried = list(job_ids), set()
        while waiting and not self._batch_cancel.is_set():
            if waiting[0] in self._outdated:
                # Reading a library again takes long. Clips that came in meanwhile go first.
                waiting = [new for new in self._waiting_jobs() if new not in tried | set(waiting)] + waiting
            job_id = waiting.pop(0)
            tried.add(job_id)
            completed.append(engine.run_job(job_id))
            if job_id in self._outdated and not self._batch_cancel.is_set():
                self._read_again.add(job_id)
        return {
            "started": True,
            "jobs": completed,
            "cancelled": self._batch_cancel.is_set(),
        }

    def _index_progress(self, payload: dict[str, Any]) -> None:
        self.emit("indexProgress", payload)
        if payload.get("phase") == "taxonomyShadowFailed":
            self.log.add("info", "models", "tag_check_failed",
                         "The optional second check of the tags for {clip} did not run. Its tags are not affected.",
                         payload.get("error", ""))

    def _start_async_batch(self, job_ids: list[int]) -> dict[str, Any]:
        reason = self._batch_block_reason()
        if reason:
            return {"started": False, "reason": reason}
        if not job_ids:
            return {"started": True, "jobIds": [], "count": 0}
        if not self._claim_batch():
            return {"started": False, "reason": "busy"}

        def work() -> None:
            self.emit("batchChanged", {"state": "starting", "count": len(job_ids)})
            try:
                result = self._run_claimed_job_ids(job_ids)
            except Exception as error:
                result = {
                    "started": True,
                    "jobs": [],
                    "error": {"code": type(error).__name__, "message": str(error)},
                }
            finally:
                self._release_batch()
            self.emit("batchChanged", {"state": "finished", "result": result})

        thread = threading.Thread(target=work, name="clipvault-index-batch", daemon=True)
        with self._batch_state_lock:
            self._batch_thread = thread
        thread.start()
        return {"started": True, "jobIds": job_ids, "count": len(job_ids)}

    def cancel_batch(self, _: dict[str, Any]) -> dict[str, Any]:
        with self._batch_state_lock:
            active = self._batch_active
        if active:
            self._batch_cancel.set()
        return {"cancellationRequested": active}

    def _pause_indexing(self) -> dict[str, Any]:
        result = self._set_paused(True)
        self.cancel_batch({})
        return result

    def retry_job(self, params: dict[str, Any]) -> dict[str, Any]:
        job_id = int(params["jobId"])
        self.storage.transition_job(job_id, JobState.QUEUED)
        return self.storage.get_job(job_id)

    def shutdown(self, _: dict[str, Any]) -> dict[str, Any]:
        self._batch_cancel.set()
        self.coordinator.stop()
        with self._batch_state_lock:
            thread = self._batch_thread
        if thread and thread is not threading.current_thread():
            thread.join(timeout=15)
        self._unload_models()
        return {"shutdown": True}

    def search(self, params: dict[str, Any]) -> list[dict[str, Any]]:
        return self.search_with_status(params)["clips"]

    def search_with_status(self, params: dict[str, Any]) -> dict[str, Any]:
        warning = ""
        try:
            embeddings = self.search_model()
        except (OSError, RuntimeError, ValueError, ImportError) as error:
            embeddings = None
            self._log_search(error)
            warning = f"Keyword search only. {error}"
        service = SearchService(self.storage, embeddings)
        clips = service.search(str(params.get("query", "")), int(params.get("limit", 30)))
        if service.warning:
            self._log_search()
        return {"clips": clips, "warning": warning or service.warning}

    def _log_search(self, error: Exception | None = None) -> None:
        missing = error is not None and activity.problem(error) == "models_missing"
        self.log.add("warning", "models", "search_words_only",
                     "Search matched words only, because the search model is not "
                     + ("downloaded." if missing else "working right now."),
                     type(error).__name__ if error else "", action="downloadModels" if missing else "")


def fake_provider_factory():
    return FakeVisionProvider(), FakeTranscriptionProvider(), FakeEmbeddingProvider()


def serve(backend: Backend) -> None:
    output_lock = threading.Lock()

    def write(value: dict[str, Any]) -> None:
        with output_lock:
            print(json.dumps(value, separators=(",", ":")), flush=True)

    backend.emit = lambda event, payload: write({
        "protocolVersion": PROTOCOL_VERSION, "event": event, "payload": payload,
    })
    backend.coordinator.start()

    def answer(request: dict[str, Any]) -> dict[str, Any]:
        response = {"protocolVersion": PROTOCOL_VERSION, "id": request.get("id")}
        try:
            response["result"] = backend.dispatch(request["method"], request.get("params", {}))
        except Exception as error:
            response["error"] = {"code": type(error).__name__, "message": str(error)}
        write(response)
        return response

    model_requests: queue.SimpleQueue = queue.SimpleQueue()

    def answer_model_requests() -> None:
        while True:
            answer(model_requests.get())

    threading.Thread(target=answer_model_requests, name="clipvault-models", daemon=True).start()

    for line in sys.stdin:
        try:
            request = json.loads(line)
            request_id = request.get("id")
        except (ValueError, AttributeError) as error:
            write({"protocolVersion": PROTOCOL_VERSION, "id": None,
                   "error": {"code": type(error).__name__, "message": str(error)}})
            continue
        method = request.get("method")
        if method in SLOW_METHODS:
            # Quitting waits for an export, or it would leave half a file.
            threading.Thread(target=answer, args=(request,), daemon=method != "exportClip").start()
            continue
        if method in MODEL_METHODS:
            model_requests.put(request)
            continue
        response = answer(request)
        if request_id is not None and request.get("method") == "shutdown" and "result" in response:
            break


def open_backend(data_dir: Path) -> Backend:
    """Open a library with the real models, or with the test models where they are allowed."""
    storage = Storage(data_dir)
    wanted = os.environ.get("CLIPVAULT_FAKE_PROVIDERS") == "1"
    refused = fake_mode.refusal(storage) if wanted else ""
    backend = Backend(storage, fake_provider_factory if wanted and not refused else None)
    if refused:
        backend.log.add("warning", "engine", "test_models_refused",
                        "Clipvault was started with test models, but this library uses the real ones.", refused)
        print(f"clipvault: CLIPVAULT_FAKE_PROVIDERS was ignored. {refused}", file=sys.stderr)
    elif wanted:
        backend.log.add("warning", "engine", "test_models",
                        "This library uses test models, so its transcripts and descriptions are made up.")
    return backend


def main() -> None:
    serve(open_backend(default_data_dir()))


if __name__ == "__main__":
    main()
