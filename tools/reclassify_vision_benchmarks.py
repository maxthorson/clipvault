#!/usr/bin/env python3
"""Reclassify saved structured benchmark evidence without rerunning MLX."""

from __future__ import annotations

import argparse
import csv
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
if str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))

from clipvault.domain import ClipEvidence
from clipvault.synthesis import game_from_filename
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
    parser.add_argument("--input", action="append", type=Path, required=True)
    parser.add_argument(
        "--annotations", type=Path,
        default=ROOT / "evaluation" / "control_annotations.csv",
    )
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()

    with args.annotations.open(newline="", encoding="utf-8") as handle:
        annotations = {int(row["ordinal"]): row for row in csv.DictReader(handle)}
    taxonomy = TaxonomyEngine()
    clips = []
    seen = set()
    for path in args.input:
        report = json.loads(path.read_text(encoding="utf-8"))
        for row in report.get("clips", []):
            ordinal = int(row["ordinal"])
            if ordinal in seen or row.get("state") != "complete" or "evidence" not in row:
                continue
            seen.add(ordinal)
            evidence = ClipEvidence(**{
                key: value
                for key, value in row["evidence"].items()
                if key in ClipEvidence.__dataclass_fields__
            })
            expected = tag_set(annotations[ordinal])
            result = taxonomy.classify(evidence, game_from_filename(row["filename"]))
            predicted = set(result.tags)
            clips.append({
                "ordinal": ordinal,
                "filename": row["filename"],
                "predicted": sorted(predicted),
                "expected": sorted(expected),
                "true_positive": len(predicted & expected),
                "false_positive": len(predicted - expected),
                "false_negative": len(expected - predicted),
            })

    true_positive = sum(row["true_positive"] for row in clips)
    false_positive = sum(row["false_positive"] for row in clips)
    false_negative = sum(row["false_negative"] for row in clips)
    precision = (
        true_positive / (true_positive + false_positive)
        if true_positive + false_positive else 0
    )
    recall = (
        true_positive / (true_positive + false_negative)
        if true_positive + false_negative else 0
    )
    report = {
        "taxonomy": taxonomy.version,
        "clip_count": len(clips),
        "true_positive": true_positive,
        "false_positive": false_positive,
        "false_negative": false_negative,
        "precision": precision,
        "recall": recall,
        "f1": 2 * precision * recall / (precision + recall)
        if precision + recall else 0,
        "clips": clips,
    }
    rendered = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(rendered, encoding="utf-8")
    print(rendered, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
