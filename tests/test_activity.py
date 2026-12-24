import json
import subprocess
from pathlib import Path

import pytest

from clipvault import activity, hud
from clipvault.domain import ClipEvidence, JobState, ProbeResult, Transcript
from clipvault.media import FFmpegMedia, MediaError
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia

KEYS = ["probing", "game", "vision", "audio", "hud", "synthesis", "embedding"]


class StubMedia(FFmpegMedia, FakeMedia):
    """Takes the production path without starting ffmpeg."""
    probe = FakeMedia.probe
    extract_thumbnail = FakeMedia.extract_thumbnail

    def extract_frames(self, path, output_dir, duration):
        output_dir.mkdir(parents=True, exist_ok=True)
        frames = [output_dir / f"{i}.jpg" for i in range(6)]
        for frame in frames:
            frame.write_bytes(b"frame")
        return frames

    def extract_audio(self, path, output_dir, count):
        output_dir.mkdir(parents=True, exist_ok=True)
        return [output_dir / f"{i}.wav" for i in range(count)]


@pytest.fixture
def backend(tmp_path: Path, monkeypatch):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    backend.media = StubMedia()
    monkeypatch.setattr("clipvault.pipeline.FFmpegMedia", StubMedia)
    monkeypatch.setattr("clipvault.pipeline.games.identify", lambda *args, **kwargs: {
        "game": "Valorant", "family": "shooter", "source": "recorder + layout", "layout": "Valorant"})
    monkeypatch.setattr(hud, "ocr_path", lambda: "/usr/bin/tesseract")
    events = [{"type": kind, "start": t, "scope": scope, "source": "HUD", "title": kind.capitalize()}
              for t, kind, scope in ((0, "buy phase", "match"), (2, "kill", "player"), (3, "kill", "player"),
                                     (4, "kill", "player"), (6, "death", "player"), (9, "spike planted", "match"))]
    monkeypatch.setattr(hud, "scan", lambda *args, **kwargs: {
        "events": events, "map": "Lotus", "map_source": "HUD", "ocr": True, "observations": [], "game": "valorant"})
    return backend


def queue(backend, name="clip.mp4", content=b"clip"):
    path = backend.storage.data_dir.parent / name
    path.write_bytes(content)
    return path, *backend.storage.discover_clip(path, "print-" + name)[:2]


def stages(result):
    return {stage["key"]: stage for stage in result["stages"]}


def test_finished_clip_explains_every_stage(backend):
    _, clip_id, job_id = queue(backend)
    backend.dispatch("processQueueNow", {})
    result = backend.dispatch("getJobActivity", {"jobId": job_id})

    assert [stage["key"] for stage in result["stages"]] == KEYS
    assert [stage["label"] for stage in result["stages"]] == [
        "Read the file", "Identify the game", "Watch the video", "Transcribe speech", "Read on-screen text",
        "Write title and tags", "Prepare search"]
    assert {stage["state"] for stage in result["stages"]} == {"done"}
    assert all(stage["seconds"] >= 0 for stage in result["stages"])
    notes = {key: stage["note"] for key, stage in stages(result).items()}
    assert notes["vision"] == "6 frames"
    assert notes["game"] == "Recorder metadata and screen layout"
    assert notes["audio"] == "2 audio tracks, 6 words"
    assert notes["hud"] == "5 moments, map Lotus"

    found = {row["label"]: row["value"] for row in result["found"]}
    assert found["Game"] == "Valorant (recorder metadata and screen layout)"
    assert found["Map"] == "Lotus"
    assert found["Moments"] == "3 kills, 1 death"
    assert found["Match"] == "spike planted"
    assert found["Speech"] == "6 words on 2 tracks"
    assert {row["role"] for row in result["models"]} == {"Video", "Speech", "Search", "On-screen text"}
    assert [run["outcome"] for run in result["runs"]] == ["complete"]
    assert [entry["code"] for entry in result["logs"]] == ["clip_finished"]

    row = backend.dispatch("listJobs", {})[0]
    assert row == result["job"]
    assert row["title"] and row["game"] == "Valorant" and row["duration"] == 12.5 and row["thumbnail_path"]
    assert row["moment_count"] == 5 and row["favorite"] is False and row["help"] is None
    assert row["seconds"] >= 0 and row["started_at"].endswith("Z") and row["finished_at"].endswith("Z")
    backend.dispatch("setFavorite", {"clipId": clip_id, "favorite": True})
    assert backend.dispatch("listJobs", {})[0]["favorite"] is True


def test_second_run_reuses_checkpoints(backend):
    _, _, job_id = queue(backend)
    backend.dispatch("processJobs", {"jobIds": [job_id]})
    with backend.storage.connect() as db:
        before = db.execute("SELECT id,stage FROM artifacts ORDER BY id").fetchall()
    backend.dispatch("processJobs", {"jobIds": [job_id]})
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    assert {stage["state"] for stage in result["stages"]} == {"reused"}
    assert len(result["runs"]) == 2
    with backend.storage.connect() as db:
        assert db.execute("SELECT id,stage FROM artifacts ORDER BY id").fetchall() == before


def test_clip_finished_before_timings_existed(backend):
    _, _, job_id = queue(backend)
    backend.dispatch("processQueueNow", {})
    with backend.storage.connect() as db:
        db.execute("DELETE FROM runs")
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    assert {stage["state"] for stage in result["stages"]} == {"done"}
    assert {stage["seconds"] for stage in result["stages"]} == {None}
    assert stages(result)["vision"]["note"] == "6 frames"
    assert result["runs"] == [] and result["job"]["seconds"] is None and result["job"]["started_at"] is None


def test_waiting_clip_and_unknown_job(backend):
    _, _, job_id = queue(backend)
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    assert {stage["state"] for stage in result["stages"]} == {"waiting"}
    assert result["found"] == [] and result["job"]["help"] is None and result["job"]["moment_count"] == 0
    with pytest.raises(KeyError):
        backend.dispatch("getJobActivity", {"jobId": 999})


def test_running_cancelled_and_interrupted_stages(backend, tmp_path):
    _, _, job_id = queue(backend)
    seen = []

    class Vision(FakeVisionProvider):
        def analyze(self, images, prompt):
            seen.append(backend.dispatch("getJobActivity", {"jobId": job_id}))
            backend.dispatch("cancelBatch", {})
            return ClipEvidence()

    backend.provider_factory = lambda: (Vision(), FakeTranscriptionProvider(), FakeEmbeddingProvider())
    backend.dispatch("processQueueNow", {})
    assert [stage["state"] for stage in seen[0]["stages"]] == ["done", "done", "running", *["waiting"] * 4]
    assert seen[0]["runs"][0]["outcome"] == "running"
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    assert [stage["state"] for stage in result["stages"]] == ["done", "done", *["waiting"] * 5]
    assert stages(result)["vision"]["note"] == "Part 1 of 1"
    assert result["job"]["state"] == "cancelled" and result["job"]["help"]["action"] == "retryClip"

    with backend.storage.connect() as db:
        db.execute("UPDATE jobs SET state='analyzing_vision'")
        db.execute("UPDATE runs SET outcome='running',seconds=NULL,finished_at=NULL")
    reopened = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    result = reopened.dispatch("getJobActivity", {"jobId": job_id})
    assert result["runs"][0]["outcome"] == "interrupted"
    assert "running" not in {stage["state"] for stage in result["stages"]}
    assert result["job"]["help"]["action"] == "retryClip"
    assert [entry["code"] for entry in result["logs"]] == ["interrupted"]


def test_the_title_waits_while_on_screen_text_is_read(backend, monkeypatch):
    _, _, job_id = queue(backend)
    seen, real = [], hud.scan

    def scan(*args, **kwargs):
        seen.append(stages(backend.dispatch("getJobActivity", {"jobId": job_id})))
        if len(seen) == 1:
            backend.dispatch("cancelBatch", {})
            args[2]()
        return real(*args, **kwargs)

    monkeypatch.setattr(hud, "scan", scan)
    backend.dispatch("processQueueNow", {})
    stopped = stages(backend.dispatch("getJobActivity", {"jobId": job_id}))
    assert (seen[0]["hud"]["state"], seen[0]["synthesis"]["state"]) == ("running", "waiting")
    assert (stopped["hud"]["state"], stopped["synthesis"]["state"], stopped["synthesis"]["seconds"]) == ("waiting", "waiting", None)
    backend.dispatch("processQueueNow", {})
    result = stages(backend.dispatch("getJobActivity", {"jobId": job_id}))
    assert [result[key]["state"] for key in KEYS] == ["reused"] * 4 + ["done"] * 3


def test_round_and_match_results_are_named_apart():
    rows = [{"type": "victory", "kind": "victory", "title": title, "result": level}
            for title, level in (("Round won", "round"), ("Round won", "round"), ("Match victory", "match"))]
    assert activity._tally(rows) == "round won ×2, match victory"


def test_failed_stage_and_its_help(backend):
    source, _, job_id = queue(backend)

    class Speech(FakeTranscriptionProvider):
        def transcribe(self, audio, language="en"):
            raise RuntimeError("[metal::malloc] Attempting to allocate 9 GB: out of memory")

    backend.provider_factory = lambda: (FakeVisionProvider(), Speech(), FakeEmbeddingProvider())
    backend.dispatch("processQueueNow", {})
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    assert [stage["state"] for stage in result["stages"]] == ["done", "done", "done", "failed", *["waiting"] * 3]
    assert result["job"]["help"]["action"] == "unloadModels"
    assert result["runs"][0]["outcome"] == "failed"

    source.unlink()
    backend.dispatch("processQueueNow", {})
    row = backend.dispatch("listJobs", {})[0]
    assert row["state"] == "unavailable" and row["help"]["action"] == "rescan"


def test_missing_tesseract_and_silent_clip_are_skipped_not_failed(backend, monkeypatch):
    monkeypatch.setattr(hud, "ocr_path", lambda: None)
    monkeypatch.setattr(StubMedia, "probe", lambda self, path: ProbeResult(duration=4, audio_streams=0))
    _, _, job_id = queue(backend)
    backend.dispatch("processQueueNow", {})
    result = stages(backend.dispatch("getJobActivity", {"jobId": job_id}))
    assert result["hud"]["state"] == "skipped"
    assert (result["audio"]["state"], result["audio"]["note"]) == ("skipped", "No audio tracks")
    codes = {entry["code"]: entry for entry in backend.dispatch("listLogs", {})["entries"]}
    assert codes["tesseract_not_installed"]["action"] == "installTesseract"


def test_hud_failure_keeps_the_clip(backend, monkeypatch):
    def broken(*args, **kwargs):
        raise subprocess.CalledProcessError(1, ["tesseract"])
    monkeypatch.setattr(hud, "scan", broken)
    _, _, job_id = queue(backend)
    assert backend.dispatch("processQueueNow", {})["jobs"][0]["state"] == "complete"
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    assert stages(result)["hud"]["state"] == "failed"
    assert "hud_failed" in {entry["code"] for entry in result["logs"]}


def test_reporting_problems_never_fail_a_clip(backend, monkeypatch):
    _, _, job_id = queue(backend)
    with backend.storage.connect() as db:
        db.executescript("DROP TABLE logs; ALTER TABLE runs RENAME TO gone;")
    engine = IndexEngine(backend.storage, backend.media, *fake_provider_factory(), log=backend.log)
    # get_job has no need for the missing tables, and the clip still completes.
    assert engine.run_job(job_id)["state"] == JobState.COMPLETE.value


def test_no_write_per_segment(backend, monkeypatch):
    class Long(StubMedia):
        def extract_frames(self, path, output_dir, duration):
            super().extract_frames(path, output_dir, duration)
            return [output_dir / "0.jpg"] * 60
    backend.media = Long()
    monkeypatch.setattr("clipvault.pipeline.FFmpegMedia", Long)
    saves = []
    real = activity.Run._save
    monkeypatch.setattr(activity.Run, "_save", lambda self, *args: (saves.append(args), real(self, *args)))
    queue(backend)
    backend.dispatch("processQueueNow", {})
    assert len(saves) == 9  # Eight stage starts, tags and title being two, and the end.


def test_much_slower_stage_is_reported(backend):
    _, clip_id, job_id = queue(backend)
    past = {"vision": {"state": "done", "seconds": 40.0}, "hud": {"state": "reused", "seconds": 1.0}}
    with backend.storage.connect() as db:
        db.executemany("INSERT INTO runs(clip_id,started_at,outcome,stages) VALUES(?,'2026-01-01T00:00:00Z','complete',?)",
                       [(clip_id, json.dumps(past))] * 6)
    ticks = [0.0]
    run = activity.Run(backend.storage, backend.storage.get_job(job_id), backend.log, clock=lambda: ticks[0])
    for key, seconds in (("vision", 130), ("hud", 500), ("embedding", 1)):
        run.enter(key)
        run.work()
        ticks[0] += seconds
    run.complete({"game": "Valorant", "duration": 30})
    slow = [e for e in backend.dispatch("listLogs", {})["entries"] if e["code"] == "stage_slow"]
    assert len(slow) == 1 and "Watch the video" in slow[0]["message"] and slow[0]["level"] == "warning"


@pytest.mark.parametrize("name,message,stage,code", [
    ("MediaError", "[Errno 2] No such file or directory: 'ffprobe'", "probing", "ffmpeg_missing"),
    ("MediaError", "Command '['ffprobe', '/x/disk full.mp4']' returned non-zero exit status 1.", "probing", "file_unreadable"),
    ("MediaError", "Command '['ffmpeg']' timed out after 180 seconds", "vision", "media_timeout"),
    ("MediaError", "Audio track 2 could not be decoded", "", "audio_unreadable"),
    ("OSError", "[Errno 28] No space left on device", "vision", "disk_full"),
    ("OperationalError", "database or disk is full", "", "disk_full"),
    ("RuntimeError", "[METAL] Command buffer execution failed: Insufficient Memory", "vision", "out_of_memory"),
    ("ModelDownloadError", "Whisper is not downloaded. Open Settings", "", "models_missing"),
    ("PermissionError", "[Errno 1] Operation not permitted: '/x/a.mp4'", "", "access_denied"),
    ("ModuleNotFoundError", "No module named 'mlx_vlm'", "vision", "engine_incomplete"),
    ("RuntimeError", "bad", "vision", "vision_failed"), ("ValueError", "bad", "", "clip_failed"),
])
def test_errors_become_something_to_do(name, message, stage, code):
    assert activity.diagnose(name, message, stage) == code
    level, source, text, help_text, action = activity.PROBLEMS[code]
    assert name not in text + help_text and help_text.endswith(".") and action
    assert activity.help_for("failed_retryable", name, message)["text"]


def test_ffmpeg_reason_reaches_the_diagnosis(tmp_path):
    error = MediaError("Command failed")
    error.__cause__ = subprocess.CalledProcessError(1, ["ffmpeg"], stderr=b"av_interleaved: No space left on device")
    assert activity.problem(error, "vision", tmp_path) == "disk_full"
    assert activity.problem(error, "vision", tmp_path / "gone.mp4") == "source_missing"


def play(monkeypatch, game, rows):
    """Let the real rules read these on-screen lines, half a second each."""
    samples = [{"time": i/2, "text": [], **row} for i, row in enumerate(rows)]
    monkeypatch.setattr("clipvault.pipeline.games.identify", lambda *args, **kwargs: {
        "game": game, "family": "shooter", "source": "recorder", "layout": ""})
    monkeypatch.setattr(hud, "scan", lambda *args, **kwargs: dict(hud.analyze(samples, game), raw=hud.pack(samples)))


def say(*texts, hold=4):
    return [{"text": [text] if isinstance(text, str) else text} for text in texts for _ in range(hold)]


def test_match_wins_and_kills_at_one_time_are_counted(backend, monkeypatch):
    play(monkeypatch, "Fortnite", say("", ["you eliminated RIVALONE", "you eliminated SOMEBODY"], "", "", "VICTORY ROYALE", ""))
    _, clip_id, job_id = queue(backend)
    backend.dispatch("processQueueNow", {})
    result = backend.dispatch("getJobActivity", {"jobId": job_id})
    found = {row["label"]: row["value"] for row in result["found"]}
    assert (found["Moments"], found["Match"]) == ("2 kills", "victory royale")
    assert result["job"]["moment_count"] == 3 and stages(result)["hud"]["note"] == "3 moments"
    assert result["job"]["title"] == "Victory Royale with 2 kills in Fortnite"
    assert "3 moments" in result["logs"][0]["message"]

    play(monkeypatch, "Valorant", say("", "WON", "", "", "", "", "VICTORY", ""))
    _, _, other = queue(backend, "other.mp4", b"other")
    backend.dispatch("processQueueNow", {})
    found = {row["label"]: row["value"] for row in backend.dispatch("getJobActivity", {"jobId": other})["found"]}
    assert found["Match"] == "round won, match victory"


@pytest.mark.parametrize("game", ["Fortnite", "Overwatch", "Marvel Rivals", "Valorant", "Minecraft", "Example Arena"])
def test_no_name_read_on_screen_reaches_activity_logs_or_folders(backend, monkeypatch, game):
    names = ("RIVALONE", "SOMEBODY", "THIRDFOE")
    lines = [["you eliminated RIVALONE", "ELIMINATED SOMEBODY", "map THIRDFOE"], ["eliminated by SOMEBODY", "map THIRDFOE"],
             ["RIVALONE: nice one", "spectating THIRDFOE"], ["VICTORY", "SOMEBODY WAS SLAIN BY RIVALONE"]]
    play(monkeypatch, game, say("", *(text for line in lines for text in (line, "")))
         + [{"text": ["killed by"], "cause": ["RIVALONE"], "award": {"names": ["SOMEBODY"], "rows": ["THIRDFOE"]}}] * 4)
    for name in ("a.mp4", "b.mp4", "c.mp4"):
        queue(backend, name, name.encode())
    backend.dispatch("processQueueNow", {})
    backend.dispatch("generateFolders", {})
    shown = [backend.dispatch(method, {}) for method in ("listFolders", "listLogs")]
    activities = [backend.dispatch("getJobActivity", {"jobId": job["id"]}) for job in backend.dispatch("listJobs", {})]
    assert all(row["job"]["moment_count"] and row["job"]["title"] for row in activities)
    with backend.storage.connect() as db:
        stored = [tuple(row) for table in ("runs", "logs", "folders") for row in db.execute(f"SELECT * FROM {table}")]
    said = json.dumps([shown, activities, stored]).casefold()
    assert [name for name in names if name.casefold() in said] == []


def test_the_map_of_a_catalog_game_is_shown(backend):
    assert activity._map("Valorant", {"map_name": "Lotus", "map_source": "HUD"}) == "Lotus"
    assert activity._map("Fortnite", {"map_name": "Pillars", "map_source": "island code"}) == "Pillars"
    assert activity._map("Example Arena", {"map_name": "Somebody", "map_source": "HUD"}) == ""


def test_a_new_video_model_repeats_only_its_own_work(backend, monkeypatch):
    """Speech and on-screen text were read from the file, not from the replaced model."""
    from clipvault.domain import ProviderIdentity

    samples = [{"time": i/2, "text": ["BUY PHASE"] if 2 <= i < 6 else []} for i in range(12)]
    reads, heard = [], []

    def scan(frames, game, check_cancel=None, *, segments=(), interval=3):
        reads.append(game)
        return dict(hud.analyze(samples, game, segments=segments, interval=interval), raw=hud.pack(samples))

    monkeypatch.setattr(hud, "scan", scan)

    class Vision(FakeVisionProvider):
        def __init__(self, name, text):
            self.identity, self.text, self.calls = ProviderIdentity("test", name), text, 0

        def analyze(self, images, prompt):
            self.calls += 1
            return ClipEvidence(game="Valorant", onscreen_text=[self.text])

    class Speech(FakeTranscriptionProvider):
        def transcribe(self, *args):
            heard.append(args)
            return super().transcribe(*args)

    old, new = Vision("old", "first reading"), Vision("new", "second reading")
    current = [old, Speech(), FakeEmbeddingProvider()]
    backend.provider_factory = lambda: tuple(current)
    _, clip_id, job_id = queue(backend)
    backend.dispatch("processQueueNow", {})
    before = backend.storage.get_artifact(clip_id, "hud")["payload"]
    spoken = len(heard)

    current[0], backend._providers = new, None
    result = backend.dispatch("processJobs", {"jobIds": [job_id]})
    assert result["jobs"][0]["state"] == JobState.COMPLETE
    after = backend.storage.get_artifact(clip_id, "hud")
    assert new.calls and len(reads) == 1 and len(heard) == spoken
    assert after["payload"] == before
    assert backend.storage.get_artifact(clip_id, "vision")["model_id"] == "new"
    names = {m["role"]: m["name"] for m in backend.dispatch("getJobActivity", {"jobId": job_id})["models"]}
    assert names["Video"] == "new"

    # Another game reads other parts of the screen, so its text is read again.
    monkeypatch.setattr("clipvault.pipeline.games.identify", lambda *args, **kwargs: {
        "game": "Fortnite", "family": "shooter", "source": "recorder", "layout": ""})
    current[0], backend._providers = Vision("newer", "third"), None
    backend.dispatch("processJobs", {"jobIds": [job_id]})
    assert reads == ["Valorant", "Fortnite"]
