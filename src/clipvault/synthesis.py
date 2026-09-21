from __future__ import annotations

import re
from collections import Counter
from pathlib import Path

from clipvault.domain import ClipEvidence


def game_from_filename(filename: str) -> str:
    stem = Path(filename).stem
    if "__" not in stem:
        return "Unknown"
    value = stem.split("__", 1)[0].replace("_", " ").replace("-", " ").strip()
    return value.title() if value and not value.isdigit() else "Unknown"


def synthesize(
    filename: str,
    evidence: ClipEvidence,
    transcript: str,
    duration: float,
    thumbnail: str,
    governed_tags: list[str] | None = None,
) -> dict[str, object]:
    filename_game = game_from_filename(filename)
    game = filename_game if filename_game != "Unknown" else evidence.game or "Unknown"
    if governed_tags is None:
        tags = [game.lower()] if game != "Unknown" else []
        tags.extend(evidence.tags)
    else:
        tags = list(governed_tags)
    if transcript and governed_tags is None:
        for reaction in ("no way", "let's go", "gg", "lol", "omg"):
            if reaction in transcript.lower():
                tags.append(reaction)
    tags = list(dict.fromkeys(re.sub(r"\s+", "-", tag.strip().lower()) for tag in tags if tag.strip()))
    parts = [f"{game} clip."]
    if evidence.scene:
        parts.append(evidence.scene)
    if evidence.action:
        parts.append(f"Action: {evidence.action}.")
    if evidence.notable:
        parts.append(f"Notable: {'; '.join(evidence.notable)}.")
    if transcript:
        parts.append(f"Spoken: {transcript[:500]}")
    if evidence.onscreen_text:
        parts.append(f"On-screen text: {' | '.join(evidence.onscreen_text)}")
    return {
        "game": game,
        "duration": duration,
        "transcript": transcript,
        "summary": " ".join(parts).strip(),
        "tags": ", ".join(tags),
        "onscreen_text": " | ".join(evidence.onscreen_text),
        "characters": ", ".join(evidence.characters),
        "locations": ", ".join(evidence.locations),
        "notable": " | ".join(evidence.notable),
        "thumbnail_path": thumbnail,
    }


def merge_clip_evidence(parts: list[ClipEvidence]) -> ClipEvidence:
    """Combine chronological segment evidence without inventing a new inference."""
    games = [
        part.game.strip()
        for part in parts
        if part.game.strip().casefold() not in {"", "unknown", "none", "n/a"}
    ]
    game = Counter(games).most_common(1)[0][0] if games else "Unknown"

    def unique(values: list[str]) -> list[str]:
        result = []
        seen = set()
        for value in values:
            cleaned = value.strip()
            folded = cleaned.casefold()
            if not cleaned or folded in {"unknown", "none", "n/a"} or folded in seen:
                continue
            seen.add(folded)
            result.append(cleaned)
        return result

    return ClipEvidence(
        game=game,
        scene=" | ".join(unique([part.scene for part in parts])),
        action=" | ".join(unique([part.action for part in parts])),
        characters=unique([value for part in parts for value in part.characters]),
        locations=unique([value for part in parts for value in part.locations]),
        onscreen_text=unique([value for part in parts for value in part.onscreen_text]),
        notable=unique([value for part in parts for value in part.notable]),
        tags=unique([value for part in parts for value in part.tags]),
        raw="\n".join(part.raw for part in parts if part.raw),
    )


VISION_PROMPT_VERSION = "clip-evidence-v3-known-game"
VISION_PROMPT = """Analyze these chronological frames from one segment of a gaming clip.
Use visible evidence only. Do not guess events, characters, maps, or readable text.
Keep scene and action concise. Return at most five reusable, literal visual tags;
do not use game titles as tags.
Return one JSON object with exactly these keys:
game (string), scene (string), action (string), characters (string array),
locations (string array), onscreen_text (string array), notable (string array),
tags (string array). Use empty strings or arrays when evidence is absent."""
