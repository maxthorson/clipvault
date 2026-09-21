#!/usr/bin/env python3
"""Extract timestamped, gap-bounded visual timelines across every control clip."""

from __future__ import annotations

import csv
import subprocess
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
EVAL = ROOT / "evaluation"
TIMELINES = EVAL / "timelines"


def build_sheets(frame_dir: Path, sheet_dir: Path) -> int:
    frames = sorted(frame_dir.glob("*.jpg"))
    sheet_dir.mkdir(parents=True, exist_ok=True)
    cell_w, cell_h, columns, rows = 384, 250, 4, 4
    for page, offset in enumerate(range(0, len(frames), columns * rows), 1):
        canvas = Image.new("RGB", (cell_w * columns, cell_h * rows), "#111111")
        draw = ImageDraw.Draw(canvas)
        for slot, path in enumerate(frames[offset : offset + columns * rows]):
            image = Image.open(path)
            image.thumbnail((cell_w, cell_h - 26))
            x, y = (slot % columns) * cell_w, (slot // columns) * cell_h
            canvas.paste(image, (x, y + 26))
            frame_number = int(path.stem)
            seconds = (frame_number - 1) / 2
            minutes, remainder = divmod(seconds, 60)
            draw.text((x + 5, y + 6), f"{int(minutes):02d}:{remainder:04.1f}", fill="white")
        canvas.save(sheet_dir / f"{page:04d}.jpg", quality=88)
    return len(frames)


def extract(row: dict[str, str]) -> tuple[str, int, str]:
    clip_id = row["clip_id"]
    output = TIMELINES / clip_id
    marker = output / "complete.txt"
    if marker.exists():
        return clip_id, int(marker.read_text()), ""
    frames = output / "frames"
    sheets = output / "sheets"
    frames.mkdir(parents=True, exist_ok=True)
    # Two evenly spaced frames per second provide gap-bounded coverage of the
    # complete duration. Sheet assembly adds timestamps without FFmpeg drawtext.
    video_filter = "fps=2,scale=384:-2"
    try:
        subprocess.run([
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", row["source_path"],
            "-vf", video_filter, "-q:v", "4", str(frames / "%06d.jpg"),
        ], check=True)
        count = build_sheets(frames, sheets)
        marker.write_text(str(count))
        return clip_id, count, ""
    except Exception as error:
        return clip_id, 0, str(error)


def main() -> None:
    TIMELINES.mkdir(exist_ok=True)
    with (EVAL / "control_selection.csv").open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    errors = []
    with ThreadPoolExecutor(max_workers=4) as executor:
        futures = {executor.submit(extract, row): row for row in rows}
        for completed, future in enumerate(as_completed(futures), 1):
            clip_id, count, error = future.result()
            print(f"{completed}/{len(rows)} {clip_id} frames={count}", flush=True)
            if error:
                errors.append((clip_id, error))
    print(f"complete={len(rows) - len(errors)} errors={len(errors)}")
    for clip_id, error in errors:
        print(clip_id, error)


if __name__ == "__main__":
    main()
