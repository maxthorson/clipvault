"""Clips whose name does not hold the game, from a real video to the finished clip.

The videos are generated and the vision answers are scripted, so these tests show
how evidence is combined. They say nothing about how often a real model is right.
Run this file as a script to print the table. It also runs with older engines.
"""
import shutil
import subprocess
import sys
import tempfile
from functools import lru_cache
from pathlib import Path

import numpy as np
import pytest
from PIL import Image, ImageDraw, ImageFont

from clipvault import games, hud
from clipvault.domain import ClipEvidence
from clipvault.domain import ProviderIdentity
from clipvault.fingerprint import fingerprint_file
from clipvault.media import FFmpegMedia, MediaError
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.server import Backend
from clipvault.storage import Storage

try:
    from clipvault import game_names
except ImportError:
    game_names = None  # An older engine, for the table only.

pytestmark = pytest.mark.skipif(not (shutil.which("ffmpeg") and shutil.which("tesseract")),
                                reason="needs ffmpeg and tesseract")

NAME = "Desktop 2026-01-04 10-20-30.mp4"
U = "Unknown"
SPIKE, CHROME = "SPIKE PLANTED", "Cool page - Google Chrome"
# what it shows: file name, lettering, answers to the looks, answers about the parts, expected, extra looks
CASES = {
    "one game, two spellings": (NAME, "", ["Fortnite Battle Royale", "Fortnite", U], U, "Fortnite", -1),
    "editions disagree, series agrees": (NAME, "", ["Forza Horizon 4", U, "Forza Horizon 5", "Forza Horizon 3"], U,
                                         "Forza Horizon", 1),
    "one answer and a notice only that game prints": (NAME, SPIKE, ["Valorant", U, U], U, "Valorant", 0),
    "one answer and the title in the menu": (NAME, "ROCKET LEAGUE", [U, "Rocket League", U], U, "Rocket League", 0),
    "one answer and the file name": ("valorant ace with friends.mp4", "", [U, "VALORANT"], U, "Valorant", -1),
    "larger pictures settle a weak start": (NAME, "", [U, "Palworld", U, "Palworld", "Palworld"], U, "Palworld", 2),
    "only the parts of the clip name it": (NAME, "", [U] * 6, "Palworld", "Palworld", 3),
    "one lone guess": (NAME, "", [U, "Rust", U], U, U, 3),
    "one lone guess, also about a part": (NAME, "", [U, "Rust", U], ["Rust", U, U, U], U, 3),
    "a different guess each time": (NAME, "", ["Rust", "DayZ", "Scum", "Vein", "Arma 3", "Tarkov"],
                                    ["Rust", "DayZ", "Scum", "Vein", "Rust"], U, 3),
    "the screen contradicts the guess": (NAME, SPIKE, [U, "Overwatch", U, "Overwatch", "Overwatch", U], "Overwatch", U, 3),
    "a genre instead of a title": (NAME, "", ["First-person shooter"] * 6, "First-person shooter", U, 3),
    "two games in one clip": (NAME, "", ["Rust", "Minecraft", U, "Rust", "Minecraft", U], ["Rust", "Rust", "Minecraft",
                                                                                          "Minecraft"], U, 3),
    "a browser showing a game's name": (NAME, CHROME + "|ROCKET LEAGUE", [U, U, U, "Rocket League"], U, U, 0),
    "not a game": (NAME, "", ["None", "Not a game", U] * 2, U, U, 3),
    "labelled clip": ("Valorant__2026-01-04__10-20-30.mp4", "", ["Overwatch"] * 6, "Overwatch", "Valorant", -3),
    "known limit: always the same wrong answer": (NAME, "", ["Call of Duty"] * 6, "Call of Duty", "Call of Duty", -1),
}


VIDEOS = tempfile.TemporaryDirectory()


class Ears(FakeTranscriptionProvider):
    identity = ProviderIdentity("scripted", "ears")


class Words(FakeEmbeddingProvider):
    identity = ProviderIdentity("scripted", "words")


class Eyes(FakeVisionProvider):
    # A real engine throws away whatever the "fake" provider made.
    identity = ProviderIdentity("scripted", "eyes")

    def __init__(self, looks, parts):
        self.looks, self.parts = list(looks), [parts] if isinstance(parts, str) else list(parts)
        self.asked, self.segments, self.widths = 0, 0, []

    def analyze(self, images, prompt):
        with Image.open(images[0]) as image:
            self.widths.append(image.width)
        if prompt == games.IDENTIFY:
            self.asked += 1
            return ClipEvidence(game=self.looks.pop(0) if self.looks else U)
        self.segments += 1
        # A model told that the game is unknown, and to use only that value, says Unknown.
        told = "do not substitute" in prompt
        return ClipEvidence(game=U if told else self.parts[(self.segments - 1) % len(self.parts)])


@lru_cache
def video(lettering="", seconds=12, black=0, still=False):
    """A moving noisy scene with fixed lettering, after some black seconds."""
    path = Path(tempfile.mkdtemp(dir=VIDEOS.name)) / "clip.mp4"
    face = ImageFont.load_default(44)
    with tempfile.TemporaryDirectory() as folder:
        for n in range(seconds * 2):
            noise = np.random.default_rng(1 if still else n).normal(90, 35, (18, 32, 3)).clip(0, 255).astype("uint8")
            frame = Image.fromarray(noise).resize((1280, 720), Image.BICUBIC)
            for row, line in enumerate(lettering.split("|")):
                ImageDraw.Draw(frame).text((420, 60 + 90 * row), line, font=face, fill="white")
            if n < black * 2:
                frame = Image.new("RGB", (1280, 720))
            frame.save(f"{folder}/{n:03d}.jpg", quality=95)
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-framerate", "2", "-i", f"{folder}/%03d.jpg",
                        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-r", "10", str(path)], check=True)
    return path


def index(folder, name, looks, parts, eyes=Eyes, **scene):
    # These clips have no HUD to read. games.py does its own reading.
    hud.ocr_path = lambda: ""
    folder.mkdir(parents=True, exist_ok=True)
    db = Storage(folder / "data")
    path = Path(shutil.copy(video(**scene), folder / name))
    clip_id, job, _ = db.discover_clip(path, fingerprint_file(path))
    model = eyes(looks, parts)
    engine = IndexEngine(db, FFmpegMedia(), model, Ears(), Words())
    done = engine.run_job(job)
    assert done["state"] == "complete", done["error_message"]
    return db, clip_id, job, model, engine


def outcome(folder, case):
    name, lettering, looks, parts, *_ = CASES[case]
    db, clip_id, _, model, _ = index(folder, name, looks, parts, lettering=lettering)
    clip = db.get_clip_detail(clip_id)
    return clip["game"], clip["game_source"], model


@pytest.fixture(autouse=True)
def no_hud(monkeypatch):
    monkeypatch.setattr(hud, "ocr_path", hud.ocr_path)  # Put back after index() changes it.


@pytest.mark.parametrize("case", CASES)
def test_table(tmp_path, case):
    *_, expected, extra = CASES[case]
    game, source, model = outcome(tmp_path, case)
    assert (game, model.asked) == (expected, 3 + extra), source
    assert model.segments == 4 and max(model.widths) <= games.CLOSE_WIDTH


class Watching(Eyes):
    """Names the game only if most of the pictures show something."""
    def analyze(self, images, prompt):
        found = super().analyze(images, prompt)
        shown = [np.asarray(Image.open(path).convert("L")).std() > 5 for path in images]
        return ClipEvidence(game="Palworld") if prompt == games.IDENTIFY and sum(shown) * 2 > len(shown) else found


def test_black_frames_take_no_looks(tmp_path):
    db, clip_id, _, model, _ = index(tmp_path, NAME, [], U, Watching, seconds=12, black=8)
    assert (db.get_clip(clip_id)["game"], model.asked) == ("Palworld", 2)


def test_an_entirely_black_clip_asks_nothing(tmp_path):
    db, clip_id, _, model, _ = index(tmp_path, NAME, ["Rust"] * 6, U, black=12)
    assert (db.get_clip(clip_id)["game"], model.asked) == (U, 0)


def test_a_picture_that_stands_still_is_one_witness(tmp_path):
    db, clip_id, _, model, _ = index(tmp_path, NAME, ["Rust"] * 6, "Rust", still=True)
    assert (db.get_clip(clip_id)["game"], model.asked) == (U, 1)


def test_results_are_kept_on_the_next_run(tmp_path):
    db, clip_id, job, model, engine = index(tmp_path, NAME, [U] * 6, "Palworld")
    before = model.asked, model.segments
    assert db.get_artifact(clip_id, "game-identification")["payload"]["game"] == U
    assert engine.run_job(job)["state"] == "complete"
    assert (model.asked, model.segments) == before
    clip = db.get_clip_detail(clip_id)
    assert (clip["game"], clip["game_source"]) == ("Palworld", "vision, whole clip")


def age(db, clip_id, model, payload, version="game-id-v3"):
    """Rewrite a finished clip as the previous version left it."""
    clip = db.get_clip(clip_id)
    db.put_artifact(clip_id, "game-identification", clip["fingerprint"], model.identity, payload,
                    prompt_version=f"{version}:{clip['filename']}:512")


def test_a_known_game_from_the_previous_version_is_not_looked_at_again(tmp_path, monkeypatch):
    db, clip_id, job, model, engine = index(tmp_path, NAME, ["Rust"] * 2, U)
    age(db, clip_id, model, {"game": "Rust", "family": "general", "source": "vision", "layout": ""})
    monkeypatch.setattr(FFmpegMedia, "extract_frames", None)
    before = model.asked, model.segments
    assert engine.run_job(job)["state"] == "complete"
    assert (model.asked, model.segments) == before and db.get_clip(clip_id)["game"] == "Rust"


def test_an_unknown_game_is_looked_at_once_more(tmp_path):
    db, clip_id, job, model, engine = index(tmp_path, NAME, [], U)
    vision = db.get_artifact(clip_id, "vision")
    clip = db.get_clip(clip_id)
    # The previous version asked about the parts under another checkpoint.
    db.put_artifact(clip_id, "vision", clip["fingerprint"], model.identity, vision["payload"],
                    prompt_version=vision["prompt_version"].removesuffix("|naming"))
    assert db.unidentified_jobs(games.VERSION) == []
    age(db, clip_id, model, {"game": U, "family": "general", "source": "unresolved", "layout": ""})
    assert db.unidentified_jobs(games.VERSION) == [job]

    backend = Backend(db, lambda: (model, Ears(), Words()))
    model.asked = model.segments = 0
    assert db.list_clips()[0]["state"] == "complete"  # It stays in the library until its turn.
    done = backend.process_queue({})
    assert [j["id"] for j in done["jobs"]] == [job] and db.get_clip(clip_id)["game"] == U
    assert (model.asked, model.segments) == (6, 0)  # Its parts are not watched again.
    assert backend.process_queue({}) == {"started": True, "jobs": []}

    # With an answer this time, the clip gets its game.
    age(db, clip_id, model, {"game": U, "family": "general", "source": "unresolved", "layout": ""})
    model.looks = ["Rust", "Rust"]
    backend.process_queue({})
    assert db.get_clip(clip_id)["game"] == "Rust"
    assert [clip["id"] for clip in backend.search({"query": "Rust"})] == [clip_id]

    age(db, clip_id, model, {"game": "Rust", "source": "vision"})
    assert db.unidentified_jobs(games.VERSION) == []


def test_a_clip_that_is_away_is_left_in_the_library(tmp_path):
    db, clip_id, _, model, _ = index(tmp_path, NAME, [], U)
    age(db, clip_id, model, {"game": U, "source": "unresolved"})
    Path(db.get_clip(clip_id)["filepath"]).unlink()
    assert db.unidentified_jobs(games.VERSION) == []


def test_unreadable_large_frames_leave_the_game_unknown(tmp_path, monkeypatch):
    def broken(*args):
        raise MediaError("no")
    monkeypatch.setattr(FFmpegMedia, "extract_stills", broken)
    db, clip_id, _, model, _ = index(tmp_path, NAME, [U, "Rust", U], U)
    assert (db.get_clip(clip_id)["game"], model.asked) == (U, 3)


def test_the_label_and_the_layout_disagree_until_the_screen_decides(tmp_path, monkeypatch):
    monkeypatch.setattr(games, "visual_vote", lambda frames: "Valorant")
    name = "Overwatch__2026-01-04__10-20-30.mp4"
    db, clip_id, _, model, _ = index(tmp_path / "a", name, ["Valorant", "Overwatch", U, "Valorant"], U, lettering=SPIKE)
    assert (db.get_clip_detail(clip_id)["game_source"], db.get_clip(clip_id)["game"], model.asked) == (
        "vision + layout", "Valorant", 4)
    db, clip_id, _, model, _ = index(tmp_path / "b", name, ["Valorant", "Overwatch", U] * 2, U)
    assert (db.get_clip_detail(clip_id)["game_source"], db.get_clip(clip_id)["game"], model.asked) == ("conflict", U, 6)


@pytest.mark.parametrize("answer,title", [
    ("CS2", "Counter-Strike 2"), ("Counter-Strike: Global Offensive", "Counter-Strike Global Offensive"),
    ("Fortnite: Chapter 5", "Fortnite"), ("VALORANT (Riot Games)", "Valorant"), ("['Valorant']", "Valorant"),
    ("Tom Clancy's Rainbow Six® Siege", "Rainbow Six Siege"), ("Grand Theft Auto V", "GTA V"),
    ("Battlefield™ 2042", "Battlefield 2042"), ("Elden Ring Deluxe Edition", "Elden Ring"),
    ("Sledding Game Demo", "Sledding Game Demo"), ("Dead or Alive 6", "Dead Or Alive 6"), ("No Man's Sky", "No Man's Sky"),
    ("Halo Infinite", "Halo Infinite"), ("PEAK", "PEAK"), ("The Finals", "The Finals"),
    ("Valorant or Overwatch", ""), ("Valorant, Overwatch", ""), ("Rust/DayZ", ""), ("Unknown (possibly Valorant)", ""),
    ("possibly Valorant", ""), ("First-person shooter", ""), ("Racing Game", ""), ("Windows Desktop", ""),
    ("YouTube", ""), ("Not a game", ""), ("Cannot determine", ""), ("None", ""), ("", ""),
])
def test_a_vision_answer_is_one_title_or_nothing(answer, title):
    assert games.answer(answer) == title


@pytest.mark.parametrize("votes,expected", [
    (["Overwatch", "Overwatch 2"], ("Overwatch", 2, 0, True)),
    (["Overwatch 2", "Overwatch 2", "Overwatch"], ("Overwatch 2", 3, 0, True)),
    (["Forza Horizon 4", "Forza Horizon 5"], ("Forza Horizon", 2, 0, False)),
    (["Dark Souls III", "Dark Souls 3"], ("Dark Souls III", 2, 0, True)),
    (["Portal", "Portal Knights"], ("", 0, 2, False)),
    (["Minecraft", "Minecraft Dungeons"], ("", 0, 2, False)),
    ([], ("", 0, 0, False)),
])
def test_votes_for_a_series(votes, expected):
    assert game_names.agree(votes) == expected


def test_screen_text_points_to_one_game():
    known = games.known_titles()
    assert game_names.on_screen([["100", "SPIKE PLANTED"], ["VALORANT"]], known) == ["Valorant"]
    # A sentence, a web page or an ordinary word is no menu title.
    assert game_names.on_screen([["who wants to play fortnite"], ["Add to Cart", "FORTNITE"], ["PEAK"]], known) == []
    both = game_names.on_screen([["FORTNITE"], ["ROCKET LEAGUE"]], known)
    assert game_names.supports(both, "Fortnite") is False and game_names.supports(both, "Rust") is None


def test_a_name_with_two_games_points_to_none():
    known = games.known_titles()
    assert game_names.mentioned("Counter-Strike 2", "funny cs2 moment", known)
    assert game_names.mentioned("Rust", "Rust raid", known)
    assert not game_names.mentioned("Valorant", "from fortnite to valorant", known)
    assert not game_names.mentioned("Valorant", "cs2 and valorant", known)
    assert not game_names.mentioned("Rust", "trusty friends", known)


def table():
    print("| Clip | Game | Evidence | Looks |\n| --- | --- | --- | --- |")
    with tempfile.TemporaryDirectory() as folder:
        for n, case in enumerate(CASES):
            game, source, model = outcome(Path(folder) / str(n), case)
            print(f"| {case} | {game} | {source} | {model.asked} |")


if __name__ == "__main__":
    sys.exit(table())
