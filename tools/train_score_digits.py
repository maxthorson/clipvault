"""Average the round score digits of labeled frames into numeric templates.

Run PYTHONPATH=src python tools/train_score_digits.py labels.csv with rows of
frame path, left total and right total. Totals above nine are skipped, since
only a lone digit sits exactly on the center. Every digit needs one example.
"""
import csv
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from clipvault import screen


def main(labels):
    found = {digit: [] for digit in range(10)}
    with open(labels, newline="", encoding="utf-8") as handle:
        for path, *totals in csv.reader(handle):
            with Image.open(path) as frame:
                image = frame.convert("L").resize((1920, 1080))
            # The left total is drawn one pixel lower than the right one.
            for total, center, top in zip(map(int, totals), (822, 1097), (38, 37)):
                if total > 9:
                    continue
                patch = np.asarray(image.crop((center - 7, top, center + 9, top + 24)), dtype=np.float32)
                patch = patch - patch.mean()
                found[total].append(patch / np.linalg.norm(patch))
    digits = np.stack([np.mean(found[digit], axis=0) for digit in range(10)])
    digits -= digits.mean(axis=(1, 2), keepdims=True)
    digits /= np.linalg.norm(digits, axis=(1, 2), keepdims=True)
    np.savez_compressed(Path(screen.__file__).with_name("score_digits.npz"), digits=digits.astype(np.float16))


if __name__ == "__main__":
    main(sys.argv[1])
