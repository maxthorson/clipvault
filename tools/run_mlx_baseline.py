#!/usr/bin/env python3
"""Run a resumable real-MLX baseline over the fixed control selection."""

from __future__ import annotations

import argparse
import csv
import json
import os
import platform
import resource
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
if os.environ.get("CLIPVAULT_USE_INSTALLED") != "1" and str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))

from clipvault.fingerprint import fingerprint_file
from clipvault.media import FFmpegMedia
from clipvault.model_downloads import ModelDownloadManager, default_models_root
from clipvault.pipeline import IndexEngine
from clipvault.providers.mlx import (
    MLXEmbeddingProvider,
    MLXTranscriptionProvider,
    MLXVisionProvider,
)
from clipvault.storage import Storage
from clipvault.taxonomy import TaxonomyEngine


def peak_rss_bytes() -> int:
    value = int(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss)
    return value if platform.system() == "Darwin" else value * 1024


def mlx_memory_bytes() -> dict[str, int]:
    try:
        import mlx.core as mx

        values = {}
        for name, getter_name in (
            ("active", "get_active_memory"),
            ("cache", "get_cache_memory"),
            ("peak", "get_peak_memory"),
        ):
            getter = getattr(mx, getter_name, None)
            values[name] = int(getter()) if getter else 0
        return values
    except Exception:
        return {"active": 0, "cache": 0, "peak": 0}


def append_jsonl(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as handle:
        handle.write(json.dumps(value, separators=(",", ":")) + "\n")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--selection", type=Path, default=ROOT / "evaluation" / "control_selection.csv")
    parser.add_argument("--data-dir", type=Path, default=ROOT / "evaluation" / "baseline_runs" / "data")
    parser.add_argument("--results", type=Path, default=ROOT / "evaluation" / "baseline_runs" / "results.jsonl")
    parser.add_argument(
        "--models-root",
        type=Path,
        default=default_models_root(),
    )
    parser.add_argument("--start", type=int, default=1, help="One-based control ordinal.")
    parser.add_argument("--limit", type=int, default=100)
    args = parser.parse_args()

    with args.selection.open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    selected = rows[max(0, args.start - 1) : max(0, args.start - 1) + args.limit]
    if not selected:
        raise SystemExit("selection is empty")

    manager = ModelDownloadManager(args.models_root)
    baseline_keys = {"vision", "transcription", "embedding"}
    missing = [
        row["display_name"] for row in manager.status()
        if row["key"] in baseline_keys and row["state"] != "ready"
    ]
    if missing:
        raise SystemExit("missing models: " + ", ".join(missing))

    construction_started = time.perf_counter()
    vision = MLXVisionProvider(manager.local_path("vision"))
    transcription = MLXTranscriptionProvider(manager.local_path("transcription"))
    embeddings = MLXEmbeddingProvider(manager.local_path("embedding"))
    provider_construction_seconds = time.perf_counter() - construction_started

    storage = Storage(args.data_dir)
    stage_started: dict[int, tuple[str, float]] = {}
    stage_timings: dict[int, dict[str, float]] = {}

    def report_progress(event: dict) -> None:
        if event.get("phase") == "jobStage":
            job_id = int(event["jobId"])
            now = time.perf_counter()
            previous = stage_started.get(job_id)
            if previous:
                stage, started = previous
                stage_timings.setdefault(job_id, {})[stage] = round(now - started, 3)
            state = str(event["state"])
            if state in {"complete", "failed_retryable", "failed_terminal", "unavailable"}:
                stage_started.pop(job_id, None)
            else:
                stage_started[job_id] = (state, now)
        completed = int(event.get("completed", 0))
        total = int(event.get("total", 0))
        if completed == 1 or completed == total or completed % 5 == 0:
            print(json.dumps(event, separators=(",", ":")), flush=True)

    engine = IndexEngine(
        storage, FFmpegMedia(), vision, transcription, embeddings,
        taxonomy=TaxonomyEngine(),
        shadow_taxonomies=(),
        progress=report_progress,
    )
    failures = 0
    for offset, row in enumerate(selected, start=args.start):
        source = Path(row["source_path"])
        started = time.perf_counter()
        if not source.is_file():
            result = {
                "ordinal": offset,
                "clip_id": row["clip_id"],
                "source_path": str(source),
                "state": "unavailable",
                "error": "source file is unavailable",
            }
            failures += 1
        else:
            clip_id, job_id, _ = storage.discover_clip(source, fingerprint_file(source))
            job = engine.run_job(job_id)
            clip = storage.get_clip(clip_id)
            vision_artifact = storage.get_artifact(clip_id, "vision")
            memory = mlx_memory_bytes()
            result = {
                "ordinal": offset,
                "control_id": row["clip_id"],
                "source_path": str(source),
                "job_id": job_id,
                "state": job["state"],
                "error_code": job["error_code"],
                "error_message": job["error_message"],
                "elapsed_seconds": round(time.perf_counter() - started, 3),
                "provider_construction_seconds": round(provider_construction_seconds, 6),
                "stage_seconds": stage_timings.get(job_id, {}),
                "peak_rss_bytes": peak_rss_bytes(),
                "mlx_active_bytes": memory["active"],
                "mlx_cache_bytes": memory["cache"],
                "mlx_peak_bytes": memory["peak"],
                "vision": vision_artifact["payload"] if vision_artifact else None,
                "clip": clip,
            }
            if job["state"] != "complete":
                failures += 1
        append_jsonl(args.results, result)
        print(json.dumps({
            "ordinal": result["ordinal"],
            "control_id": result.get("control_id", result.get("clip_id", "")),
            "state": result["state"],
            "elapsed_seconds": result.get("elapsed_seconds", 0),
            "peak_rss_bytes": result.get("peak_rss_bytes", 0),
            "mlx_peak_bytes": result.get("mlx_peak_bytes", 0),
            "mlx_active_bytes": result.get("mlx_active_bytes", 0),
            "mlx_cache_bytes": result.get("mlx_cache_bytes", 0),
            "game": (result.get("clip") or {}).get("game", ""),
            "sample_count": (result.get("vision") or {}).get("sample_count", 0),
            "segment_count": (result.get("vision") or {}).get("segment_count", 0),
            "error_code": result.get("error_code", ""),
        }, separators=(",", ":")), flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
