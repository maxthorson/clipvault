"""A log for the person using the app: what happened, and what they can do about it.

Entries never hold speech, on-screen text, model answers, player names or full
paths. Writing one is best effort and must never disturb the work it describes.
"""
from __future__ import annotations

import json
import re
import threading
import time
import traceback
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path

from clipvault.model_downloads import model_names

LEVELS = ("error", "warning", "info")
SOURCES = ("models", "pipeline", "media", "library", "engine")
ACTIONS = ("", "retryClip", "openClip", "downloadModels", "chooseFolder", "rescan",
           "installTesseract", "installFFmpeg", "unloadModels")
KEEP = 5000
FIELDS = "id,at,level,source,code,message,detail,clip_id,filename,action,count"

_PATH = re.compile(r"(?<![\w/.~])~?/(?=[^/\s])(?:(?:[^/\n'\"]|(?<=\w)'(?=\w))+/)+(?:[^\s/'\"]|(?<=\w)'(?=\w))*(?:(?: [^\s/'\"]+)*\.\w{2,4}\b)?")
QUOTED = re.compile(r"(?<!\w)(?:'([^'\n]*)'|\"([^\"\n]*)\")(?!\w)")
_PRIVATE_KEYS = {"text", "onscreen_text", "characters", "notable", "scene", "action", "raw", "detail"}


def now():
    return datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")


def _short(path):
    path = path.rstrip("/")
    name = path.rsplit("/", 1)[-1]
    home = str(Path.home())
    if path in (home, "~"):
        return "~"
    return ("~/" if path.startswith(("~", home + "/")) else "") + "…/" + name


def redact(text, clip=None, private=()):
    """Keep the technical facts and drop where files live and what was said."""
    text = re.sub(r"\bfile://(?=/)", "", str(text))
    source = str((clip or {}).get("filepath") or "")
    if source:
        text = text.replace(source, clip["filename"])
        parent = source.rsplit("/", 1)[0]
        if len(parent) > 1:
            text = text.replace(parent, "…")

    def quoted(match):
        value = match[1] if match[1] is not None else match[2]
        if value.startswith(("/", "~/")):
            return f"'{_short(value)}'"
        keep = not re.search(r"\s", value) or (clip and value == clip["filename"])
        return match[0] if keep else "'…'"

    text = QUOTED.sub(quoted, text)
    text = _PATH.sub(lambda match: _short(match[0]), text)
    text = text.replace(str(Path.home()), "~")
    return _scrub(text, private) if private else text


def _scrub(text, private):
    """Remove private strings, and any three words in a row that come from one."""
    folded, runs = text.casefold(), set()
    for value in sorted({v.strip() for v in private}, key=len, reverse=True):
        words = re.findall(r"\w+", value.casefold())
        runs.update(zip(words, words[1:], words[2:]))
        if len(value) > 2 and value.casefold() in folded:
            text = re.sub(rf"(?<!\w){re.escape(value)}(?!\w)", "[private]", text, flags=re.I)
    words = list(re.finditer(r"\w+", text))
    said = [word[0].casefold() for word in words]
    for i in reversed(range(len(words) - 2)):
        if tuple(said[i:i+3]) in runs:
            text = text[:words[i].start()] + "[private]" + text[words[i+2].end():]
    return re.sub(r"\[private\](?:\W*\[private\])+", "[private]", text)


def _strings(value, private=False):
    if isinstance(value, str):
        if private:
            yield value
            yield from value.splitlines()
    elif isinstance(value, dict):
        for key, item in value.items():
            yield from _strings(item, private or key in _PRIVATE_KEYS)
    elif isinstance(value, list):
        for item in value:
            yield from _strings(item, private)


def private_text(storage, clip_id):
    """Everything heard or read in a clip so far, to keep it out of error text."""
    with storage.connect() as db:
        rows = db.execute("""SELECT payload_json FROM artifacts WHERE clip_id=? AND
            (stage IN ('transcript','vision','hud') OR stage LIKE 'vision-segment-%')""", (clip_id,)).fetchall()
    return {text for row in rows for text in _strings(json.loads(row[0]))}


def describe(error, *, trace=False):
    """The exception as technical detail, with the reason a media tool printed."""
    lines = [f"{type(error).__name__}: {' '.join(str(error).split())}"]
    stderr = getattr(error.__cause__, "stderr", None) or b""
    if isinstance(stderr, bytes):
        stderr = stderr.decode("utf-8", "replace")
    # The first lines name the cause. Later ones only repeat that it failed.
    lines += [f"Tool output: {re.sub(r' @ 0x[0-9a-f]+', '', line)}" for line in stderr.strip().splitlines()[:2]]
    if trace:
        stack = "".join(traceback.format_exception(error)).strip().splitlines()
        lines += [line for line in stack if line.strip(" ~^")][-15:]
    return "\n".join(lines)


class Logbook:
    """Safe to call from any thread. Repeats within one batch raise a count."""

    def __init__(self, storage, emit=lambda _event, _payload: None):
        self.storage = storage
        self.emit = emit
        self._lock = threading.Lock()
        self._batch = ""
        self._current = threading.local()

    @contextmanager
    def batch(self, token):
        self._batch = token
        try:
            yield
        finally:
            self._batch = ""

    def attach(self, clip):
        """Name the clip this thread is working on, so model reports can say which."""
        self._current.clip = clip

    @property
    def clip(self):
        return getattr(self._current, "clip", None)

    def add(self, level, source, code, message, detail="", *, clip=None, action="", error=None):
        """Write one entry. Use {clip} in message for the name. Never raises."""
        try:
            return self._add(level, source, code, message, detail, clip or self.clip, action, error)
        except Exception:
            return None

    def _add(self, level, source, code, message, detail, clip, action, error):
        clip = clip and {"id": clip["id"], "filename": clip["filename"], "filepath": clip.get("filepath", "")}
        if error is not None:
            detail = "\n".join(filter(None, (detail, describe(error, trace=level == "error"))))
            detail = redact(detail, clip, private_text(self.storage, clip["id"]) if clip else ())
        else:
            detail = redact(detail, clip)
        detail = "\n".join(line[:400] for line in detail.splitlines())[:4000]
        message = redact(message).replace("{clip}", f"“{clip['filename']}”" if clip else "A clip")
        clip_id, filename = (clip["id"], clip["filename"]) if clip else (None, "")
        with self._lock:
            # Outside a batch, repeats within the same hour belong together.
            batch = self._batch or "idle:" + now()[:13]
            with self.storage.connect() as db:
                db.execute("PRAGMA busy_timeout=3000")
                db.execute("BEGIN IMMEDIATE")
                row = db.execute("""SELECT id FROM logs WHERE batch=? AND code=? AND clip_id IS ? AND message=?
                    ORDER BY id DESC LIMIT 1""", (batch, code, clip_id, message)).fetchone()
                if row:
                    entry_id = row["id"]
                    db.execute("UPDATE logs SET count=count+1,at=?,detail=? WHERE id=?",
                               (now(), detail, entry_id))
                else:
                    entry_id = db.execute(
                        """INSERT INTO logs(at,level,source,code,message,detail,clip_id,filename,action,batch)
                        VALUES(?,?,?,?,?,?,?,?,?,?)""",
                        (now(), level, source, code, message, detail, clip_id, filename, action, batch),
                    ).lastrowid
                    db.execute("DELETE FROM logs WHERE id<=?", (entry_id - KEEP,))
                entry = dict(db.execute(f"SELECT {FIELDS} FROM logs WHERE id=?", (entry_id,)).fetchone())
        self.emit("logAdded", entry)
        return entry

    def entries(self, *, level="", source="", clip_id=None, before=None, limit=100):
        """Newest first. Counts cover the same source and clip, at every level."""
        where, params = ["1"], []
        if source:
            where.append("source=?")
            params.append(source)
        if clip_id is not None:
            where.append("clip_id=?")
            params.append(int(clip_id))
        with self.storage.connect() as db:
            counts = dict.fromkeys(LEVELS, 0)
            counts.update(db.execute(
                f"SELECT level,COUNT(*) FROM logs WHERE {' AND '.join(where)} GROUP BY level", params).fetchall())
            if level:
                where.append("level=?")
                params.append(level)
            if before is not None and str(before).isdigit():
                # An entry moves up when it repeats, so continue from where it is now.
                row = db.execute("SELECT at FROM logs WHERE id=?", (int(before),)).fetchone()
                where.append("(at,id)<(?,?)" if row else "id<?")
                params += [row["at"], int(before)] if row else [int(before)]
            elif before:
                where.append("at<?")
                params.append(str(before))
            rows = db.execute(f"SELECT {FIELDS} FROM logs WHERE {' AND '.join(where)} ORDER BY at DESC,id DESC LIMIT ?",
                              (*params, max(1, min(int(limit), 500)))).fetchall()
        return {"entries": [dict(row) for row in rows], "counts": counts}

    def clear(self):
        with self._lock, self.storage.connect() as db:
            return {"cleared": db.execute("DELETE FROM logs").rowcount}


NAMES = {"vision": "video", "transcription": "speech", "embedding": "search"}


def model_event(log, role, kind, **facts):
    """Turn a provider's report into a log entry. See providers.base.no_event."""
    name = NAMES.get(role, role)
    known = [("model", "{}"), ("seconds", "{:.1f} s"), ("memory", "{} in memory"), ("attempts", "{} attempts"),
             ("tokens", "{} tokens"), ("characters", "{} characters"), ("finish", "stopped by {}"),
             ("segments", "{} segments")]
    if facts.get("model"):
        facts["model"] = model_names().get(facts["model"], facts["model"])
    if facts.get("memory"):
        facts["memory"] = f"{facts['memory'] / 1e9:.1f} GB"
    detail = " · ".join(text.format(facts[key]) for key, text in known if facts.get(key) is not None)
    entry = {
        "loaded": ("info", "model_loaded", f"The {name} model is loaded and ready."),
        "unloaded": ("info", "model_unloaded", f"The {name} model was unloaded to free memory."),
        "repaired": ("info", "model_output_repaired",
                     f"The {name} model gave an unclear answer about part of {{clip}}, and it was repaired."),
        "truncated": ("warning", "model_output_cut_off",
                      f"The {name} model's answer about part of {{clip}} was cut off, so a detail there may be missing."),
        "ignored": ("warning", "model_output_ignored",
                    f"Part of {{clip}} was left out because the {name} model's answer could not be used."),
        "noise": ("info", "speech_noise",
                  "Some sound in {clip} was noise rather than speech, so it was left out of the transcript."),
    }.get(kind)
    if entry:
        level, code, message = entry
        log.add(level, "models", code, message, detail)


def stamp():
    return f"batch:{time.time_ns()}"
