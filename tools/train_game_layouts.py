#!/usr/bin/env python3
"""Rebuild the numeric game layouts from frames whose game a person has checked.

The manifest is a private CSV with one row per clip: frames (a folder of evenly
spaced JPEGs), game (blank if the clip shows no game) and session (any value that
is shared by clips recorded together). Leave holdout clips out of it.

    PYTHONPATH=src python tools/train_game_layouts.py manifest.csv

Every reported number comes from clips whose whole session was left out of the
references. The open test also removes one game at a time, because a vote for a
known game on an unknown one is the worst mistake.
"""
from __future__ import annotations

import argparse
import csv
import zlib
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np

from clipvault.games import MIN_FRAMES, canonical, decide, feature

OUTPUT = Path(__file__).resolve().parents[1] / "src/clipvault/game_layouts.npz"
FOLDS = 10
RIDGE = .1
FLOOR = 1.  # No title may vote below this score.
GAP = .4    # Distance above the best false vote seen for a title.
NEVER = 99.


def series(title):
    """Editions of one series share an interface. The label supplies the number."""
    title = canonical(title)
    return "Forza Horizon" if title.startswith("Forza Horizon") else title


def fit(clips, labels):
    """Class-balanced ridge regression on the whole clips and their thirds."""
    x = np.concatenate(clips)
    each = np.repeat(labels, 4)
    titles = sorted(set(labels))
    mean = x.mean(axis=0)
    r = x - mean
    r /= np.linalg.norm(r, axis=1, keepdims=True).clip(min=1e-6)
    counts = Counter(each)
    size = np.sqrt([counts[t] for t in each])
    targets = np.where(np.array(each)[:, None] == np.array(titles), 1., -1.)
    solved = np.linalg.solve(r @ r.T + RIDGE * np.diag(size / size.mean()), targets)
    return dict(labels=np.array(titles), mean=mean, weights=(r.T @ solved).T)


def votes(clips, labels, train, test):
    model = fit([clips[i] for i in train], [labels[i] for i in train])
    for i in test:
        found = decide(clips[i], model)
        if found:
            yield i, str(model["labels"][found[0]]), found[1]


def thresholds(closed, opened, labels, sessions):
    """Set the lowest score at which each title may vote."""
    worst, hits, seen = defaultdict(float), defaultdict(list), defaultdict(set)
    for i, title, score in closed + opened:
        if title != labels[i]:
            worst[title] = max(worst[title], score)
    for i, title, score in closed:
        hits[labels[i]].append(score if title == labels[i] else 0)
    for label, session in zip(labels, sessions):
        seen[label].add(session)
    limits = {}
    for title in seen:
        limit = max(FLOOR, worst[title] + GAP)
        # A title votes only if its layout carries over to other sessions. The
        # rest still teach the model what the voting titles do not look like.
        found = sum(score >= limit for score in hits[title])
        limits[title] = limit if title and len(seen[title]) > 1 and 2 * found >= len(hits[title]) > 0 else NEVER
    return limits


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--output", type=Path, default=OUTPUT)
    args = parser.parse_args()
    clips, labels, sessions = [], [], []
    for row in csv.DictReader(args.manifest.open(newline="", encoding="utf-8")):
        frames = sorted(Path(row["frames"]).glob("*.jpg"))
        if len(frames) < MIN_FRAMES:
            continue
        x = feature(frames)
        if x[0].mean() < .03:
            continue
        clips.append(x)
        labels.append(series(row["game"]) if row["game"] else "")
        sessions.append(row["session"])
    every = range(len(clips))
    folds = [zlib.crc32(s.encode()) % FOLDS for s in sessions]
    closed, opened = [], []
    for f in range(FOLDS):
        closed += votes(clips, labels, [i for i in every if folds[i] != f], [i for i in every if folds[i] == f])
    for title in sorted(set(labels)):
        opened += votes(clips, labels, [i for i in every if labels[i] != title],
                        [i for i in every if labels[i] == title])

    # Thresholds for a tested clip never use its own fold.
    outcome = defaultdict(Counter)
    unknown = Counter()
    for f in range(FOLDS):
        limits = thresholds(*([r for r in rows if folds[r[0]] != f] for rows in (closed, opened)), labels, sessions)
        for i, title, score in closed:
            if folds[i] == f and score >= limits[title]:
                outcome[labels[i]]["right" if title == labels[i] else "wrong"] += 1
        for i, title, score in opened:
            if folds[i] == f and score >= limits[title]:
                unknown[labels[i], title] += 1
    total = Counter(labels)
    print(f"{'game':28}{'clips':>6}{'right':>7}{'wrong':>7}{'abstain':>9}")
    for title, n in total.most_common():
        c = outcome[title]
        print(f"{title or '(no game)':28}{n:6}{c['right']:7}{c['wrong']:7}{n-c['right']-c['wrong']:9}")
    right, wrong = (sum(c[k] for c in outcome.values()) for k in ("right", "wrong"))
    print(f"{'all':28}{len(labels):6}{right:7}{wrong:7}{len(labels)-right-wrong:9}")
    print(f"votes on a game missing from the references: {sum(unknown.values())} of {len(labels)}", dict(unknown))

    model = fit(clips, labels)
    limits = thresholds(closed, opened, labels, sessions)
    np.savez_compressed(args.output, labels=model["labels"], mean=model["mean"].astype("float16"),
                        weights=model["weights"].astype("float16"),
                        thresholds=np.array([limits[t] for t in model["labels"]], dtype="float32"))
    print({t: round(limits[t], 2) for t in model["labels"] if limits[t] < NEVER})


if __name__ == "__main__":
    main()
