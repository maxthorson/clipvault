"""Results from the test models must never pass for real ones, and a library that holds them repairs itself."""
from pathlib import Path

import pytest

from clipvault.domain import ClipEvidence, JobState, ProviderIdentity, Transcript
from clipvault.providers.fake import FakeEmbeddingProvider
from clipvault.server import Backend, fake_provider_factory, open_backend
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia

PLACEHOLDER = "transcript for track-0"


class RealVision:
    identity = ProviderIdentity("mlx-vlm", "real-vision")

    def __init__(self):
        self.calls = 0

    def analyze(self, images, prompt):
        self.calls += 1
        return ClipEvidence(scene="a rooftop fight", tags=["combat"])


class RealSpeech:
    identity = ProviderIdentity("mlx-whisper", "real-speech")

    def __init__(self):
        self.calls = 0

    def transcribe(self, audio, language="en"):
        self.calls += 1
        text = " push left now" if audio.stem.endswith("0") else ""
        return Transcript(text, language, [{"start": 1, "end": 2, "text": text}] if text else [])


class RealSearch(FakeEmbeddingProvider):
    identity = ProviderIdentity("mlx-embedding-models", "real-search")

    def __init__(self):
        super().__init__(16)


def real():
    models = RealVision(), RealSpeech(), RealSearch()
    return models, lambda: models


def open_library(tmp_path, factory):
    backend = Backend(Storage(tmp_path / "data"), factory)
    backend.media = FakeMedia()
    return backend


def add(backend, name="VALORANT__2026-09-20__12-00-00.mp4"):
    path = backend.storage.data_dir.parent / name
    path.write_bytes(name.encode())
    return path, *backend.storage.discover_clip(path, "print-" + name)[:2]


def job(backend, job_id):
    return backend.storage.get_job(job_id)["state"]


def test_a_library_made_with_test_models_is_analyzed_again(tmp_path: Path):
    fake = open_library(tmp_path, fake_provider_factory)
    _, clip, job_id = add(fake)
    fake.dispatch("processQueueNow", {})
    assert PLACEHOLDER in fake.storage.get_clip(clip)["transcript"]

    models, factory = real()
    backend = open_library(tmp_path, factory)
    detail = backend.dispatch("getClip", {"clipId": clip})
    assert "transcript for" not in detail["transcript"] + detail["summary"]
    assert detail["transcript_segments"] == []
    assert not backend.dispatch("search", {"query": '"transcript for track"'})
    assert job(backend, job_id) == JobState.QUEUED

    backend.dispatch("processQueueNow", {})
    detail = backend.dispatch("getClip", {"clipId": clip})
    assert job(backend, job_id) == JobState.COMPLETE
    assert detail["transcript"] == "push left now"
    assert [v["text"] for v in detail["transcript_segments"]] == ["push left now"]
    assert {len(vector) for _, vector in backend.storage.embeddings()} == {16}


def test_what_the_person_made_stays(tmp_path: Path):
    fake = open_library(tmp_path, fake_provider_factory)
    path, clip, job_id = add(fake)
    fake.dispatch("processQueueNow", {})
    folder = fake.dispatch("createFolder", {"name": "Best"})["id"]
    fake.dispatch("assignClipToFolder", {"clipId": clip, "folderId": folder})
    fake.dispatch("setFavorite", {"clipId": clip, "favorite": True})

    def mine(storage):
        with storage.connect() as db:
            return ([tuple(row) for row in db.execute("SELECT folder_id,clip_id FROM clip_folders ORDER BY 1")],
                    [tuple(row) for row in db.execute("SELECT id,name FROM folders ORDER BY 1")],
                    storage.get_clip(clip)["filename"], path.read_bytes())

    before = mine(fake.storage)
    models, factory = real()
    backend = open_library(tmp_path, factory)
    assert mine(backend.storage) == before
    backend.dispatch("processQueueNow", {})
    assert mine(backend.storage) == before
    said = [e for e in backend.log.entries()["entries"] if e["code"] == "test_results_removed"]
    assert len(said) == 1 and "1 clip " in said[0]["message"] and said[0]["action"] == "rescan"

    # Opening it again changes nothing and says nothing.
    calls = [model.calls for model in models[:2]]
    again = open_library(tmp_path, factory)
    assert job(again, job_id) == JobState.COMPLETE
    again.dispatch("processQueueNow", {})
    assert [model.calls for model in models[:2]] == calls
    assert len([e for e in again.log.entries()["entries"] if e["code"] == "test_results_removed"]) == 1


def test_real_results_under_made_up_ones_come_back(tmp_path: Path):
    models, factory = real()
    backend = open_library(tmp_path, factory)
    _, clip, job_id = add(backend)
    backend.dispatch("processQueueNow", {})
    calls = [model.calls for model in models[:2]]
    # Before the rule, nothing stopped a developer's command from doing this.
    fake = open_library(tmp_path, fake_provider_factory)
    fake.dispatch("processJobs", {"jobIds": [job_id]})
    assert PLACEHOLDER in fake.storage.get_clip(clip)["transcript"]
    backend = open_library(tmp_path, factory)
    backend.dispatch("processQueueNow", {})
    assert backend.storage.get_clip(clip)["transcript"] == "push left now"
    assert backend.storage.list_tag_assignments(clip, backend.taxonomy(None).version)
    assert [model.calls for model in models[:2]] == calls


def test_a_clip_on_a_disconnected_drive_waits_for_it(tmp_path: Path):
    fake = open_library(tmp_path, fake_provider_factory)
    path, clip, job_id = add(fake)
    fake.dispatch("processQueueNow", {})
    away = path.rename(tmp_path / "away")
    _, factory = real()
    backend = open_library(tmp_path, factory)
    backend.dispatch("processQueueNow", {})
    assert job(backend, job_id) == JobState.UNAVAILABLE
    backend = open_library(tmp_path, factory)
    backend.dispatch("processQueueNow", {})
    assert job(backend, job_id) == JobState.UNAVAILABLE
    assert backend.dispatch("getClip", {"clipId": clip})["transcript_status"] == "pending"
    away.rename(path)
    backend.dispatch("processQueueNow", {})
    assert backend.storage.get_clip(clip)["transcript"] == "push left now"


@pytest.fixture
def test_mode(monkeypatch, tmp_path):
    monkeypatch.setenv("CLIPVAULT_FAKE_PROVIDERS", "1")
    monkeypatch.setattr(Path, "home", lambda: tmp_path / "home")


def codes(backend):
    return [entry["code"] for entry in backend.log.entries()["entries"]]


def test_a_temporary_library_can_use_test_models_every_time(test_mode, tmp_path: Path):
    backend = open_backend(tmp_path / "data")
    add(backend)
    backend.media = FakeMedia()
    backend.dispatch("processQueueNow", {})
    backend = open_backend(tmp_path / "data")
    assert backend.test_models and "test_models" in codes(backend)
    assert backend.dispatch("handshake", {})["testModels"] is True
    assert backend.dispatch("getSystemStatus", {})["testModels"] is True


@pytest.mark.parametrize("name", ["Clipvault", "ClipVault"])
def test_the_apps_own_library_never_uses_test_models(test_mode, tmp_path: Path, capsys, name):
    backend = open_backend(tmp_path / "home" / "Library" / "Application Support" / name)
    assert not backend.test_models and "test_models_refused" in codes(backend)
    assert backend.dispatch("handshake", {})["testModels"] is False
    assert "ignored" in capsys.readouterr().err


@pytest.mark.parametrize("analyzed", [True, False])
def test_a_real_library_elsewhere_never_uses_test_models(test_mode, tmp_path: Path, analyzed):
    _, factory = real()
    backend = open_library(tmp_path, factory)
    add(backend)
    if analyzed:
        backend.dispatch("processQueueNow", {})
        backend.storage.set_setting("testModels", True)
    assert not open_backend(tmp_path / "data").test_models


def test_a_repaired_library_is_real_from_then_on(test_mode, tmp_path: Path):
    add(open_backend(tmp_path / "data"))
    _, factory = real()
    open_library(tmp_path, factory)
    assert not open_backend(tmp_path / "data").test_models
