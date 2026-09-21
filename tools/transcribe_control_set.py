#!/usr/bin/env python3
"""Create resumable draft transcripts for later human verification."""

from __future__ import annotations

import csv
import json
from pathlib import Path

import mlx_whisper

ROOT = Path(__file__).resolve().parents[1]
SELECTION = ROOT / "evaluation" / "control_selection.csv"
OUTPUT = ROOT / "evaluation" / "draft_transcripts.jsonl"
MODEL = "mlx-community/whisper-large-v3-turbo"


def main() -> None:
    completed: dict[str, dict] = {}
    if OUTPUT.exists():
        for line in OUTPUT.read_text().splitlines():
            value = json.loads(line)
            completed[value["clip_id"]] = value
    with SELECTION.open(newline="", encoding="utf-8") as handle:
        rows = list(csv.DictReader(handle))
    with OUTPUT.open("a", encoding="utf-8") as output:
        for index, row in enumerate(rows, 1):
            clip_id = row["clip_id"]
            if clip_id in completed:
                continue
            audio = ROOT / "evaluation" / "assets" / clip_id / "audio.flac"
            result = mlx_whisper.transcribe(
                str(audio), path_or_hf_repo=MODEL, language="en",
                condition_on_previous_text=False, word_timestamps=True, verbose=None,
            )
            value = {
                "clip_id": clip_id,
                "filename": row["filename"],
                "model": MODEL,
                "review_state": "draft",
                "text": result.get("text", "").strip(),
                "segments": result.get("segments", []),
            }
            output.write(json.dumps(value, ensure_ascii=False) + "\n")
            output.flush()
            print(f"{index}/{len(rows)} {clip_id}", flush=True)


if __name__ == "__main__":
    main()
