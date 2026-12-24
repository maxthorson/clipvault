import numpy as np
import pytest
from PIL import Image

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


def identify(monkeypatch, filename="", recorded="", layout="", answers=(), previous=None):
    monkeypatch.setattr(games, "visual_vote", lambda frames: layout)
    reader = Reader(*answers)
    name = f"{filename or 'DESKTOPCAPTURE'}__2026-01-04__10-20-30.mp4"
    found = games.identify(name, {"game": recorded}, FRAMES, reader, previous=previous)
    return found["game"], found["source"], reader.calls


@pytest.mark.parametrize("raw,title", [
    ("No Man'S Sky", "No Man's Sky"), ("No-Mans-Sky", "No Man's Sky"), ("no man's sky.exe", "No Man's Sky"),
    ("ASSASSIN'S CREED", "Assassin's Creed"), ("VALORANT", "Valorant"), ("Peak", "PEAK"),
    ("javaw.exe", ""), ("DESKTOPCAPTURE", ""), ("moments.desktopModeGameName", ""), ("Unknown", ""),
])
def test_titles_have_one_spelling(raw, title):
    assert games.canonical(raw) == title


def test_layout_names_a_series_and_the_label_an_edition():
    assert games.same("Forza Horizon 6", "Forza Horizon")
    assert games.same("Overwatch 2", "Overwatch")
    assert games.same("No Man's Sky", "No Man'S Sky")
    assert not games.same("PEAK", "Peaky Blinders")
    assert not games.same("Overwatch", "") and not games.same("", "Overwatch")


def test_agreement_needs_no_model(monkeypatch):
    assert identify(monkeypatch, "Forza-Horizon-6", "Forza Horizon 6", "Forza Horizon") == (
        "Forza Horizon 6", "recorder + layout", 0)
    assert identify(monkeypatch, "No-Mans-Sky", "No Man's Sky", "No Man's Sky")[2] == 0
    assert identify(monkeypatch, "Overwatch", "", "Overwatch") == ("Overwatch", "filename + layout", 0)
    # The recorder kept the last game. The filename and the picture agree.
    assert identify(monkeypatch, "Fortnite", "Valorant", "Fortnite") == ("Fortnite", "filename + layout", 0)


def test_generic_capture_uses_layout_without_the_model(monkeypatch):
    for name, recorded in (("DESKTOPCAPTURE", "moments.desktopModeGameName"), ("javaw", "javaw"), ("Unknown", "")):
        assert identify(monkeypatch, name, recorded, "Valorant", ["Overwatch"] * 3) == ("Valorant", "layout", 0)


def test_label_stands_when_layout_abstains(monkeypatch):
    assert identify(monkeypatch, "Vein", "Vein") == ("Vein", "recorder", 0)
    # A learned game does not need the model just because its genre is general.
    assert identify(monkeypatch, "Among-Us") == ("Among Us", "filename", 0)
    assert identify(monkeypatch, "Holiday-Slideshow")[0::2] == ("Unknown", 3)


def test_two_visual_readings_overrule_a_wrong_label(monkeypatch):
    # Recorder and filename have one origin, so together they are one witness.
    assert identify(monkeypatch, "Overwatch", "Overwatch", "Valorant", ["Valorant"] * 3) == (
        "Valorant", "vision + layout", 2)
    assert identify(monkeypatch, "Overwatch", "Overwatch", "Valorant", ["Overwatch 2"] * 3) == (
        "Overwatch", "vision + label", 2)


def test_unsupported_conflict_is_unknown_only_for_a_learned_game(monkeypatch):
    assert identify(monkeypatch, "Roblox", "", "Minecraft") == ("Unknown", "conflict", 3)
    assert identify(monkeypatch, "Overwatch", "Overwatch", "Valorant", ["Valorant", "Overwatch"])[0] == "Unknown"
    # An unfamiliar game can look like a learned one. Keep its label.
    assert identify(monkeypatch, "Brand-New-Game", "Brand New Game", "Fortnite") == ("Brand New Game", "recorder", 3)


def test_earlier_model_answer_is_reused_unless_the_layout_now_votes(monkeypatch):
    before = {"game": "Overwatch", "source": "vision", "layout": ""}
    assert identify(monkeypatch, previous=before) == ("Overwatch", "vision", 0)
    assert identify(monkeypatch, layout="Valorant", previous=before) == ("Valorant", "layout", 0)
    assert identify(monkeypatch, previous={"game": "Unknown", "source": "unresolved"}) == ("Unknown", "unresolved", 3)


def clip(folder, count=15, hud=(), level=90, seed=0):
    """A moving noisy scene with an optional set of fixed interface boxes."""
    folder.mkdir()
    noise = np.random.default_rng(seed)
    paths = []
    for n in range(count):
        frame = np.clip(noise.normal(level, level/3, (18, 32)), 0, 255).astype("uint8")
        frame = np.asarray(Image.fromarray(frame).resize((512, 288))).copy()
        for x, y, w, h in hud:
            frame[y:y+h, x:x+w] = 250
        paths.append(folder / f"{n:03d}.png")
        Image.fromarray(frame).save(paths[-1])
    return paths


def test_feature_keeps_the_interface_and_drops_the_scene(tmp_path):
    box = [(20, 20, 60, 40)]
    quiet = games.feature(clip(tmp_path / "scene"))[0].reshape(2, 36, 64)
    with_hud = games.feature(clip(tmp_path / "hud", hud=box))[0].reshape(2, 36, 64)
    edge = with_hud.sum(axis=0)[2:8, 2:10].max()
    assert edge > 3 * quiet.max()
    assert abs(with_hud[:, 20:, 30:] - quiet[:, 20:, 30:]).max() < .01


def test_vote_needs_agreement_and_its_own_threshold(tmp_path, monkeypatch):
    left, right = [(10, 10, 80, 50)], [(400, 220, 90, 40)]
    a, b = (games.feature(clip(tmp_path / n, hud=h, seed=s))
            for n, h, s in (("a", left, 1), ("b", right, 2)))
    mean = (a[0] + b[0]) / 2
    unit = (a[0] - mean) / np.linalg.norm(a[0] - mean)
    model = dict(mean=mean, weights=np.stack((unit, -unit)), labels=np.array(["Left", "Right"]))
    paths = clip(tmp_path / "c", hud=left, seed=3)
    top, score = games.decide(games.feature(paths), model)
    assert top == 0 and score > 0
    # The whole clip leans left, but two of its three parts do not.
    assert games.decide(np.stack((a[0], a[1], b[2], b[3])), model) is None
    assert games.decide(np.zeros_like(a), model) is None
    for limit, vote in ((score - .01, "Left"), (score + .01, "")):
        monkeypatch.setattr(games, "_layouts", lambda: model | {"thresholds": np.array([limit, 0.])})
        assert games.visual_vote(paths) == vote


def test_shipped_layouts_abstain_without_evidence(tmp_path):
    model = games._layouts()
    names = [str(n) for n in model["labels"]]
    assert all(not n or games.canonical(n) == n for n in names)
    assert len(model["thresholds"]) == len(names) == len(model["weights"])
    votes = {n for n, limit in zip(names, model["thresholds"]) if limit < 99}
    assert {"Valorant", "Fortnite", "Minecraft", "Overwatch"} <= votes
    assert "" not in votes and "Balatro" not in votes
    assert games.visual_vote(clip(tmp_path / "noise")) == ""
    assert games.visual_vote(clip(tmp_path / "black", level=0)) == ""
    assert games.visual_vote(clip(tmp_path / "box", hud=[(150, 100, 200, 90)])) == ""
    assert games.visual_vote(clip(tmp_path / "short", count=5)) == ""
    assert games.visual_vote([]) == ""


@pytest.mark.parametrize("payload,extracts", [
    ({"game": "Valorant", "family": "shooter", "source": "recorder + layout", "layout": "Valorant"}, 0),
    ({"game": "Valorant", "family": "shooter", "source": "recorder", "layout": ""}, 1),
])
def test_version_change_keeps_cached_vision(tmp_path, monkeypatch, payload, extracts):
    db = Storage(tmp_path / "data")
    path = tmp_path / "Valorant__2026-01-04__10-20-30.mp4"
    path.write_bytes(b"clip")
    fingerprint = fingerprint_file(path)
    clip_id, job, _ = db.discover_clip(path, fingerprint)
    runs = []
    monkeypatch.setattr(FFmpegMedia, "probe",
                        lambda *args: ProbeResult(3, 0, {"game": "VALORANT"}))
    monkeypatch.setattr(FFmpegMedia, "extract_frames",
                        lambda self, *args: runs.append(self.frame_width) or [tmp_path / "x"] * 12)
    monkeypatch.setattr(FFmpegMedia, "extract_thumbnail", lambda self, path, thumb, duration: thumb)
    monkeypatch.setattr(hud, "ocr_path", lambda: "")
    monkeypatch.setattr(games, "visual_vote", lambda paths: "Valorant")
    vision = FakeVisionProvider()
    calls = []
    analyze = vision.analyze
    monkeypatch.setattr(vision, "analyze", lambda *args: calls.append(1) or analyze(*args))

    def run():
        engine = IndexEngine(db, FFmpegMedia(), vision, FakeTranscriptionProvider(), FakeEmbeddingProvider())
        assert engine.run_job(job)["state"] == "complete"

    run()
    assert calls
    # Rewrite the identification as an older build stored it, then upgrade.
    db.put_artifact(clip_id, "game-identification", fingerprint, vision.identity, payload,
                    prompt_version=f"game-id-v2:{path.name}:512")
    runs.clear()
    calls.clear()
    run()
    assert len(runs) == extracts and not calls
    assert db.get_clip_detail(clip_id)["game"] == "Valorant"
