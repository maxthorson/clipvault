import json
import subprocess
import sys
import threading
from pathlib import Path
from types import SimpleNamespace

import pytest

from clipvault import logbook
from clipvault.domain import ClipEvidence, JobState, Transcript
from clipvault.model_downloads import InsufficientDiskSpace
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.providers.mlx import MLXVisionProvider
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia

FIELDS = {"id", "at", "level", "source", "code", "message", "detail", "clip_id", "filename", "action", "count"}


@pytest.fixture
def backend(tmp_path: Path):
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    backend.media = FakeMedia()
    backend.events = []
    backend.emit = lambda event, payload: backend.events.append((event, payload))
    return backend


def entries(backend, **params):
    return backend.dispatch("listLogs", params)["entries"]


def add_clip(backend, name="clip.mp4", folder=None):
    path = (folder or backend.storage.data_dir.parent) / name
    path.write_bytes(name.encode())
    clip_id, job_id, _ = backend.storage.discover_clip(path, "print-" + name)
    return path, clip_id, job_id


def test_entries_filter_page_and_count(backend):
    clip = {"id": 4, "filename": "a.mp4"}
    for i in range(5):
        backend.log.add("info", "pipeline", "step", f"Step {i}.")
    backend.log.add("warning", "media", "odd", "{clip} is odd.", clip=clip, action="openClip")
    backend.log.add("error", "models", "bad", "It broke.")
    result = backend.dispatch("listLogs", {})
    assert result["counts"] == {"error": 1, "warning": 1, "info": 5}
    assert [e["code"] for e in result["entries"][:2]] == ["bad", "odd"]
    odd = result["entries"][1]
    assert set(odd) == FIELDS
    assert (odd["message"], odd["filename"], odd["clip_id"], odd["count"]) == ("“a.mp4” is odd.", "a.mp4", 4, 1)
    assert odd["at"].endswith("Z") and len(odd["at"]) == 20
    assert [e["code"] for e in entries(backend, level="warning")] == ["odd"]
    assert [e["code"] for e in entries(backend, source="models")] == ["bad"]
    assert [e["code"] for e in entries(backend, clipId=4)] == ["odd"]
    pages, before = [], None
    while page := entries(backend, limit=3, before=before):
        pages += page
        before = page[-1]["id"]
    assert pages == result["entries"]
    assert [event for event, _ in backend.events] == ["logAdded"] * 7
    assert backend.events[-1][1] == result["entries"][0]
    assert backend.dispatch("clearLogs", {}) == {"cleared": 7}
    assert backend.dispatch("listLogs", {}) == {"entries": [], "counts": {"error": 0, "warning": 0, "info": 0}}


def test_repeats_raise_a_count_within_a_batch_only(backend):
    clip = {"id": 1, "filename": "a.mp4"}
    for token in ("one", "one", "two"):
        with backend.log.batch(token):
            backend.log.add("warning", "models", "cut", "{clip} was cut.", clip=clip)
    backend.log.add("warning", "models", "cut", "{clip} was cut.", clip={"id": 2, "filename": "a.mp4"})
    assert [e["count"] for e in entries(backend)] == [1, 1, 2]
    assert [payload["count"] for _, payload in backend.events] == [1, 2, 1, 1]
    assert backend.events[0][1]["id"] == backend.events[1][1]["id"]


def test_only_the_newest_rows_are_kept(backend, monkeypatch):
    monkeypatch.setattr(logbook, "KEEP", 5)
    for i in range(12):
        backend.log.add("info", "engine", "n", f"Number {i}.")
    assert [e["message"] for e in entries(backend)] == [f"Number {i}." for i in range(11, 6, -1)]


def test_threads_can_log_together(backend):
    def work(worker):
        backend.log.attach({"id": worker, "filename": f"{worker}.mp4"})
        for i in range(20):
            backend.log.add("info", "engine", "tick", f"Tick {i}.")
            backend.log.add("info", "engine", "same", "Same.")
    threads = [threading.Thread(target=work, args=(n,)) for n in range(1, 5)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    rows = entries(backend, limit=500)
    assert len(rows) == 84
    assert all(row["filename"] == f"{row['clip_id']}.mp4" for row in rows)
    assert sorted(row["count"] for row in rows if row["code"] == "same") == [20] * 4


def test_a_broken_log_is_silent(backend):
    with backend.storage.connect() as db:
        db.execute("DROP TABLE logs")
    assert backend.log.add("info", "engine", "x", "X.") is None


def test_repeated_background_failures_stay_one_entry_each(backend, monkeypatch):
    add_clip(backend)
    clock = iter(range(0, 10000, 7))
    monkeypatch.setattr("clipvault.server.time.monotonic", lambda: next(clock) ** 1.5)

    class Broken(FakeVisionProvider):
        def analyze(self, images, prompt):
            raise RuntimeError("bad")

    backend.provider_factory = lambda: (Broken(), FakeTranscriptionProvider(), FakeEmbeddingProvider())
    for _ in range(4):
        backend.dispatch("processQueueNow", {"background": True})
    rows = {row["code"]: row for row in entries(backend)}
    assert {code: row["count"] for code, row in rows.items()} == {
        "batch_started": 4, "vision_failed": 4, "batch_finished": 4}
    assert rows["batch_finished"]["message"] == "Indexing finished. 1 clip did not finish."


def test_a_clip_that_was_already_done_says_so_once(backend):
    _, _, job_id = add_clip(backend)
    backend.dispatch("processJobs", {"jobIds": [job_id]})
    backend.dispatch("clearLogs", {})
    backend.dispatch("processJobs", {"jobIds": [job_id]})
    rows = {row["code"]: row["message"] for row in entries(backend)}
    assert rows["clip_finished"] == "“clip.mp4” is ready. Every step was already saved."
    assert "game_unknown" not in rows


@pytest.mark.parametrize("text,kept", [
    ("/Volumes/Bob's Drive/a b/c.mp4: Invalid data", "…/c.mp4: Invalid data"),
    ("file:///Users/bob/a/b.mp4", "…/b.mp4"), ("cannot open /Users/bob/My Clips/other clip.mp4 now", "cannot open …/other clip.mp4 now"),
    ("https://example.com/org/x.bin 404", "https://example.com/org/x.bin 404"), ("ratio 3/4 and/or 1/2", "ratio 3/4 and/or 1/2"),
])
def test_folders_are_dropped_from_error_text(text, kept):
    assert logbook.redact(text) == kept


def test_tool_output_keeps_the_cause_and_no_noise():
    error = RuntimeError("Command failed")
    error.__cause__ = subprocess.CalledProcessError(1, "ffmpeg", stderr=(
        b"[in#0 @ 0x750f01] moov atom not found\nError opening input\nlast\n"))
    assert logbook.describe(error).splitlines()[1:] == ["Tool output: [in#0] moov atom not found", "Tool output: Error opening input"]


SPEECH = "please do not repeat my secret plan"
PLAYER = "Zyxxor"


def test_private_text_never_reaches_a_log(backend, tmp_path, monkeypatch):
    home = tmp_path / "home" / "somebody"
    folder = home / "My Clips"
    folder.mkdir(parents=True)
    monkeypatch.setattr(Path, "home", lambda: home)

    class Vision(FakeVisionProvider):
        def analyze(self, images, prompt):
            return ClipEvidence(scene="arena", onscreen_text=[f"Killed by {PLAYER}"], characters=[PLAYER],
                                raw=f'{{"characters":["{PLAYER}"]}}')

    class Speech(FakeTranscriptionProvider):
        def transcribe(self, audio, language="en"):
            return Transcript(text=SPEECH, segments=[{"start": 0, "end": 1, "text": SPEECH}])

    class Search(FakeEmbeddingProvider):
        def embed(self, texts):
            raise RuntimeError(f"cannot encode {texts[0]} and {SPEECH[:24]} for {PLAYER} from {folder}/x y.mp4 "
                               f"or '{home}/Library/cache dir/model.bin' in {home}")

    backend.provider_factory = lambda: (Vision(), Speech(), Search())
    path, _, _ = add_clip(backend, "round one.mp4", folder)
    backend.dispatch("processQueueNow", {})
    backend._background_event("backendError", {"code": "OSError", "message": f"lost {folder}/a b.mp4"})
    backend._background_event("sourceAvailability", {"available": False, "path": str(folder), "message": ""})
    with pytest.raises(ValueError):
        backend.dispatch("scanLibrary", {"folder": str(folder / "missing folder")})
    with pytest.raises(ValueError):
        backend.dispatch("scanFiles", {"paths": [str(folder / "nope.mp4")]})

    # The same error reaches the activity pane, where it must read as plainly.
    listed = backend.dispatch("listJobs", {})[0]
    shown = backend.dispatch("getJobActivity", {"jobId": listed["id"]})["job"]
    assert shown["error_message"] == listed["error_message"] and "cannot encode" in shown["error_message"]
    assert shown["error_code"] == "RuntimeError" and shown["help"]["action"] == "retryClip"
    for secret in (SPEECH, SPEECH[:24], "secret plan", PLAYER, str(home), "My Clips", "cache dir"):
        assert secret not in shown["error_message"], secret

    rows = entries(backend)
    failed = next(row for row in rows if row["code"] == "search_failed")
    assert failed["level"] == "error" and failed["filename"] == "round one.mp4"
    assert "RuntimeError" in failed["detail"] and "RuntimeError" not in failed["message"]
    assert "~" in failed["detail"]
    for secret in (SPEECH, "secret plan", "do not repeat", PLAYER, str(home), "somebody", "cache dir"):
        assert secret not in json.dumps(rows, ensure_ascii=False), secret
    logged = [payload for event, payload in backend.events if event == "logAdded"]
    assert not any(secret in json.dumps(logged, ensure_ascii=False) for secret in (SPEECH, PLAYER, str(home)))


def test_paths_shrink_to_a_file_name(monkeypatch):
    monkeypatch.setattr(Path, "home", lambda: Path("/Users/somebody"))
    clip = {"filename": "a b.mp4", "filepath": "/Volumes/My Drive/Clips/a b.mp4"}
    assert logbook.redact("open /Volumes/My Drive/Clips/a b.mp4 failed", clip) == "open a b.mp4 failed"
    assert logbook.redact("open /Volumes/My Drive/Clips/c d.mov failed") == "open …/c d.mov failed"
    assert logbook.redact("in '/Users/somebody/x y/z'") == "in '~/…/z'"
    assert logbook.redact("home is /Users/somebody") == "home is ~"
    assert logbook.redact("said 'let us go there' now") == "said '…' now"
    assert logbook.redact("3/4 of https://example.com/a/b at 5 s/frame") == "3/4 of https://example.com/a/b at 5 s/frame"


def test_batch_and_clip_messages(backend, tmp_path):
    add_clip(backend, "good.mp4")
    lost, _, _ = add_clip(backend, "lost.mp4")
    away = tmp_path / "drive"
    away.mkdir()
    for name in ("one.mp4", "two.mp4"):
        add_clip(backend, name, away)[0].unlink()
    away.rmdir()
    lost.unlink()
    backend.dispatch("processQueueNow", {})
    rows = {row["code"]: row for row in entries(backend)}
    assert rows["batch_started"]["message"] == "Indexing started for 4 clips."
    assert rows["batch_finished"]["message"] == (
        "Indexing finished. 1 clip is ready, 3 could not be found.")
    assert rows["source_missing"]["filename"] == "lost.mp4" and rows["source_missing"]["action"] == "rescan"
    assert (rows["clips_unavailable"]["count"], rows["clips_unavailable"]["clip_id"]) == (2, None)
    assert rows["clip_finished"]["filename"] == "good.mp4" and rows["clip_finished"]["level"] == "info"
    assert rows["game_unknown"]["level"] == "warning"
    assert {row["action"] for row in rows.values()} <= set(logbook.ACTIONS)
    assert {row["source"] for row in rows.values()} <= set(logbook.SOURCES)


def test_background_retries_of_the_same_failure_do_not_flood(backend):
    class Search(FakeEmbeddingProvider):
        def embed(self, texts):
            raise RuntimeError("no")
    backend.provider_factory = lambda: (FakeVisionProvider(), FakeTranscriptionProvider(), Search())
    add_clip(backend)
    for _ in range(3):
        backend.coordinator.process_queue()
    assert [e["count"] for e in entries(backend) if e["code"] == "search_failed"] == [3]
    backend.dispatch("processQueueNow", {})
    assert [e["count"] for e in entries(backend) if e["code"] == "search_failed"] == [1, 3]


def test_models_that_cannot_start_are_explained(backend):
    def missing():
        raise backend.model_downloads.local_path.__globals__["ModelDownloadError"]("Whisper is not downloaded.")
    backend.provider_factory = missing
    add_clip(backend)
    with pytest.raises(RuntimeError):
        backend.dispatch("processQueueNow", {})
    row = entries(backend)[0]
    assert (row["level"], row["code"], row["action"]) == ("error", "models_missing", "downloadModels")
    assert row["message"] == "Indexing could not start because a model is not downloaded."
    assert backend.dispatch("searchWithStatus", {"query": "x"})["warning"].startswith("Keyword search only.")
    assert entries(backend)[0]["code"] == "search_words_only"


def test_failed_download_and_unavailable_drive(backend):
    def full(*args, **kwargs):
        raise InsufficientDiskSpace("Models need 9 bytes")
    backend.model_downloads.download_all = full
    with pytest.raises(InsufficientDiskSpace):
        backend.dispatch("downloadModels", {})
    row = entries(backend)[0]
    assert row["action"] == "downloadModels" and "disk space" in row["message"]

    backend.storage.set_setting("clipsFolder", str(backend.storage.data_dir / "gone"))
    backend.coordinator.tick()
    backend.coordinator.tick()
    row = entries(backend)[0]
    assert (row["code"], row["count"], row["action"]) == ("folder_unavailable", 1, "chooseFolder")
    for _ in range(3):
        backend._background_event("backendError", {"code": "OSError", "message": "disk"})
    assert [e["count"] for e in entries(backend) if e["code"] == "check_failed"] == [1]


def model(monkeypatch, *outputs):
    answers = iter(outputs)
    monkeypatch.setitem(sys.modules, "mlx_vlm", SimpleNamespace(
        load=lambda path: (object(), object()), generate=lambda *args, **kwargs: next(answers)))
    monkeypatch.setitem(sys.modules, "mlx_vlm.utils", SimpleNamespace(load_config=lambda path: {}))
    monkeypatch.setitem(sys.modules, "mlx_vlm.prompt_utils", SimpleNamespace(
        apply_chat_template=lambda *args, **kwargs: args[2]))
    monkeypatch.setitem(sys.modules, "mlx.core", SimpleNamespace(get_active_memory=lambda: 5_000_000_000, clear_cache=int))
    return MLXVisionProvider("weights")


def answer(text, tokens=40, finish="stop"):
    return SimpleNamespace(text=text, generation_tokens=tokens, finish_reason=finish)


def test_model_reports_become_entries(backend, monkeypatch):
    good = '{"game":"Valorant"}'
    vision = model(monkeypatch, answer(good), answer("junk"), answer(good), answer(f"{PLAYER} said"), answer("junk"),
                   answer('{"game":"Valorant","tags":["a', 320, "length"), answer(good))
    vision_id = MLXVisionProvider("weights").identity
    backend.provider_factory = lambda: (vision, FakeTranscriptionProvider(), FakeEmbeddingProvider())
    backend.providers()
    backend.log.attach({"id": 1, "filename": "a.mp4"})
    results = [vision.analyze([], "p") for _ in range(4)]
    assert [r.game for r in results] == ["Valorant", "Valorant", "Unknown", "Valorant"]
    assert vision.identity == vision_id
    backend.log.attach(None)
    backend.dispatch("unloadModels", {})
    rows = entries(backend)
    assert [row["code"] for row in rows] == ["model_unloaded", "model_output_cut_off", "model_output_ignored",
                                             "model_output_repaired", "model_loaded"]
    assert [row["level"] for row in rows] == ["info", "warning", "warning", "info", "info"]
    assert all(row["filename"] == "a.mp4" for row in rows[1:4])
    assert "5.0 GB" in rows[-1]["detail"] and " s " in rows[-1]["detail"]
    assert "320 tokens" in rows[1]["detail"]
    assert "Qwen3.5 9B 4-bit" in rows[-1]["detail"] and "/" not in rows[-1]["detail"]
    assert PLAYER not in json.dumps(rows)


def test_provider_hook_defaults_to_nothing_and_cannot_break_a_model(monkeypatch):
    vision = model(monkeypatch, answer('{"game":"A"}'), answer("x"), answer("x"))
    assert vision.analyze([], "p").game == "A"
    vision.on_event = lambda kind, **facts: 1 / 0
    assert vision.analyze([], "p").raw.startswith("[unparsed-model-output]")


def test_older_client_requests_still_work(backend):
    add_clip(backend)
    backend.dispatch("processQueueNow", {})
    row = backend.dispatch("listJobs", {"states": ["complete"]})[0]
    assert {"id", "clip_id", "state", "attempt_count", "error_code", "error_message", "pipeline_version",
            "created_at", "updated_at", "filepath", "filename"} <= set(row)
    assert backend.dispatch("listJobs", {"states": ["queued"]}) == []
    folder = backend.dispatch("createFolder", {"name": "Mine"})
    assert {"id", "name", "position", "created_at", "updated_at", "clip_count"} <= set(folder)
    assert backend.dispatch("deleteFolder", {"folderId": folder["id"]}) == {"deleted": True, "folderId": folder["id"]}
    assert json.dumps(backend.dispatch("listFolders", {})) and row["state"] == JobState.COMPLETE.value
