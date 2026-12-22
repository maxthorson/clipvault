#!/usr/bin/env python3
"""Score indexed events against the reviewed development clips.

Holdout rows are dropped before any label is read. The reviews can omit events
that are visible in the footage, so check a reported false positive by eye
before tuning against it. Pass a backup of the library, not one in use.
"""
from __future__ import annotations

import argparse
import csv
import json
import sqlite3
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "evaluation"
LABELS = {"kill": "kill", "death": "death", "assist": "assist", "win": "victory", "loss": "defeat"}


def development_labels(root: Path = ROOT) -> dict[str, dict]:
    split = json.loads((root / "VALIDATION_SPLIT_V2.json").read_text())
    allowed = set(split["development_ordinals"])
    with (root / "control_selection.csv").open(newline="", encoding="utf-8") as handle:
        names = {i: row["filename"] for i, row in enumerate(csv.DictReader(handle), 1) if i in allowed}
    with (root / "full_review_observations.csv").open(newline="", encoding="utf-8") as handle:
        return {names[int(row["ordinal"])]: row for row in csv.DictReader(handle)
                if int(row["ordinal"]) in allowed}


def detected(events: list[dict]) -> set[str]:
    return {e["type"] for e in events if e["type"] not in {"kill", "death"} or e["scope"] == "player"}


def score(found: dict[str, list[dict]], labels: dict[str, dict]) -> dict:
    counts = {tag: Counter(tp=0, fp=0, fn=0) for tag in LABELS}
    differences = []
    for name in sorted(found.keys() & labels.keys()):
        expected = set(labels[name]["event_tags"].split("|"))
        types = detected(found[name])
        for tag, event in LABELS.items():
            if tag in expected or event in types:
                outcome = "tp" if tag in expected and event in types else "fn" if tag in expected else "fp"
                counts[tag][outcome] += 1
                if outcome != "tp":
                    differences.append({"ordinal": int(labels[name]["ordinal"]), "tag": tag, "outcome": outcome})
    summary = {}
    for tag, c in counts.items():
        summary[tag] = dict(c, precision=c["tp"] / (c["tp"] + c["fp"]) if c["tp"] + c["fp"] else None,
                            recall=c["tp"] / (c["tp"] + c["fn"]) if c["tp"] + c["fn"] else None)
    return {"clips": len(found.keys() & labels.keys()), "tags": summary, "differences": differences}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("database", type=Path)
    args = parser.parse_args()
    connection = sqlite3.connect(args.database)
    try:
        found = {name: json.loads(facts)["events"] for name, facts in connection.execute(
            "SELECT c.filename, h.facts FROM clips c JOIN highlights h ON h.clip_id=c.id")}
    finally:
        connection.close()
    print(json.dumps(score(found, development_labels()), indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
