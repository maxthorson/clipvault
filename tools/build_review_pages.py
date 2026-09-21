#!/usr/bin/env python3
"""Build labeled overview pages from control contact sheets."""

from __future__ import annotations

import csv
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
EVALUATION = ROOT / "evaluation"


def main() -> None:
    with (EVALUATION / "control_selection.csv").open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    pages = EVALUATION / "review_pages"
    pages.mkdir(exist_ok=True)
    width, height = 480, 215
    for page_index in range(0, len(rows), 12):
        page_rows = rows[page_index : page_index + 12]
        canvas = Image.new("RGB", (width * 3, height * 4), "#111111")
        draw = ImageDraw.Draw(canvas)
        for slot, row in enumerate(page_rows):
            image = Image.open(EVALUATION / "assets" / row["clip_id"] / "contact.jpg")
            image.thumbnail((width, height - 35))
            x, y = (slot % 3) * width, (slot // 3) * height
            canvas.paste(image, (x, y + 35))
            label = f"{page_index + slot + 1:03d} {row['clip_id']} {row['game_label']}"
            draw.text((x + 6, y + 8), label, fill="white")
        canvas.save(pages / f"page-{page_index // 12 + 1:02d}.jpg", quality=88)
    print(f"pages={(len(rows) + 11) // 12}")


if __name__ == "__main__":
    main()
