"""Fit a lightweight linear classifier to partial sightings of map callouts.

Reproduce with python tools/train_map_context.py. No user clips or captions.
"""
import json
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[1] / "src/clipvault"


def train():
    source = json.loads((ROOT / "places.json").read_text())["callouts"]
    names = sorted(source)
    words = sorted({w for row in source.values() for w in row})
    table = np.array([[w in source[name] for w in words] for name in names])
    rng = np.random.default_rng(319)
    # Simulate the subset of a map seen in a short clip and occasional OCR
    # confusion. Equal class weights avoid bias towards the most common game.
    y = np.repeat(np.arange(len(names)), 512)
    visibility = rng.uniform(.06, .55, (len(y), 1))
    x = table[y] & (rng.random((len(y), len(words))) < visibility)
    x |= rng.random(x.shape) < .001
    x = x.astype(float)
    # Ridge regression on multi-hot features, one output per map.
    weights = np.linalg.solve(x.T @ x + 5 * np.eye(len(words)), x.T @ np.eye(len(names))[y])
    output = dict(maps=names, terms=words, weights=weights.round(6).tolist())
    (ROOT / "map_context.json").write_text(json.dumps(output, separators=(",", ":")) + "\n")
    print(len(y), "synthetic samples,", len(names), "maps,", len(words), "terms")


if __name__ == "__main__":
    train()
