#!/usr/bin/env python3
"""Evaluate raw local decision-council scores on saved control evidence."""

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

from clipvault.decision_providers import (
    EmbeddingCandidateRetriever,
    GLiClassDecisionProvider,
    LayaMLXDecisionProvider,
)
from clipvault.domain import ClipEvidence
from clipvault.model_downloads import ModelDownloadManager
from clipvault.providers.mlx import MLXEmbeddingProvider
from clipvault.storage import Storage
from clipvault.taxonomy import (
    COUNCIL_TAXONOMY_VERSION,
    CouncilDecisionProvider,
    TaxonomyEngine,
)


TAG_COLUMNS = (
    "gameplay_tags", "perspective_tags", "mode_tags", "setting_tags", "event_tags"
)
THRESHOLDS = (0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9)


def tag_set(row: dict[str, str]) -> set[str]:
    return {
        value.strip().casefold()
        for column in TAG_COLUMNS
        for value in row[column].split("|")
        if value.strip()
    }


def metrics(expected_by_clip: list[set[str]], predicted_by_clip: list[set[str]]) -> dict:
    true_positive = false_positive = false_negative = 0
    for expected, predicted in zip(expected_by_clip, predicted_by_clip, strict=True):
        true_positive += len(expected & predicted)
        false_positive += len(predicted - expected)
        false_negative += len(expected - predicted)
    precision = true_positive / (true_positive + false_positive) if true_positive + false_positive else 0
    recall = true_positive / (true_positive + false_negative) if true_positive + false_negative else 0
    return {
        "true_positive": true_positive,
        "false_positive": false_positive,
        "false_negative": false_negative,
        "precision": round(precision, 4),
        "recall": round(recall, 4),
        "f1": round(2 * precision * recall / (precision + recall), 4) if precision + recall else 0,
    }


def leaf_scores(path_scores: dict[str, float]) -> dict[str, float]:
    values: dict[str, float] = {}
    for path, score in path_scores.items():
        leaf = path.rsplit("/", 1)[-1]
        values[leaf] = max(values.get(leaf, 0.0), score)
    return values


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--data-dir", type=Path,
        default=ROOT / "evaluation" / "baseline_runs" / "data",
    )
    parser.add_argument(
        "--annotations", type=Path, default=ROOT / "evaluation" / "control_annotations.csv"
    )
    parser.add_argument(
        "--models-root", type=Path,
        default=Path.home() / "Library" / "Application Support" / "ClipVault" / "models",
    )
    parser.add_argument(
        "--output", type=Path, default=ROOT / "evaluation" / "council_calibration_v2.json"
    )
    args = parser.parse_args()

    with args.annotations.open(newline="", encoding="utf-8") as handle:
        annotations = {row["source_path"]: row for row in csv.DictReader(handle)}
    storage = Storage(args.data_dir)
    with storage.connect() as connection:
        clips = [dict(row) for row in connection.execute(
            "SELECT c.* FROM clips c JOIN jobs j ON j.clip_id=c.id "
            "WHERE j.state='complete' ORDER BY c.id"
        )]

    manager = ModelDownloadManager(args.models_root)
    embeddings = MLXEmbeddingProvider(manager.local_path("embedding"))
    council = CouncilDecisionProvider(
        LayaMLXDecisionProvider(manager.local_path("decision-primary")),
        GLiClassDecisionProvider(manager.local_path("decision-challenger")),
        EmbeddingCandidateRetriever(embeddings),
    )
    taxonomy = TaxonomyEngine(
        decision_provider=council, version=COUNCIL_TAXONOMY_VERSION
    )

    rows = []
    expected_sets = []
    configured_sets = []
    score_sets: list[dict[str, dict[str, float]]] = []
    for clip in clips:
        truth = annotations.get(clip["filepath"])
        artifact = storage.get_artifact(clip["id"], "vision")
        if truth is None or artifact is None:
            continue
        payload = artifact["payload"]
        evidence = ClipEvidence(**{
            key: payload[key] for key in ClipEvidence.__dataclass_fields__ if key in payload
        })
        result = taxonomy.classify(evidence, clip["game"])
        votes_by_role: dict[str, dict[str, float]] = {
            "primary": {}, "challenger": {}, "retrieval": {}
        }
        for item in (*result.assignments, *result.reviews):
            for vote in item.member_votes:
                votes_by_role[vote.role][vote.path] = vote.confidence
        compact_scores = {
            role: leaf_scores(scores) for role, scores in votes_by_role.items()
        }
        expected = tag_set(truth)
        configured = set(result.tags)
        expected_sets.append(expected)
        configured_sets.append(configured)
        score_sets.append(compact_scores)
        rows.append({
            "ordinal": int(truth["ordinal"]),
            "filename": clip["filename"],
            "expected": sorted(expected),
            "configured_council": sorted(configured),
            "scores": {
                role: {key: round(value, 4) for key, value in sorted(scores.items())}
                for role, scores in compact_scores.items()
            },
        })

    sweeps = []
    for threshold in THRESHOLDS:
        primary_predictions = []
        challenger_predictions = []
        agreement_predictions = []
        for scores in score_sets:
            primary = scores["primary"]
            challenger = scores["challenger"]
            retrieval = scores["retrieval"]
            leaves = set(primary) | set(challenger)
            primary_predictions.append({key for key in leaves if primary.get(key, 0) >= threshold})
            challenger_predictions.append({
                key for key in leaves if challenger.get(key, 0) >= threshold
            })
            agreement_predictions.append({
                key for key in leaves
                if primary.get(key, 0) >= threshold
                and challenger.get(key, 0) >= threshold
                and (
                    0.5 * primary.get(key, 0)
                    + 0.4 * challenger.get(key, 0)
                    + 0.1 * retrieval.get(key, 0)
                ) >= threshold
            })
        sweeps.append({
            "threshold": threshold,
            "primary": metrics(expected_sets, primary_predictions),
            "challenger": metrics(expected_sets, challenger_predictions),
            "agreement": metrics(expected_sets, agreement_predictions),
        })

    report = {
        "taxonomy": COUNCIL_TAXONOMY_VERSION,
        "clip_count": len(rows),
        "configured_council": metrics(expected_sets, configured_sets),
        "threshold_sweep": sweeps,
        "clips": sorted(rows, key=lambda row: row["ordinal"]),
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({key: value for key, value in report.items() if key != "clips"}, indent=2))
    print(f"wrote {args.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
