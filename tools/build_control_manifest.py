#!/usr/bin/env python3
"""Build a read-only technical manifest and deterministic stratified control set."""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import subprocess
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path

OUTPUT = Path(__file__).resolve().parents[1] / "evaluation"
TARGET = 100


def fingerprint(path: Path) -> str:
    size = path.stat().st_size
    with path.open("rb") as handle:
        first = handle.read(1024 * 1024)
        handle.seek(max(0, size - 1024 * 1024))
        last = handle.read(1024 * 1024)
    digest = hashlib.sha256()
    digest.update(str(size).encode())
    digest.update(first)
    digest.update(last)
    return digest.hexdigest()


def probe(path: Path) -> dict:
    command = [
        "ffprobe", "-v", "error", "-show_entries",
        "format=duration:stream=index,codec_type,codec_name,width,height,r_frame_rate,channels,sample_rate",
        "-of", "json", str(path),
    ]
    result = subprocess.run(command, check=True, capture_output=True, text=True)
    data = json.loads(result.stdout)
    streams = data.get("streams", [])
    video = next((value for value in streams if value.get("codec_type") == "video"), {})
    audio = next((value for value in streams if value.get("codec_type") == "audio"), {})
    name = path.name
    return {
        "clip_id": fingerprint(path)[:16],
        "source_path": str(path),
        "filename": name,
        "game_label": name.split("__", 1)[0],
        "size_bytes": path.stat().st_size,
        "modified_utc": datetime.fromtimestamp(path.stat().st_mtime, timezone.utc).isoformat(),
        "duration_seconds": round(float(data.get("format", {}).get("duration", 0)), 3),
        "video_codec": video.get("codec_name", ""),
        "width": video.get("width", 0),
        "height": video.get("height", 0),
        "frame_rate": video.get("r_frame_rate", ""),
        "audio_codec": audio.get("codec_name", ""),
        "audio_channels": audio.get("channels", 0),
        "audio_sample_rate": audio.get("sample_rate", ""),
        "probe_error": "",
    }


def safe_probe(path: Path) -> dict:
    try:
        return probe(path)
    except Exception as error:
        return {
            "clip_id": fingerprint(path)[:16], "source_path": str(path), "filename": path.name,
            "game_label": path.name.split("__", 1)[0], "size_bytes": path.stat().st_size,
            "modified_utc": datetime.fromtimestamp(path.stat().st_mtime, timezone.utc).isoformat(),
            "duration_seconds": 0, "video_codec": "", "width": 0, "height": 0,
            "frame_rate": "", "audio_codec": "", "audio_channels": 0,
            "audio_sample_rate": "", "probe_error": str(error),
        }


def stratified(rows: list[dict]) -> list[dict]:
    groups: dict[str, list[dict]] = defaultdict(list)
    for row in rows:
        groups[row["game_label"]].append(row)
    selected: list[dict] = []
    for game in sorted(groups):
        values = sorted(groups[game], key=lambda row: row["filename"])
        count = min(len(values), max(1, round(TARGET * len(values) / len(rows))))
        indexes = [round(i * (len(values) - 1) / max(1, count - 1)) for i in range(count)]
        selected.extend(values[index] for index in dict.fromkeys(indexes))
    selected_ids = {row["clip_id"] for row in selected}
    if len(selected) < TARGET:
        remainder = [row for row in rows if row["clip_id"] not in selected_ids]
        remainder.sort(key=lambda row: hashlib.sha256(row["clip_id"].encode()).hexdigest())
        selected.extend(remainder[: TARGET - len(selected)])
    return sorted(selected[:TARGET], key=lambda row: (row["game_label"], row["filename"]))


def write_csv(path: Path, rows: list[dict]) -> None:
    with path.open("w", newline="", encoding="utf-8") as handle:
        writer = csv.DictWriter(handle, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="Local directory containing the evaluation MP4 files")
    source = parser.parse_args().folder.expanduser().resolve()
    if not source.is_dir():
        parser.error("expected a local directory")
    files = sorted(path for path in source.rglob("*.mp4") if path.is_file())
    if not files:
        parser.error("no MP4 files found")
    OUTPUT.mkdir(exist_ok=True)
    with ThreadPoolExecutor(max_workers=6) as executor:
        rows = list(executor.map(safe_probe, files))
    write_csv(OUTPUT / "source_manifest.csv", rows)
    chosen = stratified(rows)
    write_csv(OUTPUT / "control_selection.csv", chosen)
    summary = {
        "generated_utc": datetime.now(timezone.utc).isoformat(),
        "source_root": str(source),
        "source_clip_count": len(rows),
        "source_bytes": sum(row["size_bytes"] for row in rows),
        "source_duration_seconds": round(sum(row["duration_seconds"] for row in rows), 3),
        "probe_errors": sum(bool(row["probe_error"]) for row in rows),
        "control_clip_count": len(chosen),
        "selection_method": "deterministic proportional stratification; at least one per filename-derived game",
    }
    (OUTPUT / "manifest_summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
