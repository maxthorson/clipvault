#!/usr/bin/env python3
"""Measure conservative consecutive-frame collapse opportunities."""

from __future__ import annotations

import argparse
import csv
import json
import statistics
import sys
import tempfile
import time
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
if str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))

from clipvault.media import FFmpegMedia, TIMELINE_SAMPLE_INTERVAL_SECONDS


def signature(path: Path) -> np.ndarray:
    with Image.open(path) as image:
        return np.asarray(
            image.convert("L").resize((64, 36), Image.Resampling.BILINEAR),
            dtype=np.float32,
        )


def difference(left: np.ndarray, right: np.ndarray) -> float:
    return float(np.mean(np.abs(left - right)))


def representative_count(signatures: list[np.ndarray], threshold: float) -> tuple[int, int]:
    if not signatures:
        return 0, 0
    representatives = 1
    longest_run = 1
    current_run = 1
    anchor = signatures[0]
    for current in signatures[1:]:
        if difference(anchor, current) <= threshold:
            current_run += 1
            longest_run = max(longest_run, current_run)
            continue
        representatives += 1
        current_run = 1
        anchor = current
    return representatives, longest_run


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--selection", type=Path,
        default=ROOT / "evaluation" / "control_selection.csv",
    )
    parser.add_argument("--ordinal", action="append", type=int, required=True)
    parser.add_argument(
        "--threshold", action="append", type=float,
        help="Mean grayscale pixel difference on a 0–255 scale.",
    )
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    thresholds = sorted(set(args.threshold or (0.5, 1.0, 2.0, 3.0, 5.0)))
    if any(value < 0 for value in thresholds):
        raise SystemExit("thresholds must be non-negative")

    with args.selection.open(newline="", encoding="utf-8") as handle:
        selection = list(csv.DictReader(handle))
    invalid = [value for value in args.ordinal if value < 1 or value > len(selection)]
    if invalid:
        raise SystemExit(f"ordinals out of range: {invalid}")

    media = FFmpegMedia()
    clips = []
    all_differences = []
    totals = {str(value): {"samples": 0, "representatives": 0} for value in thresholds}
    started = time.perf_counter()
    for ordinal in args.ordinal:
        row = selection[ordinal - 1]
        source = Path(row["source_path"])
        if not source.is_file():
            clips.append({"ordinal": ordinal, "state": "unavailable"})
            continue
        with tempfile.TemporaryDirectory(prefix="clipvault-frame-similarity-") as temp:
            frames = media.extract_frames(
                source, Path(temp) / "frames", float(row["duration_seconds"])
            )
            signatures = [signature(frame) for frame in frames]
        differences = [
            difference(left, right)
            for left, right in zip(signatures, signatures[1:])
        ]
        all_differences.extend(differences)
        thresholds_result = {}
        for threshold in thresholds:
            representatives, longest_run = representative_count(signatures, threshold)
            totals[str(threshold)]["samples"] += len(signatures)
            totals[str(threshold)]["representatives"] += representatives
            thresholds_result[str(threshold)] = {
                "representatives": representatives,
                "collapsed": len(signatures) - representatives,
                "collapsed_fraction": round(
                    (len(signatures) - representatives) / len(signatures), 4
                ),
                "longest_run": longest_run,
            }
        clip_result = {
            "ordinal": ordinal,
            "state": "complete",
            "filename": row["filename"],
            "samples": len(signatures),
            "consecutive_difference": {
                "minimum": round(min(differences), 4) if differences else 0,
                "median": round(statistics.median(differences), 4) if differences else 0,
                "maximum": round(max(differences), 4) if differences else 0,
            },
            "thresholds": thresholds_result,
        }
        clips.append(clip_result)
        print(json.dumps(clip_result, separators=(",", ":")), flush=True)

    aggregate_thresholds = {}
    for threshold in thresholds:
        value = totals[str(threshold)]
        collapsed = value["samples"] - value["representatives"]
        aggregate_thresholds[str(threshold)] = {
            **value,
            "collapsed": collapsed,
            "collapsed_fraction": round(collapsed / value["samples"], 4)
            if value["samples"] else 0,
        }
    report = {
        "config": {
            "sample_interval_seconds": TIMELINE_SAMPLE_INTERVAL_SECONDS,
            "signature": "64x36 grayscale mean absolute difference",
            "thresholds": thresholds,
        },
        "elapsed_seconds": round(time.perf_counter() - started, 3),
        "aggregate": {
            "consecutive_difference_median": round(
                statistics.median(all_differences), 4
            ) if all_differences else 0,
            "thresholds": aggregate_thresholds,
        },
        "clips": clips,
    }
    rendered = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(rendered, encoding="utf-8")
    print(rendered, end="")
    return 0 if all(row["state"] == "complete" for row in clips) else 1


if __name__ == "__main__":
    raise SystemExit(main())
