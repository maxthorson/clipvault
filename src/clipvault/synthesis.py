from __future__ import annotations

import re
from collections import Counter
from pathlib import Path

from clipvault.domain import ClipEvidence


def game_from_filename(filename: str) -> str:
    stem = Path(filename).stem
    if "__" in stem:
        value = stem.split("__", 1)[0]
    else:
        match = re.match(r"^(.+?)[ _-]+20\d\d[-.]\d\d[-.]\d\d[ T_-]", stem)
        if not match or match[1].lower() in {"clip", "video", "recording", "screen recording", "replay", "desktop"}:
            return "Unknown"
        value = match[1]
    value = value.replace("_", " ").strip()
    known = {"cs2": "Counter-Strike 2", "counter-strike 2": "Counter-Strike 2",
             "counter strike 2": "Counter-Strike 2", "gta v": "GTA V"}
    if value.lower() in known:
        return known[value.lower()]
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


VISION_PROMPT_VERSION = "game-hud-v7"
VISION_PROMPT = """Read the game interface in these ordered frames, not the game world.
Return only compact JSON with exactly these keys in this order:
{"game":"","onscreen_text":[],"locations":[],"notable":[],"scene":"","action":"","characters":[],"tags":[]}
Transcribe exact HUD announcements and results in onscreen_text. In locations include
only a printed map title, never a callout. Use this game's own HUD conventions to
distinguish the recording player's awards from global announcements. In notable,
label a personal award only as "kill|EXACT TEXT", "death|EXACT TEXT", "ace|EXACT TEXT",
"clutch|EXACT TEXT" or "goal|EXACT TEXT" with the exact first-person banner. Never
label a replay, spectator view, chat or feed. When unsure leave notable empty. Don't describe movement,
people, objects, or scenery. Do not infer kills from action, an assist or a death screen.
Do not count kills from a scoreboard or attribute another player's actions to the viewer.
Ignore chat, usernames, performance stats and repeated text. Keep unused fields empty.
Use at most six phrases of at most six words. Omit anything unclear."""
