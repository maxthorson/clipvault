from __future__ import annotations

import gc
import importlib.util
import json
import os
import platform
import shutil
import sys
import threading
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Callable

from clipvault import PROTOCOL_VERSION, __version__
from clipvault.discovery import DiscoveryService
from clipvault.domain import JobState
from clipvault.media import FFmpegMedia
from clipvault.model_downloads import ModelDownloadManager
from clipvault.monitoring import BackgroundCoordinator
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.search import SearchService
from clipvault.storage import SCHEMA_VERSION, Storage
from clipvault.taxonomy import TaxonomyEngine


def default_data_dir() -> Path:
    override = os.environ.get("CLIPVAULT_DATA_DIR")
    if override:
        return Path(override)
    application_support = Path.home() / "Library" / "Application Support"
    canonical = application_support / "Clipvault"
    legacy = application_support / "ClipVault"
    return legacy if legacy.exists() and not canonical.exists() else canonical


# Playback copies are made again when needed, so only recent ones are kept.
PLAYBACK_BYTES = 10_000_000_000
# These can take seconds, and the app must keep getting answers meanwhile.
SLOW_METHODS = {"getPlayback"}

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
        self._taxonomy_engine = None
        self._shadow_taxonomy_engines = None
        self._batch_state_lock = threading.Lock()
        self._playback_lock = threading.Lock()
        self._batch_active = False
        self._batch_cancel = threading.Event()
        self._batch_thread: threading.Thread | None = None
        self.emit: Callable[[str, dict], None] = lambda _event, _payload: None
        self.coordinator = BackgroundCoordinator(
            storage, self.discovery, lambda: self.process_queue({}),
            lambda event, payload: self.emit(event, payload),
        )

    def _mlx_providers(self):
        from clipvault.providers.mlx import MLXEmbeddingProvider, MLXTranscriptionProvider, MLXVisionProvider

        return (
            MLXVisionProvider(self.model_downloads.local_path("vision")),
            MLXTranscriptionProvider(self.model_downloads.local_path("transcription")),
            MLXEmbeddingProvider(self.model_downloads.local_path("embedding")),
        )

    def providers(self):
        if self._providers is None:
            self._providers = self.provider_factory()
        return self._providers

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
            "createFolder": lambda value: self.storage.create_folder(str(value.get("name", ""))),
            "renameFolder": lambda value: self.storage.rename_folder(
                int(value["folderId"]), str(value.get("name", ""))
            ),
            "deleteFolder": self.delete_folder,
            "assignClipToFolder": self.assign_clip_to_folder,
            "removeClipFromFolder": self.remove_clip_from_folder,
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
        }

    def update_settings(self, params: dict[str, Any]) -> dict[str, Any]:
        for key, value in params.items():
            self.storage.set_setting(key, value)
        return self.storage.all_settings()

    def download_models(self, params: dict[str, Any]) -> dict[str, Any]:
        keys = params.get("keys")
        statuses = self.model_downloads.download_all(
            keys,
            progress=lambda payload: self.emit("modelDownloadProgress", payload),
        )
        return {"status": "complete", "models": statuses}

    def model_runtime_status(self) -> dict[str, Any]:
        providers = self._providers or ()
        models = []
        for key, provider in zip(self._provider_keys, providers, strict=False):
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
        providers = self.providers()
        try:
            for provider in providers:
                load = getattr(provider, "load", None)
                if load is not None:
                    load()
        except Exception:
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
        providers = self._providers or ()
        self._providers = None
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

    def scan_library(self, params: dict[str, Any]) -> dict[str, Any]:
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
        jobs = self.discovery.scan_files(
            [Path(path) for path in paths],
            assume_stable=bool(params.get("assumeStable", False)),
        )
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

    def process_queue(self, _: dict[str, Any]) -> dict[str, Any]:
        jobs = self.storage.list_jobs(PENDING)
        return self._process_job_ids([int(job["id"]) for job in jobs])

    def start_initial_index_async(self, _: dict[str, Any]) -> dict[str, Any]:
        jobs = self.storage.list_jobs(PENDING)
        return self._start_async_batch([int(job["id"]) for job in jobs])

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

    def _process_job_ids(self, job_ids: list[int]) -> dict[str, Any]:
        reason = self._batch_block_reason()
        if reason:
            return {"started": False, "reason": reason}
        if not job_ids:
            return {"started": True, "jobs": []}
        if not self._claim_batch():
            return {"started": False, "reason": "busy"}
        try:
            return self._run_claimed_job_ids(job_ids)
        finally:
            self._release_batch()

    def _run_claimed_job_ids(self, job_ids: list[int]) -> dict[str, Any]:
        vision, transcription, embeddings = self.providers()
        engine = IndexEngine(
            self.storage, self.media, vision, transcription, embeddings,
            taxonomy=self.taxonomy(embeddings),
            shadow_taxonomies=self.shadow_taxonomies(embeddings),
            progress=lambda payload: self.emit("indexProgress", payload),
            should_cancel=self._batch_cancel.is_set,
        )
        completed = []
        for job_id in job_ids:
            if self._batch_cancel.is_set():
                break
            completed.append(engine.run_job(job_id))
        return {
            "started": True,
            "jobs": completed,
            "cancelled": self._batch_cancel.is_set(),
        }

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
            _, _, embeddings = self.providers()
        except (OSError, RuntimeError, ValueError, ImportError) as error:
            embeddings = None
            warning = f"Keyword search only. {error}"
        service = SearchService(self.storage, embeddings)
        clips = service.search(str(params.get("query", "")), int(params.get("limit", 30)))
        return {"clips": clips, "warning": warning or service.warning}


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

    for line in sys.stdin:
        try:
            request = json.loads(line)
            request_id = request.get("id")
        except (ValueError, AttributeError) as error:
            write({"protocolVersion": PROTOCOL_VERSION, "id": None,
                   "error": {"code": type(error).__name__, "message": str(error)}})
            continue
        if request.get("method") in SLOW_METHODS:
            threading.Thread(target=answer, args=(request,), daemon=True).start()
            continue
        response = answer(request)
        if request_id is not None and request.get("method") == "shutdown" and "result" in response:
            break


def main() -> None:
    storage = Storage(default_data_dir())
    factory = fake_provider_factory if os.environ.get("CLIPVAULT_FAKE_PROVIDERS") == "1" else None
    serve(Backend(storage, factory))


if __name__ == "__main__":
    main()
