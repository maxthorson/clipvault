"""Asks Python. See ../generate.py for the format.

"library" cases hold the rows of a whole library and questions about it. The libraries are
those that the Python tests build, taken at the moment they search or list, and one made of
the clips in ../cv-rules/golden. Rust fills a database with the same rows, so each case also
shows that it reads what Python wrote.

"script" cases change a new library step by step and compare every row at the end, so Python
can read what Rust wrote.
"""
from __future__ import annotations

import contextlib
import json
import os
import random
import re
import shutil
import sqlite3
import sys
import tempfile
import time
from pathlib import Path
from types import SimpleNamespace

from clipvault import activity, fake_mode, filters, logbook, organize, recorders, recording, speech
from clipvault import search as search_module
from clipvault.discovery import DiscoveryService
from clipvault.domain import EmbeddingBatch, JobState, ProviderIdentity, Transcript
from clipvault.media import MediaError
from clipvault.model_downloads import ModelDownloadError
from clipvault.search import SearchService
from clipvault.storage import Storage

HERE = Path(__file__).resolve().parent
TESTS = HERE.parents[2] / "tests"
TABLES = ("settings", "clips", "jobs", "artifacts", "clips_fts", "taxonomy_versions", "tag_assignments",
          "tag_proposals", "tag_proposal_support", "folders", "clip_folders", "highlights", "runs", "logs")
ERRORS = {kind.__name__: kind for kind in (
    MediaError, ModelDownloadError, MemoryError, PermissionError, RuntimeError, ValueError, ImportError, OSError)}


# Libraries

def rows_of(storage):
    """Every row of a library: {table: [columns, rows]}. A vector is {"hex": ...}."""
    found = {}
    with storage.connect() as db:
        for table in TABLES:
            cursor = db.execute(f"SELECT rowid AS rowid_,* FROM {table} ORDER BY rowid" if table == "clips_fts"
                                else f"SELECT * FROM {table} ORDER BY rowid")
            columns = [column[0].replace("rowid_", "rowid") for column in cursor.description]
            found[table] = [columns, [[{"hex": v.hex()} if isinstance(v, bytes) else v for v in row]
                                      for row in cursor.fetchall()]]
    return found


def steady(tables, folder):
    """The same rows on every computer and on every day."""
    for table, (columns, rows) in tables.items():
        for number, row in enumerate(rows, 1):
            for i, name in enumerate(columns):
                if row[i] and (name == "at" or name.endswith("_at")):
                    moment = f"2026-01-01 {number // 3600:02}:{number // 60 % 60:02}:{number % 60:02}"
                    row[i] = moment.replace(" ", "T") + "Z" if "T" in row[i] else moment
                elif name == "mtime":
                    row[i] = 1000.5 + number
                elif name == "seconds" and row[i] is not None:
                    row[i] = number * 1.25
                elif name == "stages":
                    row[i] = re.sub(r'"seconds": [\d.e-]+', f'"seconds": {number}.25', row[i])
                elif name == "batch":
                    row[i] = f"batch {number}"
                elif table == "logs" and name in {"message", "detail"}:
                    row[i] = re.sub(r"(?:\d[\d.]*|under 1) s\b", "1.5 s", row[i])
                    # Which stage was slow depends on the computer, and a traceback on Python.
                    row[i] = re.sub(r"( clip) · .*|\n*Traceback .*", r"\1", row[i], flags=re.S)
    return json.loads(json.dumps(tables).replace(str(folder), "/clips"))


def fill(folder, tables):
    storage = Storage(folder)
    db = sqlite3.connect(storage.db_path)
    db.execute("PRAGMA foreign_keys=OFF")
    db.execute("DELETE FROM folders")
    for table, (columns, rows) in tables.items():
        db.executemany(f"INSERT INTO {table}({','.join(columns)}) VALUES({','.join('?' * len(columns))})",
                       [[bytes.fromhex(v["hex"]) if isinstance(v, dict) else v for v in row] for row in rows])
    db.commit()
    db.close()
    return storage


class Embedder:
    def __init__(self, answer):
        self.answer = answer

    def embed(self, texts):
        if isinstance(self.answer, dict):
            raise ERRORS[self.answer["error"][0]](self.answer["error"][1])
        return EmbeddingBatch([self.answer], len(self.answer))


def brief(rows):
    return [[row["id"], row["search_score"], row["matched_by"], row["matched_speech"], row.get("match_start"),
             row.get("match_title")] for row in rows]


def found(storage, query, limit, vector):
    service = SearchService(storage, None if vector is None else Embedder(vector))
    return service.search(query, limit), service.warning


ASK = {
    "search": lambda db, *asked: list(found(db, *asked)),
    "brief search": lambda db, *asked: (lambda rows, warning: [brief(rows), warning])(*found(db, *asked)),
    "filtered": filters.filtered,
    "jobs": lambda db, states, job: activity.job_rows(db, states, job),
    "activity": lambda db, job: activity.job_activity(db, logbook.Logbook(db), job),
    "clips": lambda db, limit, offset, folder: db.list_clips(limit, offset, folder),
    "detail": lambda db, clip: db.get_clip_detail(clip),
    "job": lambda db, job: db.get_job(job),
    "folders": lambda db: db.list_folders(),
    "stats": lambda db: db.library_stats(),
    "facts": lambda db: [list(row) for row in db.indexed_facts()],
    "private": lambda db, clip: sorted(logbook.private_text(db, clip)),
}


def answer(ask):
    try:
        return ask()
    except Exception as error:
        return {"error": [type(error).__name__, str(error)]}


def ask_library(value):
    with tempfile.TemporaryDirectory() as folder:
        storage = fill(Path(folder), value["tables"])
        return [answer(lambda: ASK[kind](storage, *asked)) for kind, *asked in value["asks"]]


def reads(tables):
    """What the app reads from any library."""
    clips = [row[0] for row in tables["clips"][1]][:6]
    jobs = [row[0] for row in tables["jobs"][1]][:6]
    folders = [row[0] for row in tables["folders"][1]][:3]
    return [["folders"], ["stats"], ["facts"], ["clips", 50, 0, None], ["clips", 2, 1, None], ["jobs", [], None],
            ["jobs", ["queued", "failed_retryable", "failed_terminal"], None], ["activity", 9999], ["job", 9999],
            *(["clips", 50, 0, folder] for folder in folders), *(["job", job] for job in jobs[:2]),
            *(["activity", job] for job in jobs), *(["detail", clip] for clip in clips),
            *(["private", clip] for clip in clips[:2])]


# What the Python tests ask

def traced():
    import pytest
    libraries, plain = {}, []
    root = Path(tempfile.mkdtemp(prefix="clipvault-trace-"))
    names = {"folder": root}

    def note(storage, asked):
        if not re.search(r"today|yesterday", json.dumps(asked), re.I):
            tables = steady(rows_of(storage), names["folder"])
            asks = libraries.setdefault(json.dumps(tables), [])
            asked = json.loads(json.dumps(asked).replace(str(names["folder"]), "/clips"))
            if asked not in asks:
                asks.append(asked)

    def wrap(patch, module, name, record):
        real = getattr(module, name)

        def traced_call(*args, **kwargs):
            with contextlib.suppress(Exception):
                record(*args, **kwargs)
            return real(*args, **kwargs)
        patch.setattr(module, name, traced_call)

    def searched(service, query, limit=30):
        vector = None
        if service.embeddings is not None:
            try:
                vector = [float(x) for x in service.embeddings.embed([query]).vectors[0]]
            except Exception as error:
                vector = {"error": [type(error).__name__, str(error)]}
        note(service.storage, ["search", query, limit, vector])

    def simple(kind):
        def record(*args):
            if re.match(r"[\d.]+ s for a |.*Traceback", str(args[0]), re.S):
                return  # It holds the speed or the folders of this computer.
            value = json.dumps(args, default=str).replace(str(names["folder"]), "/clips")
            if value not in [known for _, known in plain]:
                plain.append((kind, value))
        return record

    class Plugin:
        def pytest_collection_modifyitems(self, items):
            # Their files and dates differ on every run.
            items[:] = [item for item in items if item.name not in {
                "test_dates_in_the_future_are_not_believed", "test_discord_id_holds_the_time",
                "test_scan_skips_copies_and_reports_steam_pieces"}
                        and not any("FFmpeg" in mark.kwargs.get("reason", "") for mark in item.iter_markers("skipif"))]

        @pytest.fixture(autouse=True)
        def trace(self, tmp_path):
            names["folder"] = tmp_path
            with pytest.MonkeyPatch.context() as patch:
                wrap(patch, SearchService, "search", searched)
                for module in (filters, search_module):
                    wrap(patch, module, "filtered", lambda db, query, limit: note(db, ["filtered", query, limit]))
                wrap(patch, activity, "job_rows", lambda db, states=(), job_id=None: note(
                    db, ["jobs", [str(getattr(state, "value", state)) for state in states], job_id]))
                wrap(patch, activity, "job_activity", lambda db, log, job: note(db, ["activity", job]))
                wrap(patch, logbook, "redact", lambda text, clip=None, private=(): simple("redact")(
                    str(text), {k: (clip or {}).get(k, "") for k in ("filename", "filepath")} if clip else None,
                    sorted(private)))
                wrap(patch, activity, "diagnose", lambda name, message, stage="", extra="": simple("diagnose")(
                    name, message, stage, extra))
                wrap(patch, recorders, "role", simple("role"))
                recorded = simple("recording")
                for module in list(sys.modules.values()):
                    if getattr(module, "recording_info", None) is recording.recording_info and module is not recording:
                        wrap(patch, module, "recording_info", recorded)
                yield

    files = ["search", "game_context", "games", "highlights", "activity", "context", "organize", "storage",
             "event_accuracy", "round_results", "logbook", "recorders"]
    with open(os.devnull, "w") as quiet, contextlib.redirect_stdout(quiet):
        pytest.main(["-q", "-p", "no:cacheprovider", f"--basetemp={root / 'tests'}", f"--rootdir={TESTS.parent}",
                     *(str(TESTS / f"test_{name}.py") for name in files)], plugins=[Plugin()])
    shutil.rmtree(root, ignore_errors=True)
    return [(json.loads(tables), asks) for tables, asks in libraries.items()], [
        (kind, json.loads(value)) for kind, value in plain]


SIMPLE = {
    "redact": lambda text, clip, private: logbook.redact(text, clip, set(private)),
    "diagnose": activity.diagnose,
    "help": lambda *row: activity.help_for(*row),
    "length": activity.length,
    "count": activity.count,
    "role": recorders.role,
    "recording": lambda path, data: recording.recording_info(Path(path), data),
}


def heard(transcript):
    return [transcript.text, transcript.segments]


def listen(tracks, names, duration, trouble):
    """What the tracks say, how much was noise, and the order they were heard in."""
    order = []

    def transcribe(index, language):
        order.append([index, language])
        return Transcript(tracks[index][0], language, tracks[index][1])
    found, noise = speech.listen(list(range(len(tracks))), names, transcribe, duration=duration,
                                 skip={int(track) for track, kind in trouble.items() if kind != "partial"})
    return [[heard(track) for track in found], noise, order]


SPEECH = {
    "has words": speech.has_words,
    "listen": listen,
    "usable": speech.usable,
    "transcript status": speech.status,
    "nearest folders": lambda path: recorders.nearest_folders(Path(path)),
}


def said(rng):
    """Made-up answers of the speech model, tidy and not."""
    lines = ["Push left now.", "Thank you.", " Thanks for watching! ", "you", "Bye", "...", "", " ", "\u266a", "né ça",
             "he is on the left", "left, now push", "Straße frei", "12", "THANK  YOU so much", "watch out behind you"]

    def track():
        at, segments = 0.0, []
        for _ in range(rng.choice((0, 0, 1, 2, 4))):
            at += rng.choice((0, .4, 1.25, 3))
            end = at + rng.choice((0, .5, 2.125))
            segment = {"start": at, "end": end, "text": rng.choice(lines)}
            if rng.random() < .5:
                segment |= {"no_speech_prob": rng.choice((.1, .6, .7, .95)), "avg_logprob": rng.choice((-.2, -.5, -.6, -1.2))}
            if rng.random() < .2:
                segment |= rng.choice(({"start": None}, {"end": None}, {"start": "1.5"}, {"end": "nan"}, {"start": -2},
                                       {"end": 0}, {"text": None}, {"start": "soon"}, {"end": True}))
            if rng.random() < .1:
                del segment[rng.choice(("start", "end", "text"))]
            segments.append(segment)
        text = " ".join(str(part.get("text", "")) for part in segments)
        return [rng.choice((text, text, text, "", "...", "Someone is here")), segments]

    layouts = [["Game", "Mic", "Chat"], [recorders.MIX, "Game", "Mic"], [recorders.MIX, "Mic", "Chat"], [recorders.MIX],
               [recorders.MIX, "Mic", "Desktop"], [], ["Game", recorders.MIX, "Chat"], ["Track 1", "Track 2"]]
    for _ in range(400):
        names = rng.choice(layouts)
        tracks = [track() for _ in range(rng.choice((len(names), 1, 3)))]
        trouble = {str(n): rng.choice(("silent", "unread", "partial")) for n in range(len(tracks)) if rng.random() < .15}
        yield "listen", [tracks, names, rng.choice((0.0, 30.0)), trouble]
    for text in lines + [None, "\u0301", "①", "…?"]:
        yield "has words", [text]
    for names in layouts:
        for text in ("", "...", "hello", None):
            for version in ("", speech.VERSION, "speech-v1:en"):
                yield "usable", [{"text": text, "segments": [], "tracks": 2, "language": "en"}, version, 2, names]
    whole = {"text": "hello", "segments": [], "tracks": 2, "language": "en"}
    for change in ({"tracks": 1}, {"unread": [1]}, {"unread": []}, {"language": "de"}):
        for version in ("", speech.VERSION):
            yield "usable", [whole | change, version, 2, ["Game", "Mic"]]
    yield "usable", [{"text": "hello", "tracks": 2}, "", 2, []]
    for change in ({}, {"text": "..."}, {"text": ""}, {"tracks": 0, "text": ""}, {"unread": [0]}, {"unread": [0], "text": ""}):
        for mark in ("x", "y"):
            for state in ("complete", "failed_retryable", "queued", ""):
                yield "transcript status", [{"input_fingerprint": mark, "payload": whole | change}, "x", state]
    yield "transcript status", [None, "x", "failed_terminal"]
    for path in ("/Volumes/My Clips/Medal/Clips/Example Game/a.mp4", "/a.mp4", "/Volumes/a.mp4", "/clips/one/b.mp4"):
        yield "nearest folders", [path]


def settled(kind, value):
    """The answer if it is the same in every time zone and for every user."""
    if str(Path.home()) in json.dumps(value):
        return None
    answers, before = [], {key: os.environ.get(key) for key in ("TZ", "HOME")}
    for zone, home in (("UTC", "/Users/one"), ("Asia/Tokyo", "/home/two")):
        os.environ.update(TZ=zone, HOME=home)
        time.tzset()
        answers.append(json.dumps(SIMPLE[kind](*value)))
    for key, known in before.items():
        os.environ.pop(key, None) if known is None else os.environ.update({key: known})
    time.tzset()
    return json.loads(answers[0]) if answers[0] == answers[1] else None


# A library of many clips

def made_library(rng):
    clips = [json.loads(line) for line in open(HERE.parent / "cv-rules/golden/made clips.jsonl", encoding="utf-8")]
    clips = [case for case in clips if case["kind"] == "clip"]
    clips.sort(key=lambda case: len(json.dumps(case["output"]["metadata"])))
    clips = rng.sample(clips[:len(clips) * 3 // 4], 60)
    speech = ["nice shot everyone", "the end of the round was funny", "my car is drifting", "push the site now",
              "did you see that ace", "where is the boss", "I am scared of this place", "one more race please"]
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder).resolve()
        storage = Storage(folder / "data")
        for number, case in enumerate(clips, 1):
            path = folder / f"{number:02} {case['input']['filename']}"
            path.write_bytes(b"clip")
            clip, job, _ = storage.discover_clip(path, f"print-{number}")
            metadata = case["output"]["metadata"]
            facts = metadata["highlights"]
            facts["recorded_at"] = f"2026-0{rng.randint(1, 9)}-{rng.randint(10, 28)}T{rng.randint(10, 23)}:30:15"
            facts["media"] = {
                "file": {"extension": rng.choice(("mp4", "mkv", "mov"))},
                "video": {"codec_name": rng.choice(("hevc", "h264", "av1")), "height": rng.choice((720, 1080, 1440.0)),
                          "fps": rng.choice((59.94, 60, 30.0, 23.976))},
                "capture": {"hdr_enabled": rng.random() < .3, "is_autoclipped": rng.random() < .3},
                "audio": [{"name": f"Track {n}", "codec_name": rng.choice(("aac", "opus"))} for n in range(rng.randint(0, 3))]}
            said = rng.sample(speech, 2)
            metadata["transcript"] = ". ".join(said)
            storage.put_artifact(clip, "transcript", "x", ProviderIdentity("fake", "whisper"), {"segments": [
                {"start": i * 2.5, "end": i * 2.5 + 2, "text": text, "track": i, "channel": ("Game", "Mic", "Chat")[
                    (number + i) % 3]} for i, text in enumerate(said)]})
            vector = [round(rng.uniform(-1, 1), 3) for _ in range(6)]
            storage.put_artifact(clip, "embedding", "x", ProviderIdentity("fake", "bge-small"), {}, vector=vector)
            storage.complete_clip(clip, metadata, vector)
            storage.transition_job(job, JobState.COMPLETE if number % 15 else JobState.FAILED_RETRYABLE)
        return steady(rows_of(storage), folder)


def queries(rng, tables, total):
    columns, rows = tables["clips"]
    clips = [dict(zip(columns, row)) for row in rows]
    facts = [json.loads(row[1]) for row in tables["highlights"][1]]
    maps = sorted({row.get("map_name") for row in facts} - {None, ""})
    places = sorted({area["name"] for row in facts for area in row.get("areas") or ()}
                    | {name for row in facts for name in (*row.get("modes", ()), *row.get("activities", ()))
                       if isinstance(name, str)})
    kinds = [term for kind, others in filters.ALIASES.items() for term in (kind, *others)]
    kinds += sorted(filters.BANNERS)
    words = sorted({word for clip in clips for word in f"{clip['transcript']} {clip['tags']} {clip['summary']}".split()})
    dates = [row["recorded_at"] for row in facts]
    parts = [
        (6, lambda: rng.choice(clips)["game"]), (6, lambda: rng.choice(kinds)), (3, lambda: rng.choice(maps or [""])),
        (3, lambda: rng.choice(places or [""])), (3, lambda: rng.choice(words)),
        (2, lambda: rng.choice(("clips of", "my", "in", "on the", "round", "match", "map", "possible", "racing", "raced",
                                "races", "the end", "dimension", "i", "best", "ending"))),
        (1, lambda: rng.choice(dates)[:10]), (1, lambda: rng.choice(dates)[11:16]),
        (1, lambda: rng.choice(("sep 12", "March 3rd", "may 14, 2026", "2026/9/12", "4:30 pm", "10:30 am", "1-2",
                                "2 - 3", "2 kills", "3 frags", "0:32 target"))),
        (1, lambda: rng.choice(("1080p", "60 fps", "hdr", "h265", "HEVC", "mkv", "2 audio tracks", "autoclipped", "aac"))),
        (1, lambda: f"{rng.choice(('chat', 'mic', 'voice', 'game'))}:{rng.choice(words)}"),
        (1, lambda: f'mic: "{" ".join(rng.choice(clips)["transcript"].split()[:2])}"'),
    ]
    weights = [weight for weight, _ in parts]
    titles = [row.get("title", "") for row in facts]
    for _ in range(total):
        kind = rng.random()
        if kind < .05:
            query = rng.choice(titles)
        elif kind < .15:
            said = rng.choice(clips)["transcript"].split()
            start = rng.randrange(len(said))
            query = " ".join(said[start:start + rng.randint(1, 4)])
            query = rng.choice(('"{}"', "“{}”", "{}")).format(query)
        else:
            query = " ".join(make() for _, make in rng.choices(parts, weights, k=rng.choice((1, 1, 2, 2, 3, 4))))
        query = rng.choice((query, query, query, query.upper(), query.title(), f"  {query}! "))
        vector = rng.choice((None, [round(rng.uniform(-1, 1), 3) for _ in range(6)], {"error": ["RuntimeError", "off"]}))
        yield ["brief search", query, rng.choice((1, 5, 30, 200)), vector]


# Changes

logbook.traceback = SimpleNamespace(format_exception=lambda error: [])  # Rust has no such lines to add.


def failure(name, message, extra):
    error = ERRORS[name](message)
    if extra:
        error.__cause__ = Exception()
        error.__cause__.stderr = extra
    return error


def shown(folder):
    return [folder[key] for key in ("id", "name", "icon", "color")]


def provider(model):
    """"real:x" is a real model. All others are the test models."""
    return ("real", model[5:]) if model.startswith("real:") else ("fake", model)


class Script:
    def __init__(self, folder):
        self.folder = folder
        self.open()

    def open(self):
        self.db = Storage(self.folder / "data")
        self.log = logbook.Logbook(self.db)

    def path(self, name):
        return self.folder / name

    def write(self, name, size):
        self.path(name).parent.mkdir(exist_ok=True)
        self.path(name).write_bytes(b"x" * size)

    def discover(self, name, mark, again):
        return list(self.db.discover_clip(self.path(name), mark, requeue_unavailable=again))

    def artifact(self, clip, stage, mark, model, payload, prompt, vector):
        self.db.put_artifact(clip, stage, mark, ProviderIdentity(*provider(model)), payload, prompt_version=prompt,
                             vector=vector)

    def job(self, job, state, code, message, again):
        self.db.transition_job(job, JobState(state), error_code=code, increment_attempt=again,
                               error_message=message.replace("{folder}", str(self.folder)))

    def run(self, job, steps, calls):
        now, made = [0.0], [0]

        def clock():
            now[0] += steps[made[0] % len(steps)]
            made[0] += 1
            return now[0]
        run = activity.Run(self.db, self.db.list_jobs(job_id=job)[0], self.log, clock)
        with self.log.batch(f"batch {job}"):
            for name, *values in calls:
                if name in {"failed", "hud_failed"}:
                    values = [failure(values[0], values[1].replace("{folder}", str(self.folder)), values[2])]
                if name == "sound":
                    values[1] = {int(track): kind for track, kind in values[1].items()}
                getattr(run, name)(*values)

    def scan(self, name):
        return sorted(DiscoveryService(self.db).scan(self.path(name), assume_stable=True))  # Python has no order here

    def finish(self):
        """Gives every moment a fixed value, and answers what the app would read next."""
        with self.db.connect() as db:
            for table, column, form in MOMENTS:
                db.execute(f"UPDATE {table} SET {column}=strftime('{form}','2026-01-01','+'||rowid||' seconds') "
                           f"WHERE {column} IS NOT NULL")
            db.execute("UPDATE clips SET mtime=0")
            db.execute("UPDATE logs SET batch=''")
        tables = rows_of(self.db)
        return [tables, [answer(lambda: ASK[kind](self.db, *asked)) for kind, *asked in reads(tables)]]

    CALLS = {
        "open": open, "write": write, "discover": discover, "artifact": artifact, "job": job, "run": run,
        "remove": lambda self, name: self.path(name).unlink(),
        "complete": lambda self, clip, metadata: self.db.complete_clip(clip, metadata, []),
        "tags": lambda self, clip, tags: self.db.update_clip_tags(clip, tags),
        "create": lambda self, values: shown(self.db.create_folder(**values)),
        "change": lambda self, folder, values: shown(self.db.update_folder(folder, **values)),
        "delete": lambda self, folder: self.db.delete_folder(folder),
        "file": lambda self, clip, folder: self.db.assign_clip_to_folder(clip, folder),
        "unfile": lambda self, clip, folder: self.db.remove_clip_from_folder(clip, folder),
        "favorite": lambda self, clip, on: self.db.set_favorite(clip, on),
        "setting": lambda self, key, value: self.db.set_setting(key, value),
        "generate": lambda self: organize.generate(self.db),
        "scan": scan,
        "repair": lambda self: fake_mode.repair(self.db, self.log),
        "refusal": lambda self: fake_mode.refusal(self.db),
        "unidentified": lambda self, version: self.db.unidentified_jobs(version),
    }


MOMENTS = [(table, column, form) for form, columns in (
    ("%Y-%m-%d %H:%M:%S", {"clips": ("created_at", "updated_at"), "jobs": ("created_at", "updated_at"),
                           "artifacts": ("created_at",), "folders": ("created_at", "updated_at"),
                           "clip_folders": ("created_at",)}),
    ("%Y-%m-%dT%H:%M:%SZ", {"runs": ("started_at", "finished_at"), "logs": ("at",)}),
) for table, names in columns.items() for column in names]


def ask_script(steps):
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder).resolve()
        script = Script(folder)
        results = [answer(lambda: Script.CALLS[name](script, *values)) for name, *values in steps]
        return json.loads(json.dumps([results, *script.finish()]).replace(str(folder), "/clips"))


STAGES = ["probing", "game", "vision", "audio", "synthesis", "hud", "synthesis", "embedding"]
FAULTS = [
    ["MediaError", "ffprobe failed for '{folder}/Clips/one two.mp4'", "moov atom not found\nInvalid data @ 0x55aa"],
    ["MediaError", "audio track 2 is broken", ""], ["MemoryError", "", ""],
    ["RuntimeError", "[metal::malloc] Attempting to allocate 9000 bytes", ""],
    ["RuntimeError", "Command '['ffmpeg', '-i']' timed out after 30 seconds", ""],
    ["OSError", "[Errno 28] No space left on device: '{folder}/Clips/x.jpg'", ""],
    ["PermissionError", "[Errno 1] Operation not permitted: '{folder}/Clips/one two.mp4'", ""],
    ["ModelDownloadError", "Whisper is not downloaded", ""], ["ImportError", "No module named 'mlx'", ""],
    ["ValueError", "the model said 'we won the last round' and stopped", ""],
    ["OSError", "[Errno 2] No such file or directory: '/usr/local/bin/ffmpeg'", ""],
]


def script(rng):
    games = ["Valorant", "Valorant", "Fortnite", "Forza Horizon 6", "Unknown", "Example Game"]
    names = [f"Clips/{n}.mp4" for n in ("one two", "Valorant__2026-01-04__10-20-30", "Ünï", "4", "5", "6")]
    steps, clips = [], rng.randint(2, 6)
    for n, name in enumerate(names[:clips], 1):
        steps += [["write", name, n * 10], ["discover", name, f"print {n}", False]]
    clip = lambda: rng.randint(1, clips + (rng.random() < .1))
    folder = lambda: rng.randint(1, 6)
    colors, icons = ["amber", "blue", "", "nothing", "red"], ["star", "folder", "bolt", "nothing", ""]
    folder_values = lambda: {key: rng.choice(values) for key, values in (
        ("name", ["Best", "best", " Funny  ones ", "", "Kills", "Favorites", "Straße", "x" * 90]), ("icon", icons),
        ("color", colors)) if key == "name" or rng.random() < .4}

    def metadata():
        game, start, events = rng.choice(games), 0, []
        for _ in range(rng.randint(0, 6)):
            start += rng.choice((1, 2.5, 10))
            kind = rng.choice(("kill", "ace", "victory", "death", "buy phase", "clutch", "first place"))
            event = {"type": kind, "start": start, "end": start + 2, "source": "HUD", "title": kind.title(),
                     "scope": rng.choice(("player", "match"))}
            if kind == "victory":
                event["level"] = rng.choice(("round", "match"))
            events.append(event)
        return {"game": game, "duration": rng.choice((12.5, 30, 0)), "summary": f"A clip of {game}",
                "tags": rng.choice(("", "fps, clutch", "racing, fps, racing")), "transcript": rng.choice(("", "we won it")),
                "onscreen_text": rng.choice(("", "ACE")), "thumbnail_path": "", "highlights": {
                    "title": f"{game} clip on Lotus", "events": events, "map_name": rng.choice(("", "Lotus", "Nowhere")),
                    "map_source": rng.choice(("HUD", "recorder")), "modes": rng.choice(([], ["Ranked"])),
                    "recorded_at": "2026-01-04T10:20:30", "activities": rng.choice(([], ["Racing"])),
                    "game_source": rng.choice(("recorder", "conflict", "layout", "something else"))}}

    def pass_over(number):
        calls, faulty = [], rng.random() < .4
        end = rng.randrange(len(STAGES)) if faulty else len(STAGES)
        for stage in STAGES[:end + 1]:
            calls.append(["enter", stage])
            calls += [["work"]] * (rng.random() < .7)
            if stage == "hud":
                calls += rng.choice(([], [], [["skip"]], [["hud_failed", *rng.choice(FAULTS)]]))
        if not faulty:
            calls.append(["complete", metadata()])
        elif rng.random() < .8:
            calls.append(rng.choice((["cancelled"], ["missing"], *(["failed", *fault] for fault in FAULTS))))
        return ["run", number, [rng.choice((.01, .5, 1.25, 7.3, 70.0, 400.0)) for _ in range(rng.randint(1, 4))],
                calls + [["close"]] * (rng.random() < .9)]

    def some():
        n = clip()
        return rng.choice([
            lambda: ["complete", n, metadata()], lambda: ["complete", n, metadata()], lambda: pass_over(min(n, clips)),
            lambda: pass_over(min(n, clips)), lambda: pass_over(min(n, clips)),
            lambda: ["job", n, rng.choice([state.value for state in JobState]), *rng.choice((
                ["", ""], *([fault[0], fault[1]] for fault in FAULTS), ["interrupted", "The app was closed."],
                ["source_missing", "'{folder}/Clips/one two.mp4' is gone"])), rng.random() < .5],
            lambda: ["job", n, "complete", "", "", False], lambda: ["job", n, "complete", "", "", False],
            lambda: ["artifact", n, *rng.choice((
                ["transcript", "x", "mlx-community/whisper-large-v3-turbo", {"text": "we won the last round", "segments": [
                    {"start": 0.0, "end": 2.0, "text": "we won the last round", "track": rng.randint(0, 1)},
                    {"start": 2.0, "end": 3, "text": rng.choice(("", "né")), "track": 1}]}, "", None],
                ["probe", "x", "ffprobe", {"duration": rng.choice((12.5, 1, None)), "audio_streams": rng.randint(0, 2)}, "", None],
                ["vision", "x", rng.choice(("other", "mlx-community/Qwen2.5-VL-7B-Instruct-4bit")),
                 {"sample_count": rng.randint(0, 1200), "scene": "a room"}, "v1", None],
                ["vision-segment-0", "x", "other", {"segment_index": 1, "segment_count": rng.choice((4, 0))}, "", None],
                ["game-identification", "x", "rules", {"game": "Fortnite", "source": "vision"}, "", None],
                ["hud", "x", "tesseract", {"raw": ["ÄCE!"]}, "", None],
                ["embedding", "x", "bge-small", {}, "", [rng.uniform(-1, 1) for _ in range(3)]]))],
            lambda: ["tags", n, rng.choice(([], ["fps", " a,b ", "fps"], ["New Tag"]))],
            lambda: ["create", folder_values()], lambda: ["create", folder_values()],
            lambda: ["change", folder(), folder_values()], lambda: ["delete", folder()],
            lambda: ["file", n, folder()], lambda: ["file", n, folder()], lambda: ["unfile", n, folder()],
            lambda: ["favorite", n, rng.random() < .7], lambda: ["generate"], lambda: ["generate"],
            lambda: ["setting", rng.choice(("volume", "size")), rng.choice((1, 1.0, "é", {"b": 1, "a": [None, True]}))],
            lambda: ["remove", names[min(n, clips) - 1]], lambda: ["open"],
            lambda: ["discover", names[min(n, clips) - 1], f"print {rng.randint(1, 7)}", rng.random() < .5],
        ])()
    return steps + [some() for _ in range(rng.randint(8, 30))]


def repairs(rng):
    """A library that the test models, the real ones or both have been in."""
    names = [f"Clips/{n}.mp4" for n in ("one", "two", "three", "four")]
    steps = [["refusal"], ["setting", "testModels", rng.random() < .5], ["refusal"]]
    for n, name in enumerate(names, 1):
        steps += [["write", name, n * 10], ["discover", name, f"print {n}", False]]
    steps.append(["refusal"])
    for n in range(1, len(names) + 1):
        kinds = rng.choice((["real:m"], ["m"], ["real:m", "m"], ["m", "real:m"]))
        for model in kinds:
            text = rng.choice(("", "hello there", "..."))
            steps += [
                ["artifact", n, "probe", "x", "real:ffprobe", {"duration": 12.5, "recording": {
                    "tracks": rng.choice((["Game", "Mic"], [recorders.MIX, "Game", "Mic"], [recorders.MIX]))}}, "", None],
                ["artifact", n, "transcript", "x", model, {"text": text, "segments": [], "tracks": 2},
                 rng.choice(("", speech.VERSION)), None],
                ["artifact", n, "game-identification", "x", model, {"game": "Unknown"},
                 rng.choice(("game-id-v3:a", "game-id-v4:a", "game-id-v40:a")), None],
                ["artifact", n, "taxonomy", "x", "real:taxonomy", {}, "", None],
                ["artifact", n, "synthesis", "x", "real:pipeline", {}, f"v7|{provider(model)[0]}|{model}", None]]
        if rng.random() < .3:
            steps = [step for step in steps if step[:3] != ["artifact", n, "game-identification"]]
        steps += [["complete", n, {
            "game": rng.choice(("Unknown", "Valorant")), "duration": 12.5, "summary": "A clip", "tags": "fps",
            "transcript": "words", "onscreen_text": "ACE", "thumbnail_path": "", "highlights": {"title": f"Clip {n}"}}],
            ["job", n, rng.choice(("complete", "complete", "failed_retryable", "unavailable")), "", "", False]]
        if rng.random() < .3:
            steps.append(["run", n, [1.25], [["enter", "audio"], ["work"], ["sound", rng.randint(0, 3), {
                str(track): kind for track, kind in enumerate(("silent", "partial", "unread")) if rng.random() < .6}],
                ["close"]]])
    if rng.random() < .4:
        steps.append(["remove", rng.choice(names)])
    steps += [["write", rng.choice(names), rng.choice((60, 77))]] * (rng.random() < .5)
    return steps + [["refusal"], ["unidentified", "game-id-v4"], ["repair"], ["unidentified", "game-id-v4"], ["refusal"],
                    ["write", "Clips/five.mp4", 50], ["scan", "Clips"], ["scan", "Clips"], ["repair"], ["generate"]]


def public():
    rng = random.Random(7)
    libraries, plain = traced()
    for tables, asks in libraries:
        value = {"tables": tables, "asks": asks + reads(tables)}
        yield "tests", "library", value, ask_library(value)
    plain += [("redact", [message.replace("{folder}", "/Volumes/My Clips"), clip, private]) for _, message, extra in FAULTS
              for clip in (None, {"filename": "one two.mp4", "filepath": "/Volumes/My Clips/Clips/one two.mp4"})
              for private in ([], ["we won the last round", "né"])]
    plain += [("diagnose", [name, message, stage, extra]) for name, message, extra in FAULTS
              for stage in ("", "game", "vision", "audio", "embedding", "hud")]
    plain += [("help", [state.value, name, message, known]) for state in JobState for name, message, known in (
        ("", "", ""), ("interrupted", "", "disk_full"), ("MediaError", "no", "disk_full"), ("MemoryError", "", ""))]
    plain += [("length", [seconds]) for seconds in (0, .99, 1, 2.5, 3.5, 59.4, 59.5, 60, 90, 119.96, 3600, 5000.0)]
    plain += [("count", [n, noun]) for n in (0, 1, 2, 1200, 1234567) for noun in ("clip", "victory", "clutch")]
    left = 0
    for kind, value in plain:
        found = settled(kind, value)
        if found is None and kind != "help":
            left += 1
            continue
        yield "words", kind, value, found
    print(f"  {len(libraries)} libraries from the tests. {left} cases depend on the computer and are left out")
    tables = made_library(rng)
    value = {"tables": tables, "asks": list(queries(rng, tables, 1500))}
    yield "made searches", "library", value, ask_library(value)
    for _ in range(80):
        steps = script(rng)
        yield "scripts", "script", steps, ask_script(steps)
    rng = random.Random(11)
    for _ in range(25):
        steps = repairs(rng)
        yield "repairs", "script", steps, ask_script(steps)
    for kind, value in said(rng):
        yield "speech", kind, value, SPEECH[kind](*json.loads(json.dumps(value)))
