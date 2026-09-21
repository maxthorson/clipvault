#!/usr/bin/env python3
"""Score completed baseline clips against verified controlled visual labels."""

from __future__ import annotations

import argparse
import csv
import json
import sqlite3
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CONTROLLED = {
    "combat", "exploration", "driving", "building", "platforming", "puzzle",
    "card-game", "social-deduction", "menu", "loading", "desktop",
    "first-person", "third-person", "top-down", "side-view", "cockpit",
    "desktop-ui", "unknown", "solo", "co-op", "team-pvp", "free-for-all",
    "spectating", "indoor", "outdoor", "urban", "natural", "space",
    "race-track", "arena", "menu-screen", "kill", "death", "assist", "win",
    "loss", "round-start", "round-end", "objective", "vehicle-crash", "jump",
    "fall", "construction", "discovery", "dialogue", "inventory", "scoreboard",
    "character-select", "respawn", "none-observed",
}
TAG_COLUMNS = ("gameplay_tags", "perspective_tags", "mode_tags", "setting_tags", "event_tags")


def tags(value: str, separator: str) -> set[str]:
    return {item.strip().casefold() for item in value.split(separator) if item.strip()}


def normalized_game(value: str) -> str:
    return " ".join(value.replace("-", " ").split()).casefold()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--annotations", type=Path, default=ROOT / "evaluation" / "control_annotations.csv"
    )
    parser.add_argument(
        "--database", type=Path,
        default=ROOT / "evaluation" / "baseline_runs" / "data" / "clipvault.sqlite3",
    )
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()

    with args.annotations.open(newline="", encoding="utf-8") as handle:
        truth = {row["source_path"]: row for row in csv.DictReader(handle)}
    with sqlite3.connect(args.database) as connection:
        connection.row_factory = sqlite3.Row
        clips = [dict(row) for row in connection.execute(
            "SELECT c.* FROM clips c JOIN jobs j ON j.clip_id=c.id WHERE j.state='complete'"
        )]

    tp = fp = fn = uncontrolled = game_correct = 0
    rows = []
    for clip in clips:
        expected_row = truth.get(clip["filepath"])
        if not expected_row:
            continue
        expected = set().union(*(tags(expected_row[column], "|") for column in TAG_COLUMNS))
        predicted = tags(clip["tags"], ",")
        predicted_controlled = predicted & CONTROLLED
        row_tp = len(expected & predicted_controlled)
        row_fp = len(predicted_controlled - expected)
        row_fn = len(expected - predicted_controlled)
        row_uncontrolled = len(predicted - CONTROLLED)
        game_match = normalized_game(clip["game"]) == normalized_game(expected_row["observed_game"])
        tp += row_tp
        fp += row_fp
        fn += row_fn
        uncontrolled += row_uncontrolled
        game_correct += int(game_match)
        rows.append({
            "ordinal": int(expected_row["ordinal"]),
            "game_correct": game_match,
            "true_positive": row_tp,
            "false_positive": row_fp,
            "false_negative": row_fn,
            "uncontrolled_tags": row_uncontrolled,
        })

    precision = tp / (tp + fp) if tp + fp else 0.0
    recall = tp / (tp + fn) if tp + fn else 0.0
    result = {
        "completed_clips": len(rows),
        "game_accuracy": game_correct / len(rows) if rows else 0.0,
        "controlled_tag_micro_precision": precision,
        "controlled_tag_micro_recall": recall,
        "uncontrolled_tag_count": uncontrolled,
        "per_clip": sorted(rows, key=lambda row: row["ordinal"]),
    }
    rendered = json.dumps(result, indent=2) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(rendered, encoding="utf-8")
    print(rendered, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
