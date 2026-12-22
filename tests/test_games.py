from pathlib import Path

import pytest

from clipvault import games, hud
from clipvault.domain import ClipEvidence, JobState
from clipvault.filters import filtered
from clipvault.fingerprint import fingerprint_file
from clipvault.media import FFmpegMedia
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.storage import Storage


def capture(*lines):
    return [dict(time=t / 2, text=[line] if isinstance(line, str) else line)
            for t, line in enumerate(lines)]


def details(game, samples, recording=None, segments=()):
    facts = hud.analyze(samples, game, segments=segments)
    return hud.describe({}, game, recording or {}, facts, 60)["highlights"]


def test_local_pov_needs_medal_and_new_persistent_row():
    frames = capture(*[""] * 14)
    for frame, kills, deaths, medal in zip(frames, [1,1,0,0,1,1,0,0,1,1,0,0,0,0],
                                           [0]*12+[1,1], [False]*8+[True]*2+[False]*4):
        frame.update(kills=kills, deaths=deaths, medal=medal)
    result = details("Valorant", frames, {"map": "Lotus"})
    assert [(e["type"], e["start"]) for e in result["events"]] == [("kill", 4), ("death", 6)]
    assert result["title"] == "Traded kills on Lotus"


@pytest.mark.parametrize("game,line,title", [
    ("League of Legends", "You have slain an enemy", "Kill in League of Legends"),
    ("Minecraft", "You died!", "Died in Minecraft"),
    ("Rocket League", "GOAL +100", "Goal in Rocket League"),
    ("Rocket League", "EPIC SAVE +75", "Save in Rocket League"),
    ("Fortnite", "ELIMINATED rival", "Kill in Fortnite"),
    ("Another arena", "You were killed by rival", "Died in Another arena"),
])
def test_player_awards(game, line, title):
    facts = details(game, capture("", line, line))
    assert facts["title"] == title
    assert facts["events"][0]["scope"] == "player"


def test_race_specifics_and_no_map_or_feed():
    row = ["Finished 1°", "Yahikoyama Cross Country", "ACE", "Map: Incorrect"]
    facts = details("Forza Horizon 6", capture(row, row), {"map": "Bad map"})
    assert facts["title"] == "Won Yahikoyama Cross Country"
    assert facts["map_name"] == ""
    assert [e["type"] for e in facts["events"]] == ["first place"]
    assert details("Forza", capture("", ""))["title"] == "Forza"


def test_adaptive_award_and_map_require_ocr():
    part = ClipEvidence(notable=["kill|You vanquished rival"], locations=["New Harbor"],
                        onscreen_text=["You vanquished rival", "New Harbor"])
    frame = part.onscreen_text
    assert details("New game", capture("", frame, frame), segments=[part])["title"] == "Kill on New Harbor"
    assert details("New game", capture("", frame, []), segments=[part])["title"] == "New game"
    assert details("New game", capture([], []), segments=[part])["events"] == []
    part.notable = ["kill|You were killed"]
    part.onscreen_text = ["You were killed"]
    assert details("New game", capture("", "You were killed", "You were killed"), segments=[part])["title"] == "Died in New game"


def test_replay_and_spectating_never_credit_personal_awards():
    for heading in ["Spectating", "Match replay"]:
        data = capture(heading, heading, "You killed rival", "You killed rival")
        assert not any(e["scope"] == "player" for e in details("Other game", data)["events"])


@pytest.mark.parametrize("award", ["ace", "clutch"])
def test_announcement_ownership_and_search(tmp_path, award):
    db = Storage(tmp_path)
    for i, banner in enumerate(["", "You eliminated rival"]):
        f = tmp_path / f"game{i}.mp4"
        f.write_bytes(bytes([i]))
        clip, job, _ = db.discover_clip(f, fingerprint_file(f))
        frames = capture("", banner, banner, award.upper(), award.upper())
        segment = ClipEvidence(onscreen_text=[award], notable=[f"{award}|{award}"])
        result = hud.analyze(frames, "Rainbow Six Siege", segments=[segment])
        db.complete_clip(clip, hud.describe({}, "Rainbow Six Siege", {}, result, 10), [])
        db.transition_job(job, JobState.COMPLETE)
    assert len(filtered(db, award, 10)) == 2
    assert [r["id"] for r in filtered(db, "my " + award, 10)] == [2]
    assert [r["id"] for r in filtered(db, "my kills", 10)] == [2]


def test_game_id_uses_consensus_on_generic_capture(monkeypatch):
    monkeypatch.setattr(games, "visual_vote", lambda paths: "")
    class Reader:
        def __init__(self):
            self.names = iter(["Valorant", "Minecraft", "Minecraft"])

        def analyze(self, paths, prompt):
            assert "Identify" in prompt and paths
            return ClipEvidence(game=next(self.names))

    facts = games.identify("javaw__2026-01-04.mp4", {"game": "javaw.exe"}, list(range(9)), Reader())
    assert facts["game"] == "Minecraft" and facts["family"] == "sandbox"
    unknown = games.identify("best_moment__2026-09-22.mp4", {}, list(range(9)), FakeVisionProvider())
    assert unknown["game"] == "Unknown"


def test_real_media_pipeline_selects_game_before_interpreting_segments(tmp_path, monkeypatch):
    from clipvault.domain import ProbeResult
    db = Storage(tmp_path / "data")
    path = tmp_path / "clip.mp4"
    path.write_bytes(b"clip")
    clip, job, _ = db.discover_clip(path, fingerprint_file(path))
    monkeypatch.setattr(FFmpegMedia, "probe", lambda *args: ProbeResult(3, 0))
    monkeypatch.setattr(FFmpegMedia, "extract_frames", lambda *args: [Path("sample")] * 6)
    monkeypatch.setattr(FFmpegMedia, "extract_thumbnail", lambda self, path, thumb, duration: thumb)
    monkeypatch.setattr(hud, "ocr_path", lambda: "test")
    monkeypatch.setattr(hud, "collect", lambda *args: (capture("1st place", "1st place"), {}))
    monkeypatch.setattr(games, "visual_vote", lambda paths: "Forza Horizon")

    class Reader(FakeVisionProvider):
        def analyze(self, paths, prompt):
            assert "Forza Horizon" in prompt and "finish position" in prompt
            return ClipEvidence(game="Wrong guess")

    engine = IndexEngine(db, FFmpegMedia(), Reader(), FakeTranscriptionProvider(), FakeEmbeddingProvider())
    assert engine.run_job(job)["state"] == "complete"
    assert db.get_clip_detail(clip)["title"] == "1st place"
    assert filtered(db, "Forza first place", 5)[0]["id"] == clip
    assert not filtered(db, "Forza kills", 5)
