"""Runs the Python and the Rust engine as programs and compares everything they say and store.

    python windows/parity/cv-engine/session.py <clipvault-engine>

Both use the fake models, a new library and the same clips, which FFmpeg makes from its test
pictures. FFmpeg 8 or newer and Tesseract must be on PATH. Times and run lengths are left out.
"""
from __future__ import annotations

import json
import os
import queue
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[3] / "src"
TABLES = ("settings", "clips", "jobs", "artifacts", "clips_fts", "taxonomy_versions", "tag_assignments",
          "tag_proposals", "folders", "clip_folders", "highlights", "runs", "logs")
DATE = re.compile(r"\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(\.\d+)?(\+00:00|Z)?")
# Named here because they differ on purpose or tell the time.
SKIPPED = {"seconds", "began", "ended", "worked", "batch", "started_at", "timings_json", "elapsed", "duration_seconds"}


def make(ffmpeg_words, path):
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *ffmpeg_words, str(path)], check=True)


def make_clips(folder):
    folder.mkdir()
    picture = ["-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration={}"]
    tone = ["-f", "lavfi", "-i", "sine=frequency={}:duration={}"]

    def clip(name, seconds, tracks, *words):
        inputs = [word.format(seconds) for word in picture]
        for track in range(tracks):
            inputs += [word.format(300 + 200 * track, seconds) for word in tone]
        maps = ["-map", "0:v"] + [word for track in range(tracks) for word in ("-map", f"{track + 1}:a")]
        make([*inputs, *maps, "-pix_fmt", "yuv420p", *words], folder / name)
    with ThreadPoolExecutor(3) as pool:
        for work in [
            pool.submit(clip, "Valorant 2026.01.02 - 20.15.30.mp4", 7, 2, "-c:v", "libx264", "-c:a", "aac"),
            pool.submit(clip, "Holiday é.mkv", 4, 1, "-c:v", "libx264", "-c:a", "aac"),
            pool.submit(clip, "silent.mp4", 2, 0, "-c:v", "libx264"),
            pool.submit(clip, "hevc.mp4", 3, 1, "-c:v", "libx265", "-tag:v", "hev1", "-c:a", "aac", "-x265-params", "log-level=error"),
        ]:
            work.result()
    make_hard_clips(folder)
    # A new MKV counts as still being recorded.
    shutil.copy(folder / "Holiday é.mkv", folder / "recording.mkv")
    (folder / "broken.mp4").write_bytes(b"not a video" * 1000)
    for number, path in enumerate(sorted(folder.iterdir())):
        if path.is_file() and path.name != "recording.mkv":
            os.utime(path, (1_780_000_000 + number,) * 2)
    (folder / "notes.txt").write_text("not a clip")


def make_hard_clips(folder):
    """Clips whose game only a folder or the picture tells, and clips with damaged, silent or late sound."""
    from PIL import Image, ImageDraw, ImageFont
    loop = ["-loop", "1", "-framerate", "10", "-t", "6", "-i"]
    for name, lines in [("menu", ["STARDEW VALLEY", "New Game", "Load Game"]), ("plain", ["Options", "Volume 80"])]:
        picture = Image.new("RGB", (1280, 720), (24, 40, 60))
        for number, line in enumerate(lines):
            font = ImageFont.load_default(90 if number == 0 else 44)
            ImageDraw.Draw(picture).text((120, 140 + 160 * number), line, (240, 240, 240), font)
        picture.save(folder.parent / f"{name}.png")
        make([*loop, str(folder.parent / f"{name}.png"), "-c:v", "libx264", "-pix_fmt", "yuv420p"], folder / f"{name}.mp4")
        (folder.parent / f"{name}.png").unlink()
    (folder / "Hollow Knight").mkdir()
    shutil.copy(folder / "plain.mp4", folder / "Hollow Knight" / "clip 7.mp4")
    picture = ["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=6"]
    tone, quiet = "sine=frequency=440:duration=6", "anullsrc=channel_layout=mono:sample_rate=48000"
    sound = [*picture, "-f", "lavfi", "-i", quiet, "-itsoffset", "2", "-f", "lavfi", "-i", tone,
             "-map", "0:v", "-map", "1:a", "-map", "2:a", "-t", "6", "-c:v", "libx264", "-c:a", "aac"]
    make(sound, folder / "late.mkv")
    # No decoder knows the second track's format.
    make([*picture, "-f", "lavfi", "-i", tone, "-map", "0:v", "-map", "1:a", "-map", "1:a", "-c:v", "libx264",
          "-c:a", "aac"], folder / "damaged.mkv")
    first, second, rest = (folder / "damaged.mkv").read_bytes().split(b"A_AAC")
    (folder / "damaged.mkv").write_bytes(first + b"A_AAC" + second + b"A_XYZ" + rest)


class Engine:
    def __init__(self, command, data):
        env = {**os.environ, "CLIPVAULT_DATA_DIR": str(data), "CLIPVAULT_FAKE_PROVIDERS": "1", "PYTHONPATH": str(SOURCE)}
        self.data, self.next, self.events, self.lines = data, 0, [], queue.Queue()
        self.process = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
                                        encoding="utf-8")
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            self.lines.put(json.loads(line))

    def send(self, line):
        """The answer to one line, and the events that came before it."""
        self.process.stdin.write(line + "\n")
        self.process.stdin.flush()
        while True:
            said = self.lines.get(timeout=60)
            if "event" not in said:
                return said
            self.events.append(said)

    def ask(self, method, params=None):
        self.next += 1
        return self.send(json.dumps({"protocolVersion": 1, "id": self.next, "method": method, "params": params or {}}))

    def until(self, event, state):
        while True:
            said = self.lines.get(timeout=60)
            self.events.append(said)
            if said.get("event") == event and said["payload"].get("state") == state:
                return

    def next_event(self, event):
        while True:
            said = self.lines.get(timeout=60)
            self.events.append(said)
            if said.get("event") == event:
                return said


def session(command, work, clips):
    """Every question, its answer, the events and the rows left behind."""
    work.mkdir()
    out = work / "out"
    out.mkdir()
    said = []
    engine = Engine(command, work / "data")

    def ask(method, params=None):
        said.append([method, params, engine.ask(method, params)])
        return said[-1][2]

    # The words for a list of parameters differ from method to method in Python. The app never sends one.
    for line in ["nonsense", "[1]", "", '{"id": 5}', '{"id": "x", "method": "nothing"}', '{"id": 1, "method": "getClip"}',
                 '{"id": 2, "method": "getClip", "params": {"clipId": "a"}}', '{"id": 3, "method": "listClips", "params": [1]}']:
        said.append(["line", line, engine.send(line)])
    ask("handshake")
    ask("handshake", {"protocolVersion": 2})
    for method in ("getSettings", "getModelRuntimeStatus", "getLibraryStats", "listFolders", "listClips", "listJobs",
                   "scanLibrary", "processQueueNow", "cancelBatch", "unloadModels", "loadModels"):
        ask(method)
    ask("scanLibrary", {"folder": str(clips / "missing")})
    ask("scanFiles", {"paths": [str(clips / "notes.txt")]})
    ask("scanFiles", {"paths": "x"})
    ask("updateSettings", {"clipsFolder": str(clips), "é": [1, 2.0, None]})
    for path in sorted(clips.iterdir()):  # One by one, because a folder has no order.
        if path.is_file() and path.suffix != ".txt" and path.name != "recording.mkv":
            ask("scanFiles", {"paths": [str(path)], "assumeStable": True})
    ask("scanFiles", {"paths": [str(clips / "Hollow Knight" / "clip 7.mp4")], "assumeStable": True})
    ask("scanLibrary", {"assumeStable": True})
    ask("listJobs", {"states": ["queued"]})
    ask("listJobs", {"states": ["unheard-of"]})
    ask("pauseIndexing")
    ask("startInitialIndexAsync")
    ask("resumeIndexing")
    ask("setGameActivity", {"active": True})
    ask("processQueueNow")
    ask("setGameActivity", {"active": False})
    ask("startInitialIndexAsync")
    engine.until("batchChanged", "finished")
    jobs = ask("listJobs")["result"]
    count = len(jobs)
    for number in range(1, count + 2):
        ask("getClip", {"clipId": number})
        ask("getJobActivity", {"jobId": number})
    for number in range(1, count + 2):
        ask("getPlayback", {"clipId": number})
    ask("processJobs", {"jobIds": []})
    ask("processJobs", {"jobIds": [1.5]})
    ask("processJobs", {"jobIds": [99]})
    # Clips are listed by the second they changed in, so the rest starts with a new one.
    time.sleep(1.05 - time.time() % 1)
    ask("processJobs", {"jobIds": [1, 2, 1]})
    ask("processQueueNow")
    ask("retryJob", {"jobId": 1})
    ask("processQueueNow", {"background": True})
    for text in ("valorant", "\"sampled frames\"", "transcript audio", "", "clips from january", "holiday é", "zzz"):
        ask("searchWithStatus", {"query": text})
        ask("search", {"query": text, "limit": 2})
    ask("createFolder", {"name": " Best "})
    ask("createFolder", {"name": "best"})
    ask("createFolder", {})
    ask("updateFolder", {"folderId": 2, "name": "Better", "icon": "star"})
    ask("renameFolder", {"folderId": 2, "name": "Other"})
    ask("generateFolders")
    ask("assignClipToFolder", {"clipId": 1, "folderId": 2})
    ask("assignClipToFolder", {"clipId": 1, "folderId": 77})
    ask("setFavorite", {"clipId": 1})
    ask("setFavorite", {"clipId": 2, "favorite": False})
    ask("listFolders")
    ask("listClips", {"folderId": 2})
    ask("listClips", {"limit": 2, "offset": 1})
    ask("removeClipFromFolder", {"clipId": 1, "folderId": 2})
    ask("removeAutoFolders", {"folderIds": [3, "4", True]})
    ask("deleteFolder", {"folderId": 1})
    ask("deleteFolder", {"folderId": 2})
    name = next(job["clip_id"] for job in jobs if job["filename"].endswith(".mkv"))
    ask("listClips")
    ask("exportClip", {"clipId": name, "destination": str(out / "copy.mp4")})
    ask("exportClip", {"clipId": name, "destination": str(out / "none" / "copy.mkv")})
    ask("exportClip", {"clipId": name, "destination": str(out / "copy.mkv")})
    ask("exportClip", {"clipId": name, "destination": str(out / "copy.mkv")})
    ask("exportClip", {"clipId": name, "destination": str(out / "copy.MKV"), "overwrite": True})
    (clips / "silent.mp4").rename(work / "away.mp4")
    ask("retryJob", {"jobId": next(job["id"] for job in jobs if job["filename"] == "silent.mp4")})
    ask("processQueueNow")
    (work / "away.mp4").rename(clips / "silent.mp4")
    ask("getLibraryStats")
    ask("listLogs", {"limit": 200})
    ask("listLogs", {"level": "warning", "source": "library", "clipId": 1})
    ask("shutdown")
    engine.process.stdin.close()
    said.append(["exit", None, engine.process.wait(timeout=30)])
    events = engine.events + second_start(command, work, clips, said)
    rows = {}
    with sqlite3.connect(work / "data" / "clipvault.sqlite3") as db:
        db.row_factory = sqlite3.Row
        for table in TABLES:
            rows[table] = [dict(row) for row in db.execute(f"SELECT * FROM {table} ORDER BY rowid")]
    # Python makes the empty model folder at once, Rust with the first download.
    # Only Rust locks its library.
    files = sorted(name for name in (path.relative_to(work).as_posix() for path in work.rglob("*"))
                   if "sqlite3" not in name and name not in ("data/models", "data/models/huggingface", "data/engine.lock"))
    return {"said": said, "events": events, "rows": rows, "files": files}


def second_start(command, work, clips, said):
    """A new version of the app opens the library: other rules, and pictures that are lost or black."""
    from PIL import Image
    pictures = work / "data" / "thumbnails"
    with sqlite3.connect(work / "data" / "clipvault.sqlite3") as db:
        done = [row[0] for row in db.execute("SELECT clip_id FROM jobs WHERE state='complete' ORDER BY clip_id")]
        lost, black, stopped, away, *_ = done
        db.execute("UPDATE artifacts SET prompt_version='older' WHERE stage='rules' AND clip_id<>?", (done[-1],))
        db.execute("UPDATE artifacts SET prompt_version='older' WHERE stage='game-identification' AND clip_id=?", (lost,))
        db.execute("UPDATE jobs SET state='transcribing' WHERE clip_id=?", (stopped,))
        db.execute("DELETE FROM settings WHERE key IN ('clipsFolder','picturesChecked')")
        path = Path(db.execute("SELECT filepath FROM clips WHERE id=?", (away,)).fetchone()[0])
    db.close()
    (pictures / f"{lost}.jpg").unlink()
    Image.new("RGB", (640, 360)).save(pictures / f"{black}.jpg")
    path.rename(work / "away.mp4")
    engine = Engine(command, work / "data")

    def ask(method, params=None):
        said.append([method, params, engine.ask(method, params)])
    ask("handshake")
    ask("listJobs")
    said.append(["pictures", None, engine.next_event("libraryChanged")])
    said.append(["shown", None, [Image.open(pictures / f"{clip}.jpg").convert("L").getextrema()[1] > 99
                                 for clip in (lost, black)]])
    make(["-f", "lavfi", "-i", "testsrc=size=320x180:rate=30:duration=5", "-pix_fmt", "yuv420p"], clips / "newer.mp4")
    os.utime(clips / "newer.mp4", (1_780_000_100,) * 2)
    ask("scanFiles", {"paths": [str(clips / "newer.mp4")], "assumeStable": True})
    ask("startInitialIndexAsync")
    engine.until("batchChanged", "finished")
    for clip in (*done, done[-1] + 1):
        ask("getClip", {"clipId": clip})
        ask("getJobActivity", {"jobId": clip})
    ask("processQueueNow")
    ask("listClips")
    ask("listLogs", {"limit": 200})
    ask("shutdown")
    engine.process.stdin.close()
    said.append(["exit", None, engine.process.wait(timeout=30)])
    return engine.events


def steady(value, folder, key=""):
    """Without times, the library's own folder and the names of the two sets of tools."""
    if isinstance(value, dict):
        return {k: steady(v, folder, k) for k, v in value.items() if k not in SKIPPED}
    if isinstance(value, list):
        return [steady(item, folder) for item in value]
    if isinstance(value, bytes):
        return value.hex()
    if isinstance(value, str):
        if key.endswith("_json") or key in ("value", "stages"):
            try:
                return ["json", steady(json.loads(value), folder)]
            except ValueError:
                pass
        value = value.replace(str(folder), "<work>")
        value = re.sub(r"(synthesis-v[^|]*\|)[^|]+\|[^|]+", r"\1<models>", value)  # Each has its own files of the same two.
        value = DATE.sub("<time>", value)
        value = value.split("\nTraceback (most recent call last)")[0]  # Rust has none.
        value = value.replace("It took under ", "It took ")
        value = re.sub(r"'[^' ]*/(ffmpeg|ffprobe|tesseract)'", r"'\1'", value)
        value = re.sub(r"\b\d+(\.\d+)? (s|ms|sec|seconds?|minutes?)\b", "<length>", value)
        # A stage that takes no time is not listed.
        return re.sub(r" · [A-Z][a-z -]+ <length>", "", value)
    return value


def compare(python, rust, path, found):
    if type(python) is not type(rust):
        found.append((path, python, rust))
    elif isinstance(python, dict):
        if list(python) != list(rust):
            found.append((path + " keys", list(python), list(rust)))
        for key in python.keys() & rust.keys():
            compare(python[key], rust[key], f"{path}.{key}", found)
    elif isinstance(python, list):
        if len(python) != len(rust):
            found.append((path + " length", len(python), len(rust)))
        for index, pair in enumerate(zip(python, rust)):
            name = pair[0][0] if path == ".said" else ""
            compare(*pair, f"{path}[{index}{name and ' ' + name}]", found)
    elif python != rust:
        found.append((path, python, rust))


def main():
    program = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="session-") as folder:
        folder = Path(folder)
        make_clips(folder / "python-clips")
        shutil.copytree(folder / "python-clips", folder / "rust-clips")
        runs = {"python": [sys.executable, "-m", "clipvault"], "rust": [program]}

        def run(name):
            began = time.monotonic()
            result = session(runs[name], folder / name, folder / f"{name}-clips")
            print(f"{name}: {len(result['said'])} answers, {len(result['events'])} events, {time.monotonic() - began:.0f} s")
            text = steady(json.loads(json.dumps(result, default=lambda b: b.hex())), folder / name)
            return json.loads(json.dumps(text).replace(str(folder / f"{name}-clips"), "<clips>"))
        with ThreadPoolExecutor(2) as pool:
            python, rust = pool.map(run, runs)
    found = []
    compare(python, rust, "", found)
    for path, a, b in found[:60]:
        print(f"{path}\n    python {json.dumps(a)[:600]}\n    rust   {json.dumps(b)[:600]}")
    print(f"{len(found)} differences")
    if os.environ.get("CLIPVAULT_PARITY_SHOW"):
        for artifact in rust["rows"]["artifacts"]:
            if artifact["stage"] in ("transcript", "game-identification"):
                print(artifact["clip_id"], artifact["stage"], json.dumps(artifact["payload_json"])[:300])
    raise SystemExit(bool(found))


if __name__ == "__main__":
    main()
