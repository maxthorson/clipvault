from __future__ import annotations

import importlib.util
import json
import os
import platform
import shutil
import sys
import threading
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
    return Path.home() / "Library" / "Application Support" / "ClipVault"


class Backend:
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
            (lambda embeddings: (self._mlx_taxonomy(embeddings),))
            if provider_factory is None else (lambda _embeddings: ())
        )
        self.model_downloads = ModelDownloadManager(storage.data_dir / "models")
        self._providers = None
        self._taxonomy_engine = None
        self._shadow_taxonomy_engines = None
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
            "getSettings": lambda _: self.storage.all_settings(),
            "updateSettings": self.update_settings,
            "scanLibrary": self.scan_library,
            "startInitialIndex": self.process_queue,
            "processQueueNow": self.process_queue,
            "setGameActivity": self.set_game_activity,
            "pauseIndexing": lambda _: self._set_paused(True),
            "resumeIndexing": lambda _: self._set_paused(False),
            "cancelBatch": lambda _: self._set_paused(True),
            "retryJob": self.retry_job,
            "listJobs": lambda value: self.storage.list_jobs(value.get("states")),
            "listClips": lambda value: self.storage.list_clips(value.get("limit", 100), value.get("offset", 0)),
            "getClip": lambda value: self.storage.get_clip(int(value["clipId"])),
            "search": self.search,
            "reconcileLibrary": self.scan_library,
            "downloadModels": self.download_models,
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

    def scan_library(self, params: dict[str, Any]) -> dict[str, Any]:
        folder = params.get("folder") or self.storage.get_setting("clipsFolder", "")
        if not folder:
            raise ValueError("clipsFolder is not configured")
        self.storage.set_setting("clipsFolder", folder)
        jobs = self.discovery.scan(Path(folder), assume_stable=bool(params.get("assumeStable", False)))
        return {"newJobIds": jobs, "newCount": len(jobs)}

    def set_game_activity(self, params: dict[str, Any]) -> dict[str, Any]:
        active = bool(params.get("active", False))
        self.storage.set_setting("gameActive", active)
        self.coordinator.set_game_active(active)
        return {"gameActive": active}

    def _set_paused(self, paused: bool) -> dict[str, Any]:
        self.storage.set_setting("paused", paused)
        return {"paused": paused}

    def process_queue(self, _: dict[str, Any]) -> dict[str, Any]:
        if self.storage.get_setting("gameActive", False):
            return {"started": False, "reason": "game_running"}
        if self.storage.get_setting("paused", False):
            return {"started": False, "reason": "paused"}
        vision, transcription, embeddings = self.providers()
        engine = IndexEngine(
            self.storage, self.media, vision, transcription, embeddings,
            taxonomy=self.taxonomy(embeddings),
            shadow_taxonomies=self.shadow_taxonomies(embeddings),
            progress=lambda payload: self.emit("indexProgress", payload),
        )
        completed = engine.run_queued()
        return {"started": True, "jobs": completed}

    def retry_job(self, params: dict[str, Any]) -> dict[str, Any]:
        job_id = int(params["jobId"])
        self.storage.transition_job(job_id, JobState.QUEUED)
        return self.storage.get_job(job_id)

    def shutdown(self, _: dict[str, Any]) -> dict[str, Any]:
        self.coordinator.stop()
        return {"shutdown": True}

    def search(self, params: dict[str, Any]) -> list[dict[str, Any]]:
        _, _, embeddings = self.providers()
        return SearchService(self.storage, embeddings).search(
            str(params.get("query", "")), int(params.get("limit", 30))
        )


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
    for line in sys.stdin:
        request_id = None
        try:
            request = json.loads(line)
            request_id = request.get("id")
            result = backend.dispatch(request["method"], request.get("params", {}))
            response = {"protocolVersion": PROTOCOL_VERSION, "id": request_id, "result": result}
        except Exception as error:
            response = {
                "protocolVersion": PROTOCOL_VERSION,
                "id": request_id,
                "error": {"code": type(error).__name__, "message": str(error)},
            }
        write(response)
        if request_id is not None and request.get("method") == "shutdown" and "result" in response:
            break


def main() -> None:
    storage = Storage(default_data_dir())
    factory = fake_provider_factory if os.environ.get("CLIPVAULT_FAKE_PROVIDERS") == "1" else None
    serve(Backend(storage, factory))


if __name__ == "__main__":
    main()
