#!/usr/bin/env python3
"""Assemble reviewed visual labels and resumable draft transcripts into one CSV."""

from __future__ import annotations

import csv
import json
import re
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EVAL = ROOT / "evaluation"

GAME_TAGS = {
    "ASTRONEER": ("exploration", "third-person", "solo", "outdoor|space"),
    "Among-Us": ("social-deduction", "top-down", "unknown", "indoor"),
    "Assetto-Corsa": ("driving", "cockpit", "solo", "race-track"),
    "Balatro": ("card-game", "desktop-ui", "solo", "menu-screen"),
    "Big-Walk": ("exploration|platforming", "first-person", "unknown", "outdoor|natural"),
    "Buckshot-Roulette": ("puzzle", "first-person", "solo", "indoor"),
    "DayZ": ("exploration", "first-person", "unknown", "unknown"),
    "Fortnite": ("combat|building", "third-person", "unknown", "outdoor|arena"),
    "Forza-Horizon-4": ("driving", "third-person", "solo", "race-track"),
    "Forza-Horizon-5": ("driving", "third-person", "solo", "race-track"),
    "Forza-Horizon-6": ("driving", "third-person|cockpit", "solo", "race-track|urban"),
    "Gamble-With-Your-Friends": ("card-game", "first-person", "unknown", "indoor"),
    "Geometry-Dash": ("platforming", "side-view", "solo", "unknown"),
    "MECCHA-CHAMELEON": ("exploration", "third-person", "solo", "outdoor"),
    "Marathon": ("combat", "first-person", "team-pvp", "indoor"),
    "Marvel-Rivals": ("combat", "third-person", "team-pvp", "arena"),
    "Minecraft-for-Windows": ("building|exploration", "first-person", "unknown", "outdoor|indoor"),
    "No-Mans-Sky": ("combat|exploration", "third-person", "solo", "space"),
    "Overwatch": ("combat", "first-person", "team-pvp", "urban|arena"),
    "PEAK": ("exploration|platforming", "first-person", "co-op", "outdoor|natural"),
    "Planet-Coaster-2": ("building", "top-down", "solo", "outdoor"),
    "Roblox": ("exploration|platforming", "third-person", "unknown", "unknown"),
    "Sledding-Game-Demo": ("driving|platforming", "third-person", "solo", "outdoor"),
    "The-Jackbox-Party-Starter": ("puzzle|dialogue", "desktop-ui", "co-op", "menu-screen"),
    "VALORANT": ("combat", "first-person", "team-pvp", "indoor|outdoor|urban"),
}

OBSERVED_TAG_OVERRIDES = {
    "VALORANT": GAME_TAGS["VALORANT"],
    "Minecraft": GAME_TAGS["Minecraft-for-Windows"],
    "Unknown sci-fi action game": ("combat|exploration", "third-person", "unknown", "outdoor|urban"),
    "Unknown storefront UI": ("menu|desktop", "desktop-ui", "unknown", "desktop"),
}

def transcript_quality(value: dict) -> str:
    """Flag obvious ASR failure modes without promoting model output to truth."""
    text = value.get("text", "").strip()
    if not text:
        return "empty-needs-audio-review"
    words = re.findall(r"[a-z0-9']+", text.casefold())
    if not words:
        return "suspected-hallucination"
    counts = Counter(words)
    dominant_ratio = counts.most_common(1)[0][1] / len(words)
    trigrams = list(zip(words, words[1:], words[2:]))
    trigram_repeat = bool(trigrams) and Counter(trigrams).most_common(1)[0][1] >= 4
    segments = value.get("segments", [])
    high_compression = any(float(s.get("compression_ratio", 0) or 0) > 2.8 for s in segments)
    if dominant_ratio >= 0.22 or trigram_repeat or high_compression:
        return "suspected-hallucination"
    return "candidate-needs-audio-review"


def main() -> None:
    transcripts = {}
    transcript_path = EVAL / "draft_transcripts.jsonl"
    if transcript_path.exists():
        for line in transcript_path.read_text().splitlines():
            value = json.loads(line)
            transcripts[value["clip_id"]] = value
    with (EVAL / "control_selection.csv").open(newline="", encoding="utf-8") as handle:
        selected = list(csv.DictReader(handle))
    with (EVAL / "full_review_observations.csv").open(newline="", encoding="utf-8") as handle:
        observations = {int(row["ordinal"]): row for row in csv.DictReader(handle)}
    fields = [
        "ordinal", "clip_id", "filename", "source_path", "game_label", "observed_game", "game_review_state",
        "gameplay_tags", "perspective_tags", "mode_tags", "setting_tags", "event_tags",
        "event_timestamps", "visual_summary", "visual_review_state", "transcript",
        "transcript_review_state", "transcript_quality_flag", "transcript_model", "notes",
    ]
    rows = []
    for ordinal, source in enumerate(selected, 1):
        game = source["game_label"]
        observation = observations[ordinal]
        tags = OBSERVED_TAG_OVERRIDES.get(
            observation["observed_game"],
            GAME_TAGS.get(game, ("desktop", "desktop-ui", "unknown", "desktop")),
        )
        transcript = transcripts.get(source["clip_id"], {})
        rows.append({
            "ordinal": ordinal, "clip_id": source["clip_id"], "filename": source["filename"],
            "source_path": source["source_path"], "game_label": game,
            "observed_game": observation["observed_game"],
            "game_review_state": observation["game_review_state"],
            "gameplay_tags": tags[0], "perspective_tags": tags[1], "mode_tags": tags[2],
            "setting_tags": tags[3], "event_tags": observation["event_tags"],
            "event_timestamps": observation["event_timestamps"],
            "visual_summary": observation["visual_summary"],
            "visual_review_state": "verified-full-duration-timeline-0.5s",
            "transcript": transcript.get("text", ""),
            "transcript_review_state": transcript.get("review_state", "pending"),
            "transcript_quality_flag": transcript_quality(transcript),
            "transcript_model": transcript.get("model", ""),
            "notes": "Visual review covers the full duration at 0.5-second intervals; ASR remains draft until independent audio review.",
        })
    with (EVAL / "control_annotations.csv").open("w", newline="", encoding="utf-8") as handle:
        writer = csv.DictWriter(handle, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)
    print(f"annotations={len(rows)} transcripts={len(transcripts)}")


if __name__ == "__main__":
    main()
