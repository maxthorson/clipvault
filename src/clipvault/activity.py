"""What happened to each clip: stage timings, what was found and what to do next."""
from __future__ import annotations

import functools
import json
import re
import time
from collections import Counter
from pathlib import Path
from statistics import median

from clipvault import logbook, places
from clipvault.domain import JobState
from clipvault.model_downloads import model_names

STAGES = (
    ("probing", "Read the file"), ("game", "Identify the game"), ("vision", "Watch the video"),
    ("audio", "Transcribe speech"), ("hud", "Read on-screen text"),
    ("synthesis", "Write title and tags"), ("embedding", "Prepare search"),
)
LABELS = dict(STAGES)
ORDER = list(LABELS)
ARTIFACTS = {"probe": "probing", "game-identification": "game", "vision": "vision", "transcript": "audio",
             "hud": "hud", "synthesis": "synthesis", "embedding": "embedding"}
STATES = {"probing": "probing", "extracting_frames": "vision", "analyzing_vision": "vision",
          "extracting_audio": "audio", "transcribing": "audio", "synthesizing": "synthesis", "embedding": "embedding"}
IDENTIFIED = {
    "recorder": "Recorder metadata", "filename": "File name", "layout": "Screen layout", "vision": "Video model",
    "recorder + layout": "Recorder metadata and screen layout", "filename + layout": "File name and screen layout",
    "recorder + filename": "Recorder metadata and file name", "vision + layout": "Video model and screen layout",
    "vision + label": "Video model and the clip's label", "unresolved": "Not enough evidence",
    "vision + screen text": "Video model and on-screen text", "vision + name": "Video model and the file or folder name",
    "vision, whole clip": "Video model, across the whole clip", "filename + screen text": "File name and on-screen text",
    "folder + screen text": "Folder name and on-screen text",
    "conflict": "The label and the picture disagree",
}
KEEP_RUNS = 10
SLOW_FACTOR, SLOW_SECONDS, SLOW_SAMPLES = 3, 60, 5

# code: (level, source, what happened, what to do, action)
PROBLEMS = {
    "source_missing": ("warning", "library", "{clip} could not be found, so it was not indexed. Its drive may be disconnected.",
                       "Connect the drive that holds this clip, then scan again.", "rescan"),
    "access_denied": ("error", "library", "Clipvault does not have permission to open {clip}.",
                      "Choose the clips folder again to give Clipvault access, then retry this clip.", "chooseFolder"),
    "ffmpeg_missing": ("error", "media", "{clip} could not be opened because FFmpeg is not installed.",
                       "Install FFmpeg, then retry this clip.", "installFFmpeg"),
    "file_unreadable": ("error", "media", "{clip} could not be read. The file may be damaged or still being saved.",
                        "Check that this clip plays in another app, then retry it.", "retryClip"),
    "audio_unreadable": ("error", "media", "The sound in {clip} could not be read, so the clip was not finished.",
                         "Check that this clip plays with sound in another app, then retry it.", "retryClip"),
    "media_timeout": ("error", "media", "{clip} took too long to read. A slow drive can cause this.",
                      "Retry this clip. If it happens again, copy it to a faster drive first.", "retryClip"),
    "disk_full": ("error", "engine", "{clip} could not be finished because the disk is full.",
                  "Free up some disk space, then retry this clip.", "retryClip"),
    "out_of_memory": ("error", "models", "{clip} needed more memory than was free.",
                      "Close other large apps or unload the models, then retry this clip.", "unloadModels"),
    "models_missing": ("error", "models", "{clip} could not be indexed because a model is not downloaded.",
                       "Download the models in Settings, then retry this clip.", "downloadModels"),
    "engine_incomplete": ("error", "engine", "{clip} could not be indexed because part of the engine is not installed.",
                          "Install the latest Clipvault build, then retry this clip.", "retryClip"),
    "interrupted": ("warning", "pipeline", "{clip} was interrupted before it finished. The parts already done were kept.",
                    "Retry this clip. It continues from the last saved step.", "retryClip"),
    "vision_failed": ("error", "models", "The video model stopped while watching {clip}, so the clip was not finished.",
                      "Retry this clip. The parts already done are kept.", "retryClip"),
    "speech_failed": ("error", "models", "The speech model stopped while listening to {clip}, so the clip was not finished.",
                      "Retry this clip. The parts already done are kept.", "retryClip"),
    "search_failed": ("error", "models", "{clip} could not be prepared for search, so it was not finished.",
                      "Retry this clip. The parts already done are kept.", "retryClip"),
    "clip_failed": ("error", "pipeline", "{clip} could not be finished.",
                    "Retry this clip. The parts already done are kept.", "retryClip"),
}
STAGE_PROBLEMS = {"game": "vision_failed", "vision": "vision_failed", "audio": "speech_failed", "embedding": "search_failed"}
CANCELLED = "This clip was stopped before it finished. Retry it to continue from the last saved step."


def diagnose(name, message, stage="", extra=""):
    """Sort an error into a problem a person can act on."""
    said = f"{message} {extra}"
    if name in {"source_missing", "interrupted"}:
        return name
    if re.search(r"No such file or directory: ['\"](?:[^'\"]*/)?ff(?:mpeg|probe)['\"]", said):
        return "ffmpeg_missing"
    # File names are quoted. They must not decide what went wrong.
    said = logbook.QUOTED.sub(" ", said)
    if re.search(r"no space left|disk is full|disk full|not enough disk", said, re.I):
        return "disk_full"
    if name == "MemoryError" or re.search(
            r"out ?of ?memory|insufficient memory|(?:failed|unable) to allocate|attempting to allocate", said, re.I):
        return "out_of_memory"
    if name in {"ModelDownloadError", "OfflineModelError", "LocalEntryNotFoundError"} or "is not downloaded" in said:
        return "models_missing"
    if name in {"ImportError", "ModuleNotFoundError"}:
        return "engine_incomplete"
    if name == "PermissionError" or re.search(r"operation not permitted|permission denied", said, re.I):
        return "access_denied"
    if "timed out after" in said:
        return "media_timeout"
    if stage == "audio" and name == "MediaError" or re.search(r"audio track", said, re.I):
        return "audio_unreadable"
    if name == "MediaError":
        return "file_unreadable"
    return STAGE_PROBLEMS.get(stage, "clip_failed")


def problem(error, stage="", source=None):
    if source is not None and not Path(source).exists():
        return "source_missing"
    extra = getattr(error.__cause__, "stderr", None) or b""
    extra = extra.decode("utf-8", "replace") if isinstance(extra, bytes) else str(extra)
    return diagnose(type(error).__name__, str(error), stage, extra)


def help_for(state, code, message, known=""):
    if state == JobState.CANCELLED:
        return {"text": CANCELLED, "action": "retryClip"}
    if state == JobState.UNAVAILABLE:
        known = "source_missing"
    elif state not in (JobState.FAILED_RETRYABLE, JobState.FAILED_TERMINAL):
        return None
    elif code == "interrupted":
        known = code
    _, _, _, text, action = PROBLEMS.get(known) or PROBLEMS[diagnose(code, message)]
    return {"text": text, "action": action}


def quiet(method):
    """Reporting is a courtesy. It must never fail the clip."""
    @functools.wraps(method)
    def wrapper(*args, **kwargs):
        try:
            return method(*args, **kwargs)
        except Exception:
            return None
    return wrapper


def length(seconds):
    if seconds < 1:
        return "under 1 s"
    if seconds < 59.5:
        return f"{round(seconds)} s"
    return f"{seconds / 60:.1f} min".replace(".0 min", " min")


def count(n, noun):
    if n != 1:
        noun = {"victory": "victories", "clutch": "clutches"}.get(noun) or noun + "s"
    return f"{n:,} {noun}"


class Run:
    """Time one pass over a clip. One small write per stage, never per segment."""

    def __init__(self, storage, job, log=None, clock=time.monotonic):
        self.storage, self.job, self.clock = storage, job, clock
        self.log = log or logbook.Logbook(storage)
        self.clip = {"id": job["clip_id"], "filename": job["filename"], "filepath": job["filepath"]}
        self.id = None
        self.stages = {}
        self.current = ""
        self.began = self.since = clock()
        self.log.attach(self.clip)

    def _save(self, outcome="running", problem=""):
        ended = outcome != "running"
        with self.storage.connect() as db:
            if self.id is None:
                self.id = db.execute("INSERT INTO runs(clip_id,started_at) VALUES(?,?)",
                                     (self.clip["id"], logbook.now())).lastrowid
                db.execute("""DELETE FROM runs WHERE clip_id=? AND id NOT IN
                    (SELECT id FROM runs WHERE clip_id=? ORDER BY id DESC LIMIT ?)""",
                           (self.clip["id"], self.clip["id"], KEEP_RUNS))
            db.execute("UPDATE runs SET stages=?,outcome=?,problem=?,finished_at=?,seconds=? WHERE id=?",
                       (json.dumps(self.stages), outcome, problem, logbook.now() if ended else None,
                        round(self.clock() - self.began, 2) if ended else None, self.id))

    def _leave(self, state=""):
        if not self.current:
            return
        stage, now = self.stages[self.current], self.clock()
        stage["seconds"] = round(stage.get("seconds", 0) + now - self.since, 2)
        stage["state"] = state or stage.pop("mark", "") or ("done" if stage.get("worked") else "reused")
        self.current, self.since = "", now

    @quiet
    def enter(self, key):
        paused = self.current
        self._leave()
        if paused and ORDER.index(key) < ORDER.index(paused):
            # Tags are chosen before the on-screen text is read, the title after.
            self.stages[paused]["state"] = "waiting"
        self.stages.setdefault(key, {})["state"] = "running"
        self.current = key
        self._save()

    @quiet
    def work(self):
        """The saved result did not fit, so this stage really runs."""
        self.stages[self.current]["worked"] = True

    @quiet
    def skip(self):
        self.stages[self.current]["mark"] = "skipped"

    @quiet
    def hud_failed(self, error):
        self.stages[self.current]["mark"] = "failed"
        self.log.add("warning", "pipeline", "hud_failed",
                     "On-screen text in {clip} could not be read, so its kills, deaths or map may be missing.",
                     clip=self.clip, action="retryClip", error=error)

    @quiet
    def no_picture(self, error):
        self.log.add("warning", "media", "no_picture", "No picture could be made for {clip}. The clip itself is not affected.",
                     clip=self.clip, action="retryClip", error=error)

    @quiet
    def sound(self, noise, trouble):
        """Say what the transcript leaves out."""
        if noise:
            logbook.model_event(self.log, "transcription", "noise", segments=noise)
        unread = [f"Track {track + 1}: {'read in part' if kind == 'partial' else 'not read'}"
                  for track, kind in sorted(trouble.items()) if kind != "silent"]
        if unread:
            self.log.add("warning", "media", "audio_incomplete",
                         "Some of the sound in {clip} could not be read, so its transcript may be incomplete.",
                         " · ".join(unread), clip=self.clip, action="retryClip")

    @quiet
    def missing(self):
        if Path(self.clip["filepath"]).parent.is_dir():
            return self._report("source_missing")
        # An unplugged drive takes every clip with it. Say so once, with a count.
        self.log.attach(None)
        self.log.add("warning", "library", "clips_unavailable",
                     "Clips were skipped because the drive or folder that holds them is not connected.",
                     action="rescan")

    def _report(self, code, error=None):
        level, source, message, _, action = PROBLEMS[code]
        self.log.add(level, source, code, message, clip=self.clip, action=action, error=error,
                     detail=f"Stage: {LABELS[self.current]}" if self.current else "")

    @quiet
    def cancelled(self):
        # The stage did not finish. It waits for the next run.
        self._leave("waiting")
        self._save("cancelled")

    @quiet
    def failed(self, error):
        code = problem(error, self.current, self.clip["filepath"])
        self._report(code, error)
        self._leave("failed")
        self._save("failed", code)

    @quiet
    def complete(self, metadata):
        self._leave()
        self._save("complete")
        seconds = self.clock() - self.began
        facts = metadata.get("highlights") or {}
        moments = _moment_count(facts.get("events"))
        worked = {key: self.stages[key]["seconds"] for key in LABELS if self.stages.get(key, {}).get("state") == "done"}
        found = f" with {count(moments, 'moment')}" if moments else ""
        self.log.add("info", "pipeline", "clip_finished", f"{{clip}} is ready{found}. "
                     + (f"It took {length(seconds)}." if worked else "Every step was already saved."),
                     " · ".join([f"{seconds:.1f} s for a {float(metadata.get('duration') or 0):.0f} s clip",
                                 *(f"{LABELS[key]} {spent:.1f} s" for key, spent in worked.items() if spent >= .05)]),
                     clip=self.clip)
        if worked and metadata.get("game", "Unknown") == "Unknown":
            why = ("the clip's label and its picture point to different games" if facts.get("game_source") == "conflict"
                   else "neither the file nor the picture gave enough evidence")
            self.log.add("warning", "pipeline", "game_unknown",
                         f"The game in {{clip}} is unknown because {why}. Game-specific moments may be missing.",
                         clip=self.clip, action="openClip")
        self._slow()

    def _slow(self):
        if not any(stage["state"] == "done" and stage["seconds"] > SLOW_SECONDS for stage in self.stages.values()):
            return
        with self.storage.connect() as db:
            recent = [json.loads(row[0]) for row in db.execute(
                "SELECT stages FROM runs WHERE outcome='complete' AND id<>? ORDER BY id DESC LIMIT 30", (self.id,))]
        for key, stage in self.stages.items():
            usual = [past[key]["seconds"] for past in recent if past.get(key, {}).get("state") == "done"]
            if (stage["state"] == "done" and stage["seconds"] > SLOW_SECONDS and len(usual) >= SLOW_SAMPLES
                    and stage["seconds"] > SLOW_FACTOR * median(usual)):
                self.log.add("warning", "pipeline", "stage_slow",
                             f"“{LABELS[key]}” was much slower than usual for {{clip}}. "
                             "A long clip, a busy Mac or a slow drive can cause this.",
                             f"{stage['seconds']:.0f} s, recent median {median(usual):.0f} s", clip=self.clip)

    @quiet
    def close(self):
        self.log.attach(None)


def _moment_count(events):
    return sum(event.get("kind", event.get("type")) != "buy phase" for event in events or ())


def _map(game, facts):
    """A map heading in a game without a catalog is free text from the screen."""
    name = facts.get("map_name") or ""
    known = facts.get("map_source") != "HUD" or name in places.MAPS.get(str(game).casefold(), ())
    return name if known else ""


@functools.lru_cache(4096)
def _headline(game, facts):
    title, events, name, source = json.loads(facts or "[null,null,null,null]")
    if name and not _map(game, {"map_name": name, "map_source": source}):
        title = (title or "").replace(f" on {name}", "").replace(f" · {name}", "")
    return title or "", _moment_count(events)


def job_rows(storage, states=(), job_id=None):
    """Jobs with what a list needs: one query, and one small read of each clip's facts."""
    where, params = [], []
    if states:
        where.append(f"j.state IN ({','.join('?' for _ in states)})")
        params += states
    if job_id is not None:
        where.append("j.id=?")
        params.append(job_id)
    with storage.connect() as db:
        rows = [dict(row) for row in db.execute(f"""
            SELECT j.*,c.filepath,c.filename,c.game,c.duration,c.thumbnail_path,
                json_extract(h.facts,'$.title','$.events','$.map_name','$.map_source') AS facts,
                EXISTS(SELECT 1 FROM clip_folders cf JOIN folders f ON f.id=cf.folder_id
                       WHERE cf.clip_id=c.id AND f.kind='favorites') AS favorite,
                r.started_at,r.finished_at,r.problem,
                (SELECT seconds FROM runs WHERE clip_id=c.id AND seconds IS NOT NULL ORDER BY id DESC LIMIT 1) AS seconds
            FROM jobs j JOIN clips c ON c.id=j.clip_id LEFT JOIN highlights h ON h.clip_id=c.id
            LEFT JOIN runs r ON r.id=(SELECT MAX(id) FROM runs WHERE clip_id=c.id)
            {'WHERE ' + ' AND '.join(where) if where else ''} ORDER BY j.created_at,j.id""", params)]
    storage.with_pictures(rows, "clip_id")
    for row in rows:
        title, moments = _headline(row["game"], row.pop("facts"))
        row.update(title=title, moment_count=moments, favorite=bool(row["favorite"]),
                   help=help_for(row["state"], row["error_code"], row["error_message"], row.pop("problem") or ""))
        if row["error_message"]:
            # The engine's own notes hold no speech, and a lost drive can hold thousands of clips.
            plain = row["error_code"] in {"source_missing", "interrupted"}
            private = () if plain else logbook.private_text(storage, row["clip_id"])
            row["error_message"] = logbook.redact(row["error_message"], row, private)
    return rows


def _speech(segments):
    spoken = Counter()
    for segment in segments or ():
        spoken[segment.get("track", 0)] += len(str(segment.get("text", "")).split())
    return sum(spoken.values()), sum(n > 0 for n in spoken.values())


def _tally(events):
    # A won round and a won match share a type. Their titles tell them apart.
    counts = Counter(str(event["title"]).lower() if (event.get("result") or event.get("level")) and event.get("title")
                     else str(event.get("kind") or event["type"]) for event in events)
    return ", ".join(count(n, kind) if " " not in kind else kind + (f" ×{n}" if n > 1 else "")
                     for kind, n in counts.items())


def _model_names(found):
    names = model_names()
    models = [{"role": role, "name": names.get(found[stage]["model_id"], found[stage]["model_id"])}
              for stage, role in (("vision", "Video"), ("transcript", "Speech"), ("embedding", "Search")) if stage in found]
    if "hud" in found:
        models.append({"role": "On-screen text", "name": "Tesseract"})
    return models


def job_activity(storage, log, job_id):
    """Everything the activity pane shows about one clip."""
    rows = job_rows(storage, job_id=job_id)
    if not rows:
        raise KeyError(f"unknown job {job_id}")
    job = rows[0]
    clip_id = job["clip_id"]
    with storage.connect() as db:
        # Whole payloads can be large. Read only the fields shown here.
        found = {row["stage"]: dict(row) for row in db.execute(f"""
            SELECT stage,model_id,created_at,json_extract(payload_json,'$.sample_count') AS frames,
                json_extract(payload_json,'$.audio_streams') AS streams,
                json_extract(payload_json,'$.duration') AS duration,
                json_extract(payload_json,'$.game') AS game,json_extract(payload_json,'$.source') AS source,
                CASE stage WHEN 'transcript' THEN json_extract(payload_json,'$.segments') END AS segments
            FROM artifacts WHERE clip_id=? AND stage IN ({','.join('?' for _ in ARTIFACTS)}) ORDER BY id""",
            (clip_id, *ARTIFACTS))}
        segment = db.execute("""SELECT created_at,json_extract(payload_json,'$.segment_index') AS part,
            json_extract(payload_json,'$.segment_count') AS parts FROM artifacts
            WHERE clip_id=? AND stage LIKE 'vision-segment-%' ORDER BY id DESC LIMIT 1""", (clip_id,)).fetchone()
        runs = [dict(row) for row in db.execute(
            "SELECT * FROM runs WHERE clip_id=? ORDER BY id DESC LIMIT ?", (clip_id, KEEP_RUNS))]
        row = db.execute("SELECT facts FROM highlights WHERE clip_id=?", (clip_id,)).fetchone()
        tags = db.execute("SELECT tags FROM clips WHERE id=?", (clip_id,)).fetchone()[0]
    facts = json.loads(row[0]) if row else {}
    events = [event for event in facts.get("events") or () if event.get("kind", event.get("type")) != "buy phase"]
    words, voices = _speech(json.loads(found.get("transcript", {}).get("segments") or "[]"))
    streams = found.get("probe", {}).get("streams")
    source = facts.get("game_source") or found.get("game-identification", {}).get("source") or ""
    identified = IDENTIFIED.get(source, source.capitalize())
    tags = list(dict.fromkeys(tag.strip() for tag in tags.split(",") if tag.strip()))

    notes = dict.fromkeys(LABELS, "")
    if "probe" in found:
        notes["probing"] = ", ".join(filter(None, [
            f"{found['probe']['duration'] or 0:.0f} s", streams is not None and count(streams, "audio track")]))
    notes["game"] = identified
    if "vision" in found and found["vision"]["frames"]:
        notes["vision"] = count(found["vision"]["frames"], "frame")
    if "transcript" in found:
        notes["audio"] = (f"{count(streams, 'audio track')}, " if streams else "") + count(words, "word")
    if facts:
        notes["hud"] = count(len(events), "moment") + (f", map {shown}" if (shown := _map(job["game"], facts)) else "")
    if tags:
        notes["synthesis"] = count(len(tags), "tag")

    latest = runs[0] if runs else None
    live = bool(latest and latest["outcome"] == "running")
    timed = json.loads(latest["stages"]) if latest else {}
    present = {ARTIFACTS[stage] for stage in found}
    complete = job["state"] == JobState.COMPLETE
    stages = []
    for key, label in STAGES:
        saved, note = timed.get(key), notes[key]
        if saved:
            state = saved["state"] if live or saved["state"] != "running" else "waiting"
        elif latest and latest["outcome"] != "complete":
            state = "waiting"
        elif complete:
            state = "skipped" if key == "hud" and "hud" not in present else "done"
        else:
            state = "done" if key in present else "waiting"
        if key == "audio" and streams == 0 and state in {"done", "reused"}:
            state, note = "skipped", "No audio tracks"
        elif key == "hud" and state == "skipped":
            note = "On-screen text was not read"
        elif state in {"running", "waiting", "failed"}:
            note = ""
            if key == "vision" and segment and segment["parts"] and latest and (
                    segment["created_at"].replace(" ", "T") >= latest["started_at"].rstrip("Z")):
                note = f"Part {segment['part']} of {segment['parts']}"
        stages.append({"key": key, "label": label, "state": state,
                       "seconds": (saved or {}).get("seconds") if state in {"done", "reused", "failed"} else None,
                       "note": note})

    game = job["game"] if job["game"] != "Unknown" else found.get("game-identification", {}).get("game") or "Unknown"
    mine = [event for event in events if event.get("scope") == "player"]
    values = [
        ("Game", game + (f" ({identified[0].lower() + identified[1:]})" if identified else "")
         if game != "Unknown" or identified else ""),
        ("Map", _map(job["game"], facts)), ("Mode", " · ".join(facts.get("modes") or ())),
        ("Moments", _tally(mine)), ("Match", _tally([event for event in events if event not in mine])),
        ("Speech", f"{count(words, 'word')} on {count(voices, 'track')}" if words
         else "None found" if "transcript" in found and streams else ""),
        ("Tags", ", ".join(tags)),
    ]
    return {
        "job": job, "stages": stages,
        "found": [{"label": label, "value": value} for label, value in values if value],
        "models": _model_names(found),
        "runs": [{key: run[key] for key in ("started_at", "seconds", "outcome")} for run in runs],
        "logs": log.entries(clip_id=clip_id, limit=30)["entries"],
    }
