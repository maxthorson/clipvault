#!/usr/bin/env python3
"""Benchmark full-timeline vision inference without rerunning later stages."""

from __future__ import annotations

import argparse
import csv
import json
import statistics
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
if str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))

from clipvault.media import FFmpegMedia, TIMELINE_SAMPLE_INTERVAL_SECONDS
from clipvault.model_downloads import ModelDownloadManager, default_models_root
from clipvault.providers.mlx import MLXVisionProvider
from clipvault.synthesis import VISION_PROMPT, game_from_filename, merge_clip_evidence
from clipvault.taxonomy import TaxonomyEngine


TAG_COLUMNS = (
    "gameplay_tags", "perspective_tags", "mode_tags", "setting_tags", "event_tags"
)


def tag_set(row: dict[str, str]) -> set[str]:
    return {
        value.strip().casefold()
        for column in TAG_COLUMNS
        for value in row[column].split("|")
        if value.strip()
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--selection", type=Path,
        default=ROOT / "evaluation" / "control_selection.csv",
    )
    parser.add_argument(
        "--annotations", type=Path,
        default=ROOT / "evaluation" / "control_annotations.csv",
    )
    parser.add_argument("--ordinal", action="append", type=int, required=True)
    parser.add_argument(
        "--segment", action="append", type=int,
        help="Analyze only these one-based segment numbers (diagnostic mode).",
    )
    parser.add_argument("--chunk-size", type=int, default=6)
    parser.add_argument("--frame-width", type=int, default=512)
    parser.add_argument("--max-tokens", type=int, default=320)
    parser.add_argument(
        "--compact-output", action="store_true",
        help="Print periodic progress and a concise final summary.",
    )
    parser.add_argument("--models-root", type=Path, default=default_models_root())
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.chunk_size < 1:
        raise SystemExit("chunk size must be positive")

    with args.selection.open(newline="", encoding="utf-8") as handle:
        selection = list(csv.DictReader(handle))
    with args.annotations.open(newline="", encoding="utf-8") as handle:
        annotations = {int(row["ordinal"]): row for row in csv.DictReader(handle)}
    invalid = [value for value in args.ordinal if value < 1 or value > len(selection)]
    if invalid:
        raise SystemExit(f"ordinals out of range: {invalid}")

    manager = ModelDownloadManager(args.models_root)
    load_started = time.perf_counter()
    vision = MLXVisionProvider(
        manager.local_path("vision"), max_tokens=args.max_tokens
    )
    load_seconds = time.perf_counter() - load_started
    media = FFmpegMedia(frame_width=args.frame_width)
    taxonomy = TaxonomyEngine()
    clips = []
    total_started = time.perf_counter()

    for ordinal in args.ordinal:
        row = selection[ordinal - 1]
        source = Path(row["source_path"])
        if not source.is_file():
            clips.append({"ordinal": ordinal, "state": "unavailable"})
            continue
        with tempfile.TemporaryDirectory(prefix="clipvault-vision-benchmark-") as temp:
            temp_path = Path(temp)
            extraction_started = time.perf_counter()
            duration = float(row["duration_seconds"])
            frames = media.extract_frames(source, temp_path / "frames", duration)
            extraction_seconds = time.perf_counter() - extraction_started
            groups = [
                frames[index:index + args.chunk_size]
                for index in range(0, len(frames), args.chunk_size)
            ]
            selected_segments = set(args.segment or range(1, len(groups) + 1))
            invalid_segments = sorted(
                value for value in selected_segments
                if value < 1 or value > len(groups)
            )
            if invalid_segments:
                raise SystemExit(
                    f"segments out of range for ordinal {ordinal}: {invalid_segments}"
                )
            known_game = game_from_filename(row["filename"])
            evidence_parts = []
            segment_seconds = []
            raw_characters = []
            attempt_counts = []
            attempt_diagnostics = []
            for index, group in enumerate(groups, start=1):
                if index not in selected_segments:
                    continue
                started = time.perf_counter()
                part = vision.analyze(
                    group,
                    f"{VISION_PROMPT}\nFilename game context: {known_game}. "
                    f"Use that game value or Unknown; do not substitute another title. "
                    f"Segment {index} of {len(groups)}; preserve chronology.",
                )
                elapsed = time.perf_counter() - started
                evidence_parts.append(part)
                segment_seconds.append(elapsed)
                raw_characters.append(len(part.raw))
                diagnostics = list(getattr(vision, "last_diagnostics", ()))
                attempt_counts.append(len(diagnostics))
                attempt_diagnostics.append(diagnostics)
                progress_row = {
                    "ordinal": ordinal,
                    "segment": index,
                    "segments": len(groups),
                    "seconds": round(elapsed, 3),
                    "rawCharacters": len(part.raw),
                    "attempts": len(diagnostics),
                    "diagnostics": diagnostics,
                }
                if not args.compact_output or index == 1 or index == len(groups) or index % 5 == 0:
                    if args.compact_output:
                        progress_row.pop("diagnostics")
                    print(json.dumps(progress_row, separators=(",", ":")), flush=True)

        evidence = merge_clip_evidence(evidence_parts)
        result = taxonomy.classify(evidence, known_game)
        expected = tag_set(annotations[ordinal])
        predicted = set(result.tags)
        clips.append({
            "ordinal": ordinal,
            "state": "complete",
            "filename": row["filename"],
            "sample_count": len(frames),
            "segment_count": len(groups),
            "analyzed_segments": sorted(selected_segments),
            "extraction_seconds": round(extraction_seconds, 3),
            "vision_seconds": round(sum(segment_seconds), 3),
            "segment_seconds": [round(value, 3) for value in segment_seconds],
            "median_segment_seconds": round(statistics.median(segment_seconds), 3),
            "max_segment_seconds": round(max(segment_seconds), 3),
            "raw_characters": raw_characters,
            "attempt_counts": attempt_counts,
            "attempt_diagnostics": attempt_diagnostics,
            "retry_count": sum(max(0, value - 1) for value in attempt_counts),
            "evidence": {
                key: value
                for key, value in evidence.to_dict().items()
                if key != "raw"
            },
            "predicted": sorted(predicted),
            "expected": sorted(expected),
            "true_positive": len(predicted & expected),
            "false_positive": len(predicted - expected),
            "false_negative": len(expected - predicted),
        })

    report = {
        "config": {
            "sample_interval_seconds": TIMELINE_SAMPLE_INTERVAL_SECONDS,
            "frame_width": args.frame_width,
            "chunk_size": args.chunk_size,
            "max_tokens": args.max_tokens,
            "provider": vision.identity.model_id,
            "taxonomy": taxonomy.version,
        },
        "provider_load_seconds": round(load_seconds, 3),
        "elapsed_seconds": round(time.perf_counter() - total_started, 3),
        "clips": clips,
    }
    rendered = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(rendered, encoding="utf-8")
    if args.compact_output:
        print(json.dumps({
            "elapsed_seconds": report["elapsed_seconds"],
            "clips": [
                {
                    "ordinal": row["ordinal"],
                    "state": row["state"],
                    "vision_seconds": row.get("vision_seconds"),
                    "retry_count": row.get("retry_count"),
                    "true_positive": row.get("true_positive"),
                    "false_positive": row.get("false_positive"),
                    "false_negative": row.get("false_negative"),
                }
                for row in clips
            ],
        }, indent=2))
    else:
        print(rendered, end="")
    return 0 if all(row["state"] == "complete" for row in clips) else 1


if __name__ == "__main__":
    raise SystemExit(main())
