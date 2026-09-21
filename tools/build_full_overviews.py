#!/usr/bin/env python3
"""Consolidate every 0.5-second timeline into one chronological clip overview."""

from __future__ import annotations

import csv
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
EVAL = ROOT / "evaluation"


def main() -> None:
    output = EVAL / "full_overviews"
    output.mkdir(exist_ok=True)
    with (EVAL / "control_selection.csv").open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    for ordinal, row in enumerate(rows, 1):
        frames = sorted((EVAL / "timelines" / row["clip_id"] / "frames").glob("*.jpg"))
        cell_w, cell_h, columns = 192, 128, 10
        grid_rows = (len(frames) + columns - 1) // columns
        canvas = Image.new("RGB", (cell_w * columns, cell_h * grid_rows + 30), "#111111")
        draw = ImageDraw.Draw(canvas)
        draw.text((8, 8), f"{ordinal:03d} {row['clip_id']} {row['filename']}", fill="white")
        for index, path in enumerate(frames):
            image = Image.open(path)
            image.thumbnail((cell_w, cell_h - 20))
            x, y = (index % columns) * cell_w, (index // columns) * cell_h + 30
            canvas.paste(image, (x, y + 20))
            seconds = index / 2
            draw.text((x + 3, y + 3), f"{int(seconds // 60):02d}:{seconds % 60:04.1f}", fill="white")
        canvas.save(output / f"{ordinal:03d}-{row['clip_id']}.jpg", quality=88)
    print(f"overviews={len(rows)}")


if __name__ == "__main__":
    main()
