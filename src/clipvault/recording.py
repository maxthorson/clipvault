"""Read capture metadata without indexing unrelated recorder settings or paths."""
from __future__ import annotations

import json
import re
from datetime import datetime
from pathlib import Path

from clipvault import recorders


def _role(label: str) -> str:
    label = label.casefold().strip()
    if re.search(r"\b(mic|microphone|input|my voice)\b", label) or label == "voice":
        return "Mic"
    if re.search(r"\b(chat|discord|communications|party|teamspeak)\b", label):
        return "Chat"
    if re.search(r"\b(game|gameplay|game audio)\b", label):
        return "Game"
    return ""


def recording_info(path: Path, data: dict) -> dict:
    tags = {k.casefold(): v for k, v in data.get("format", {}).get("tags", {}).items()}
    parts = sorted((k for k in tags if re.fullmatch(r"steelseries_meta\d+", k)),
                   key=lambda k: int(k.removeprefix("steelseries_meta")))
    try:
        meta = json.loads("".join(tags[k] for k in parts)) if parts else {}
    except (TypeError, ValueError):
        meta = {}
    if not isinstance(meta, dict):
        meta = {}
    # SteelSeries describes its own files. Other apps are recognized by layout.
    found = None if meta else recorders.identify(path, data)
    recorded, source = "", ""
    if found and found.recorded:
        recorded, source = found.recorded.isoformat(timespec="seconds"), found.recorded_evidence
    for key, value in (("recorder", meta.get("recording_timestamp")),
                       ("filename", path.stem), ("container", tags.get("creation_time"))):
        if recorded or not value:
            continue
        try:
            if key == "filename":
                match = re.search(r"(\d{4}[-.]\d\d[-.]\d\d)[ _T-]+(\d\d[-.:]\d\d[-.:]\d\d)", value)
                if not match:
                    continue
                value = match[1].replace(".", "-") + "T" + re.sub("[-.]", ":", match[2])
            dt = datetime.fromisoformat(value)
            if key == "container" and dt.tzinfo:
                dt = dt.astimezone()
            recorded, source = dt.isoformat(timespec="seconds"), key
            break
        except (TypeError, ValueError, OverflowError):
            continue
    tracks = []
    props = meta.get("audio_tracks_props") or []
    for stream in data.get("streams", []):
        if stream.get("codec_type") != "audio":
            continue
        i = len(tracks)
        labels = [stream.get("tags", {}).get(k, "") for k in ("title", "handler_name")]
        if not meta:
            labels.append(stream.get("tags", {}).get("name", ""))
        if isinstance(props, list) and i < len(props) and isinstance(props[i], dict):
            labels.append(props[i].get("name", ""))
        role = next((r for v in labels if isinstance(v, str)
                     and (r := _role(v) or ("" if meta else recorders.role(v)))), "")
        tracks.append(role or f"Track {i+1}")
    if found and len(tracks) == len(found.tracks) and all(t.startswith("Track ") for t in tracks):
        tracks = list(found.tracks)
    def clean(value):
        return value.strip()[:85] if isinstance(value, str) else ""
    return dict(game=clean(meta.get("last_game_name") or tags.get("game")),
                map=clean(meta.get("map_name") or tags.get("map_name") or tags.get("map")),
                recorded_at=recorded, date_source=source, tracks=tracks,
                media=_metadata(path, data, meta, tags, tracks, props, found))


def _text(value, limit=160):
    return " ".join(value.split())[:limit] if isinstance(value, str) else ""


def _number(value):
    from math import isfinite
    try:
        n = float(value)
        return n if isfinite(n) and abs(n) < 1e16 else None
    except (TypeError, ValueError, OverflowError):
        return None


def _rate(value):
    from fractions import Fraction
    try:
        fps = float(Fraction(str(value)))
        return round(fps, 3) if 0 < fps <= 1000 else None
    except (ValueError, ZeroDivisionError, OverflowError):
        return None


def _stream(stream, numeric, strings):
    values = {k: _number(stream.get(k)) for k in numeric.split()}
    values.update({k: _text(stream.get(k)) for k in strings.split()})
    return {k: v for k, v in values.items() if v not in (None, "", "unknown", "N/A")}


def _metadata(path, data, meta, tags, tracks, props, found=None):
    streams = data.get("streams", [])
    video = next((s for s in streams if s.get("codec_type") == "video"
                  and not s.get("disposition", {}).get("attached_pic")), {})
    v = _stream(video, "width height nb_frames bit_rate duration start_time bits_per_raw_sample",
                "codec_name profile pix_fmt display_aspect_ratio color_space color_primaries color_transfer field_order")
    v["fps"] = _rate(video.get("avg_frame_rate")) or _rate(video.get("r_frame_rate"))
    audio = []
    for i, stream in enumerate(s for s in streams if s.get("codec_type") == "audio"):
        row = _stream(stream, "channels sample_rate bit_rate duration start_time", "codec_name profile channel_layout")
        row["name"] = tracks[i]
        language = _text(stream.get("tags", {}).get("language"))
        if language and language != "und":
            row["language"] = language
        if isinstance(props, list) and i < len(props) and isinstance(props[i], dict):
            if isinstance(props[i].get("muted"), bool):
                row["muted"] = props[i]["muted"]
            row["volume"] = _number(props[i].get("volume"))
        audio.append(row)
    # Whitelist recording properties. Do not retain device IDs, session identifiers,
    # local thumbnail paths, account details, share history or raw event payloads.
    capture = _stream(meta, """clip_start_point clip_end_point full_length duplicated_frames_count
                      audio_drop video_drop video_audio_last_ts_diff framerate resolution_width resolution_height""",
                      """name description last_game_name last_edit_timestamp last_user_edit_timestamp
                      capture_mode trigger_type trigger_name autoclip_trigger crop_format""")
    for k in ("is_autoclipped", "is_manually_trimmed", "hdr_enabled"):
        if isinstance(meta.get(k), bool):
            capture[k] = meta[k]
    if isinstance(meta.get("tags"), list):
        capture["tags"] = [_text(t, 50) for t in meta["tags"][:40] if _text(t)]
    bookmarks = []
    events = meta.get("gamesense_events")
    if isinstance(events, list):
        for item in events[:200]:
            if not isinstance(item, dict):
                continue
            time = _number(item.get("clip_timestamp"))
            name = _text(item.get("unlocalized_display_name"), 60)
            if item.get("localized_name_key") == "moments.timelineEvents.savedClip":
                name = "Clip saved"
            if name and time is not None and 0 <= time <= (_number(data.get("format", {}).get("duration")) or 0):
                bookmarks.append({"name": name, "start": time})
    file = _stream(data.get("format", {}), "size duration bit_rate", "format_long_name")
    file.update(extension=path.suffix.lstrip(".").upper(), encoder=_text(tags.get("encoder")),
                creation_time=_text(tags.get("creation_time")), title=_text(tags.get("title")))
    media = dict(file=file, video=v, audio=audio, capture=capture, markers=bookmarks,
                 recorder="SteelSeries Moments" if meta else found.recorder if found else "")
    if found:
        media["source"] = found.summary()
    return media
