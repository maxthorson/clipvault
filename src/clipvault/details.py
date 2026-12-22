"""Present known clip properties only when opening the detail view."""
from collections import Counter


def _fmt(n, unit="", scale=1):
    if n is None:
        return ""
    return f"{n / scale:,.3f}".rstrip("0").rstrip(".") + unit


def _size(row, prefix=""):
    w, h = row.get(prefix+"width"), row.get(prefix+"height")
    return f"{w:g} × {h:g}" if w and h else ""


def _join(*values):
    return " · ".join(str(v) for v in values if v)


def _codec(stream):
    return _join(stream.get("codec_name", "").upper(), stream.get("profile"))


def sections(clip):
    output = []

    def add(title, items):
        fields = []
        for k, value in items:
            if isinstance(value, bool):
                value = "Yes" if value else "No"
            if value is not None and value != "":
                fields.append(dict(label=k, value=str(value)))
        if fields:
            output.append(dict(title=title, fields=fields))

    media = clip.get("media", {})
    f, v, c = (media.get(k, {}) for k in ("file", "video", "capture"))
    totals = Counter(e["type"] for e in clip.get("events", []) if e.get("scope") == "player")
    add("Game", [
        ("Game", clip.get("game")), ("Identified by", clip.get("game_source")),
        ("Map", clip.get("map_name")), ("Map source", clip.get("map_source")),
        ("Possible maps", " or ".join(clip.get("map_candidates", []))),
        ("Setting", clip.get("setting")), ("Mode", _join(*clip.get("modes", []))),
        ("Island code", clip.get("island_code")),
        ("Objective", _join(*clip.get("objectives", []))),
        ("Activity", _join(*clip.get("activities", []))),
        ("Round score", _join(*clip.get("scores", []))), ("Progress shown", clip.get("progress")),
        ("Dimension", clip.get("dimension")), ("Days played", _join(*clip.get("days", []))),
        ("Positions shown", _join(*clip.get("positions", []))),
        ("Died at", _join(*clip.get("death_places", []))),
        ("Advancements", _join(*clip.get("advancements", []))),
        ("Course", clip.get("race_name")), ("Car", clip.get("car")),
        ("Race position", clip.get("race_position")), ("Time target", clip.get("target")),
        ("Your moments", _join(*(f"{k.capitalize()} × {n}" for k,n in totals.items()))),
        ("On screen", _join(*dict.fromkeys(a["name"] for a in clip.get("areas", [])))),
    ])
    add("File", [
        ("Filename", clip.get("filename")), ("Recorded", clip.get("recorded_at")),
        ("Time source", clip.get("date_source")), ("Duration", _fmt(clip.get("duration"), " s")),
        ("Size", _fmt(f.get("size") or clip.get("size"), " MB", 1e6)), ("Container", f.get("extension")),
        ("Total bitrate", _fmt(f.get("bit_rate"), " Mbps", 1e6)), ("Encoder", f.get("encoder")),
        ("File title", f.get("title")), ("Container time", f.get("creation_time")),
    ])
    add("Video", [
        ("Resolution", _size(v)), ("Frame rate", _fmt(v.get("fps"), " fps")), ("Codec", _codec(v)),
        ("Video bitrate", _fmt(v.get("bit_rate"), " Mbps", 1e6)), ("Aspect ratio", v.get("display_aspect_ratio")),
        ("Frame count", _fmt(v.get("nb_frames"))), ("Pixel format", v.get("pix_fmt")),
        ("Bit depth", _fmt(v.get("bits_per_raw_sample"), " bit")),
        ("Color", _join(*dict.fromkeys(v.get(k) for k in ("color_space","color_primaries","color_transfer")))),
        ("HDR capture", c.get("hdr_enabled")), ("Scan", v.get("field_order")),
    ])
    spoken = Counter(s.get("track", 0) for s in clip.get("transcript_segments", []))
    for i, a in enumerate(media.get("audio", [])):
        add(f"Audio {i+1} · {a['name']}", [
            ("Codec", _codec(a)), ("Channels", _join(_fmt(a.get("channels")), a.get("channel_layout"))),
            ("Sample rate", _fmt(a.get("sample_rate"), " kHz", 1000)),
            ("Bitrate", _fmt(a.get("bit_rate"), " kbps", 1000)), ("Length", _fmt(a.get("duration"), " s")),
            ("Start", _fmt(a.get("start_time"), " s")), ("Language", a.get("language")),
            ("Recorder gain", _fmt(a.get("volume"), "%", .01)), ("Muted in recorder", a.get("muted")),
            ("Transcript passages", spoken[i]),
        ])
    origin = media.get("source", {})
    add("Capture", [
        ("Recorder", media.get("recorder")), ("Recognized by", origin.get("evidence")),
        ("Name shows", {"end": "When the clip was saved", "start": "When recording started"}.get(origin.get("marks"))),
        ("Highlight", origin.get("event")), ("Microphone file", origin.get("microphone")), ("Original title", c.get("name")), ("Notes", c.get("description")),
        ("Recorder tags", _join(*c.get("tags", []))), ("Game label", c.get("last_game_name")),
        ("Capture mode", c.get("capture_mode")), ("Auto-clipped", c.get("is_autoclipped")),
        ("Trigger", _join(*dict.fromkeys(c.get(k) for k in ("trigger_type","trigger_name","autoclip_trigger")))),
        ("Source size", _size(c, "resolution_")), ("Target rate", _fmt(c.get("framerate"), " fps")),
        ("Manual trim", c.get("is_manually_trimmed")), ("Crop", c.get("crop_format")),
        ("In point", _fmt(c.get("clip_start_point"), " s")), ("Out point", _fmt(c.get("clip_end_point"), " s")),
        ("Source length", _fmt(c.get("full_length"), " s")),
        ("Last edit", c.get("last_user_edit_timestamp") or c.get("last_edit_timestamp")),
    ])
    add("Recorder diagnostics", [
        ("Duplicate frames", _fmt(c.get("duplicated_frames_count"))),
        ("Video drops", _fmt(c.get("video_drop"))), ("Audio drops", _fmt(c.get("audio_drop"))),
        ("Final A/V delta", _fmt(c.get("video_audio_last_ts_diff"), " ms", .001)),
    ])
    return output
