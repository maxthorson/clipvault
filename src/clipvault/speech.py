"""Turn what the speech model hears on each track into one clip's transcript.

Losing something a person said is worse than keeping a little noise, so text is only
left out when it has no words, or when the model itself doubted that anyone spoke.
"""
from __future__ import annotations

import json
import math
import re
from typing import Any, Callable, Iterable

from clipvault import recorders
from clipvault.domain import Transcript

LANGUAGE = "en"
VERSION = f"speech-v2:{LANGUAGE}"
# Transcripts from before versions. They stand unless `usable` finds a known fault.
EARLIER = ""

SEPARATE = {"Game", "Mic", "Chat", "Desktop"}
# What Whisper writes for silence and hum. People say these too, so the phrase alone
# decides nothing. Above 0.6 Whisper itself calls a part silent, unless it was sure of the
# words. The second limit covers those it was not sure of. Neither is calibrated on clips.
_INVENTED = {"thank you", "thank you so much", "thank you very much", "thanks for watching",
             "thank you for watching", "please subscribe", "bye", "you"}
NO_SPEECH, UNSURE = 0.6, -0.5


def has_words(text: Any) -> bool:
    return any(character.isalnum() for character in str(text or ""))


def _number(value: Any) -> float | None:
    try:
        value = float(value)
    except (TypeError, ValueError):
        return None
    return value if math.isfinite(value) else None


def _invented(segment: dict, text: str) -> bool:
    silent, sure = _number(segment.get("no_speech_prob")), _number(segment.get("avg_logprob"))
    return (silent is not None and sure is not None and silent > NO_SPEECH and sure < UNSURE
            and " ".join(_words(text)) in _INVENTED)


def clean(transcript: Transcript, duration: float = 0.0) -> tuple[Transcript, int]:
    """Segments with text and usable times, and how many parts were noise."""
    kept, noise, last = [], 0, 0.0
    for value in transcript.segments:
        text = str(value.get("text", "")).strip() if isinstance(value, dict) else ""
        if not text:
            continue
        if not has_words(text) or _invented(value, text):
            noise += 1
            continue
        # Words without a usable time are still words. They follow the previous ones.
        start, end = _number(value.get("start", 0)), _number(value.get("end"))
        start = last if start is None else max(0.0, start)
        last = max(start, start if end is None else end)
        kept.append({"start": start, "end": last, "text": text})
    said = transcript.text.strip()
    if noise or not has_words(said):
        said = " ".join(segment["text"] for segment in kept)
    elif not kept:
        kept = [{"start": 0.0, "end": max(0.0, duration), "text": said}]
    return Transcript(said, transcript.language, kept), noise


def _words(text: str) -> list[str]:
    return re.findall(r"\w+", text.casefold())


def _repeats(segment: dict, heard: list[dict]) -> bool:
    """Whether another track already has these words at this time, give or take a second.

    Time alone is not enough: people talk over each other.
    """
    near = {word for other in heard for word in _words(other["text"])
            if other["start"] - 1 < segment["end"] and segment["start"] < other["end"] + 1}
    words = _words(segment["text"])
    return sum(word in near for word in words) * 2 >= len(words)


def track_names(value: str | None) -> list[str]:
    names = json.loads(value or "[]")
    return names if isinstance(names, list) else []


def mixes(names: Iterable[str]) -> set[int]:
    """Tracks that repeat the separate ones beside them."""
    names = list(names)
    return {i for i, name in enumerate(names) if name == recorders.MIX} if SEPARATE & set(names) else set()


def listen(paths: list, names: list[str], transcribe: Callable, *, duration: float = 0.0,
           skip: Iterable[int] = (), check: Callable[[], None] = lambda: None) -> tuple[list[Transcript], int]:
    """Transcribe every track that can add speech. The answer keeps the tracks' order.

    A mix is heard last. If the separate tracks hold this player and the others, it is only
    needed when they are all silent. Otherwise it adds what they miss, such as a voice chat
    that is only in the mix.
    """
    found, noise = [Transcript("") for _ in paths], 0
    repeating = mixes(names)
    both_sides = "Mic" in names and bool({"Chat", "Desktop"} & set(names))
    for index in sorted(range(len(paths)), key=lambda i: (i in repeating, i)):
        check()
        heard = [segment for transcript in found for segment in transcript.segments]
        if index in skip or index in repeating and both_sides and heard:
            continue
        found[index], dropped = clean(transcribe(paths[index], LANGUAGE), duration)
        noise += dropped
        if index in repeating and heard:
            new = [segment for segment in found[index].segments if not _repeats(segment, heard)]
            found[index] = Transcript(" ".join(segment["text"] for segment in new), LANGUAGE, new)
    return found, noise


def usable(payload: dict[str, Any], version: str, tracks: int, names: list[str]) -> bool:
    """Whether a saved transcript still stands. Most earlier ones do, and each costs minutes to redo."""
    if "segments" not in payload or payload.get("tracks") != tracks or payload.get("unread"):
        return False
    return version == VERSION or (
        version == EARLIER and payload.get("language", LANGUAGE) == LANGUAGE and not unheard(payload, names))


def unheard(payload: dict[str, Any], names: list[str]) -> bool:
    """Earlier versions never listened to a mix, even when the other tracks were silent."""
    return bool(mixes(names)) and not has_words(payload.get("text"))


def status(artifact: dict[str, Any] | None, fingerprint: str, state: str) -> str:
    """Why a clip has the transcript it has, so an empty one can be explained."""
    if not artifact or artifact["input_fingerprint"] != fingerprint:
        return "failed" if state.startswith("failed") else "pending"
    payload = artifact["payload"]
    if payload.get("unread"):
        return "partial"
    if payload.get("tracks") == 0:
        return "no_audio"
    return "ready" if has_words(payload.get("text")) else "no_speech"
