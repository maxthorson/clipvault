#!/usr/bin/env python3
"""Validate the control corpus shape, vocabulary, and referential integrity."""

from __future__ import annotations

import csv
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EVAL = ROOT / "evaluation"

ALLOWED_EVENTS = {
    "combat", "exploration", "driving", "platforming", "kill", "death", "assist", "win",
    "loss", "round-start", "round-end", "objective", "vehicle-crash", "jump",
    "fall", "construction", "discovery", "dialogue", "inventory", "scoreboard",
    "character-select", "menu", "loading", "respawn", "none-observed",
}


def read_csv(name: str) -> list[dict[str, str]]:
    with (EVAL / name).open(newline="", encoding="utf-8") as handle:
        return list(csv.DictReader(handle))


def main() -> None:
    selection = read_csv("control_selection.csv")
    observations = read_csv("full_review_observations.csv")
    annotations = read_csv("control_annotations.csv")
    queries = read_csv("benchmark_queries.csv")
    assert len(selection) == len(observations) == len(annotations) == 100
    expected = set(range(1, 101))
    observed = {int(row["ordinal"]) for row in observations}
    assert observed == expected, f"observation ordinals differ: {expected ^ observed}"
    annotation_ids = {row["clip_id"] for row in annotations}
    selection_ids = {row["clip_id"] for row in selection}
    assert annotation_ids == selection_ids, "annotation/control clip IDs differ"
    for row in observations:
        tags = set(filter(None, row["event_tags"].split("|")))
        unknown = tags - ALLOWED_EVENTS
        assert not unknown, f"ordinal {row['ordinal']} has unknown events: {unknown}"
        assert row["visual_summary"].strip(), f"ordinal {row['ordinal']} lacks summary"
    for row in queries:
        ordinals = {int(value) for value in row["relevant_ordinals"].split("|")}
        assert ordinals <= expected, f"{row['query_id']} refers outside control set"
    print(
        f"valid: {len(selection)} controls, {len(observations)} visual reviews, "
        f"{len(queries)} retrieval queries"
    )


if __name__ == "__main__":
    main()
