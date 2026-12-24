from pathlib import Path

import pytest

from clipvault import games, hud
from clipvault.domain import ClipEvidence, ProbeResult
from clipvault.fingerprint import fingerprint_file
from clipvault.media import FFmpegMedia
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.storage import Storage

FRAMES = list(range(30))


class Reader:
    def __init__(self, *names):
        self.names, self.calls = list(names), 0

    def analyze(self, paths, prompt):
        self.calls += 1
        return ClipEvidence(game=self.names.pop(0) if self.names else "Unknown")


def identify(filename="", recorded="", answers=(), text=(), monkeypatch=None):
    if monkeypatch:
        monkeypatch.setattr(games, "_read_pages", lambda paths: [list(text)] if paths else [])
    reader = Reader(*answers)
    name = f"{filename or 'DESKTOPCAPTURE'}__2026-01-04__10-20-30.mp4"
    found = games.identify(name, {"game": recorded}, FRAMES, reader, stills=list if text else None)
    return found["game"], found["source"], reader.calls


@pytest.mark.parametrize("raw,title", [
    ("No Man'S Sky", "No Man's Sky"), ("No-Mans-Sky", "No Man's Sky"), ("no man's sky.exe", "No Man's Sky"),
    ("ASSASSIN'S CREED", "Assassin's Creed"), ("VALORANT", "Valorant"), ("Peak", "PEAK"),
    ("javaw.exe", ""), ("DESKTOPCAPTURE", ""), ("moments.desktopModeGameName", ""), ("Unknown", ""),
])
def test_titles_have_one_spelling(raw, title):
    assert games.canonical(raw) == title


def test_a_label_can_add_an_edition_to_a_series():
    assert games.same("Forza Horizon 6", "Forza Horizon")
    assert games.same("Overwatch 2", "Overwatch")
    assert games.same("No Man's Sky", "No Man'S Sky")
    assert not games.same("PEAK", "Peaky Blinders")
    assert not games.same("Overwatch", "") and not games.same("", "Overwatch")


@pytest.mark.parametrize("filename,recorded,title,source", [
    ("Forza-Horizon-6", "Forza Horizon 6", "Forza Horizon 6", "recorder"),
    ("Brand-New-Game", "Brand New Game", "Brand New Game", "recorder"),
    ("Overwatch", "", "Overwatch", "filename"),
    ("Among-Us", "", "Among Us", "filename"),
])
def test_a_label_costs_one_look_whatever_the_game(filename, recorded, title, source):
    for seen in (title, "Unknown"):
        assert identify(filename, recorded, [seen] * 3) == (title, source, 1)


def test_an_unlabelled_capture_needs_two_looks_that_agree(monkeypatch):
    for name, recorded in (("DESKTOPCAPTURE", "moments.desktopModeGameName"), ("javaw", "javaw"), ("Unknown", "")):
        assert identify(name, recorded, ["Valorant"] * 3) == ("Valorant", "vision", 2)
    assert identify("Holiday-Slideshow", monkeypatch=monkeypatch)[0] == "Unknown"


@pytest.mark.parametrize("label", ["Overwatch", "Brand New Game", "Roblox"])
def test_a_wrong_label_falls_only_to_the_picture_and_its_text(monkeypatch, label):
    """The same for every game, so that no label is easier to overrule than another."""
    def read(answers, text):
        return identify(label.replace(" ", "-"), label, answers, text, monkeypatch)
    assert read(["Valorant"] * 3, ["SPIKE PLANTED"]) == ("Valorant", "vision + screen text", 3)
    assert read(["Obscure Orchard"] * 3, ["OBSCURE ORCHARD"])[:2] == ("Obscure Orchard", "vision + screen text")
    kept = (label, "recorder", 3)
    assert read(["Valorant"] * 3, []) == kept
    assert read(["Valorant"] * 3, ["VICTORY ROYALE"]) == kept
    assert read(["Valorant", "Fortnite", "Valorant"], ["SPIKE PLANTED"]) == kept


def test_recorder_and_file_that_disagree_are_settled_by_the_picture():
    assert identify("Fortnite", "Valorant", ["Fortnite"])[:2] == ("Fortnite", "vision")
    assert identify("Fortnite", "Valorant", ["Valorant"])[:2] == ("Valorant", "vision")


def test_nothing_in_the_program_was_learned_from_a_library():
    """Only drawings of fixed lettering, map pictures and place names ship with the program."""
    folder = Path(games.__file__).parent
    assert {path.name for path in folder.iterdir() if path.suffix in {".npz", ".npy", ".json", ".pkl", ".csv"}} == {
        "map_context.json", "minimap_features.npz", "places.json", "score_digits.npz"}


def test_older_results_are_made_again(tmp_path, monkeypatch):
    db = Storage(tmp_path / "data")
    path = tmp_path / "Valorant__2026-01-04__10-20-30.mp4"
    path.write_bytes(b"clip")
    fingerprint = fingerprint_file(path)
    clip_id, job, _ = db.discover_clip(path, fingerprint)
    monkeypatch.setattr(FFmpegMedia, "probe", lambda *args: ProbeResult(3, 0, {"game": "VALORANT"}))
    monkeypatch.setattr(FFmpegMedia, "extract_frames", lambda self, *args: [tmp_path / "x"] * 12)
    monkeypatch.setattr(FFmpegMedia, "extract_thumbnail", lambda self, path, thumb, duration: thumb)
    monkeypatch.setattr(hud, "ocr_path", lambda: "")
    vision, calls = FakeVisionProvider(), []
    analyze = vision.analyze
    monkeypatch.setattr(vision, "analyze", lambda *args: calls.append(args[1] == games.IDENTIFY) or analyze(*args))

    def run():
        calls.clear()
        engine = IndexEngine(db, FFmpegMedia(), vision, FakeTranscriptionProvider(), FakeEmbeddingProvider())
        assert engine.run_job(job)["state"] == "complete"
        return any(calls)

    assert run() and not run()
    db.put_artifact(clip_id, "game-identification", fingerprint, vision.identity,
                    {"game": "Overwatch", "family": "shooter", "source": "layout"},
                    prompt_version=f"game-id-v4:{path.name}:512")
    assert run() and db.get_clip_detail(clip_id)["game"] == "Valorant"
