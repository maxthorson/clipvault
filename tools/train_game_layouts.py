"""Recreate compact visual reference vectors using only the development split."""
import csv
import json
from pathlib import Path

import numpy as np

from clipvault.games import canonical, feature


def main():
    root = Path(__file__).resolve().parents[1]
    folder = root / "evaluation"
    data = json.loads((folder / "VALIDATION_SPLIT_V2.json").read_text())
    ids = set(data["development_ordinals"])
    assert not ids.intersection(data["holdout_ordinals"] + data["consumed_holdout_ordinals"])
    rows = list(csv.DictReader((folder / "control_selection.csv").read_text().splitlines()))
    checks = list(csv.DictReader((folder / "full_review_observations.csv").read_text().splitlines()))
    X, labels = [], []
    for i in sorted(ids):
        row = rows[i-1]
        check = checks[i-1]
        if check["game_review_state"] != "verified-visual":
            continue
        title = canonical(check["observed_game"])
        if title.startswith("Forza Horizon"):
            title = "Forza Horizon"
        frames = sorted((folder / "timelines" / row["clip_id"] / "frames").glob("*.jpg"))
        X.append(feature(frames))
        labels.append(title)
    mean = np.mean(X, axis=0)
    vectors = X - mean
    vectors /= np.linalg.norm(vectors, axis=1, keepdims=True).clip(min=1e-6)
    np.savez_compressed(root / "src/clipvault/game_layouts.npz", labels=labels,
                        mean=mean, vectors=vectors.astype("float16"))
    print(len(labels), "references", sorted(set(labels)))


if __name__ == "__main__":
    main()
