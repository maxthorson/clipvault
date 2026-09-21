#!/usr/bin/env python3
"""Extract bounded review assets for the control selection without touching sources."""

from __future__ import annotations

import csv
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SELECTION = ROOT / "evaluation" / "control_selection.csv"
ASSETS = ROOT / "evaluation" / "assets"


def run(row: dict[str, str]) -> tuple[str, str]:
    clip_id = row["clip_id"]
    source = row["source_path"]
    folder = ASSETS / clip_id
    folder.mkdir(parents=True, exist_ok=True)
    sheet = folder / "contact.jpg"
    audio = folder / "audio.flac"
    try:
        subprocess.run([
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", source,
            "-frames:v", "6", "-vf",
            "fps=6/" + str(max(1.0, float(row["duration_seconds"]))) + ",scale=480:-1,tile=3x2",
            "-q:v", "3", str(sheet),
        ], check=True)
        subprocess.run([
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", source,
            "-vn", "-ac", "1", "-ar", "16000", "-c:a", "flac", str(audio),
        ], check=True)
        return clip_id, ""
    except Exception as error:
        return clip_id, str(error)


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    with SELECTION.open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    with ThreadPoolExecutor(max_workers=4) as executor:
        results = list(executor.map(run, rows))
    errors = [(clip_id, error) for clip_id, error in results if error]
    print(f"extracted={len(results) - len(errors)} errors={len(errors)}")
    for clip_id, error in errors:
        print(clip_id, error)


if __name__ == "__main__":
    main()
