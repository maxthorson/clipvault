"""Regressions found by viewing frames. Every name here is invented."""
import json

import pytest

from clipvault import games, hud, player_events
from clipvault.domain import ClipEvidence, JobState, ProviderIdentity
from clipvault.fingerprint import fingerprint_file
from clipvault.storage import Storage


def capture(*rows):
    rows = [row if isinstance(row, dict) else {"text": [row] if isinstance(row, str) else row} for row in rows]
    return [{"time": i / 2, "text": [], **row} for i, row in enumerate(rows)]


def found(game, *rows, segments=()):
    facts = hud.corroborate(hud.analyze(capture(*rows), game, segments=segments), list(segments), 3)
    return [(e["type"], e["start"], e["scope"]) for e in facts["events"]]


@pytest.mark.parametrize("game,line", [
    ("Vein", "ACE"), ("Vein", "CLUTCH"), ("Minecraft", "ACE"), ("Marvel Rivals", "TEAM ACE"),
    ("Valorant", ") ace"),                  # scenery misread in lowercase
    ("Counter-Strike 2", "[ace"),
    ("Marvel Rivals", "LOST"), ("Fortnite", "won"), ("Overwatch", "WON"),
    ("Marvel Rivals", "QUICK MATCH"), ("Overwatch", "Quick Match"),
    ("Overwatch", "55 ASSIST"), ("Overwatch", "ASSIST 55"), ("Overwatch", "BUY PHASE"),
    ("Fortnite", "ELIMINATED"), ("Fortnite", "ELIMINATED B"), ("Fortnite", "ELIMINATED 8Y"),
])
def test_words_that_are_not_events(game, line):
    segment = ClipEvidence(onscreen_text=[line])
    assert found(game, "", line, line, line, segments=[segment]) == []


@pytest.mark.parametrize("game,line,event", [
    ("Valorant", "ACE", ("ace", .5, "match")), ("Valorant", "WON", ("victory", .5, "match")),
    ("Counter-Strike 2", "BUY PHASE", ("buy phase", .5, "match")),
    ("Vein", "You clutched", ("clutch", .5, "player")),
    ("Marvel Rivals", "DEFEAT", ("defeat", .5, "match")),
    ("Marvel Rivals", "QUICK MATCH - CONVERGENCE", ("quick match", .5, "match")),
    ("Marvel Rivals", "DEFEATED BY rival", ("death", .5, "player")),
    ("Fortnite", "DOUBLE ELIM!", ("double kill", .5, "player")),
    ("Fortnite", "ENEMY TEAM WIPED!", ("team wipe", .5, "match")),
    ("Fortnite", "ELIMINATED rival", ("kill", .5, "player")),
    ("Overwatch", "TEAM KILL!", ("team wipe", .5, "match")),
    ("Rocket League", "ASSIST +50", ("assist", .5, "player")),
])
def test_supported_announcements(game, line, event):
    assert found(game, "", line, line, line) == [event]


def test_team_kill_is_not_a_wipe_elsewhere():
    assert found("Example Arena", "", "TEAM KILL!", "TEAM KILL!") == []




def award(name, *rows, watching="", **signals):
    return {"text": ["CLUTCH"], "award": {"names": [name], "rows": list(rows), "watching": watching}, **signals}


def clutch(*rows):
    facts = hud.analyze(capture("", *rows), "Valorant")
    event = next(e for e in facts["events"] if e["type"] == "clutch")
    return event["scope"], event.get("owner")


@pytest.mark.parametrize("name,rows,watching,expected", [
    ("Quiet Fern", [["you", "MT Quiet Fern"]], "", ("player", "you")),
    ("Quiet Fern", [["you", "Quiet Fem"]], "", ("player", "you")),
    ("Quiet Fern", [["enemy", "Quiet Fern"]], "", ("match", "enemy")),
    ("Quiet Fern", [["teammate", "Quiet Fern"]], "", ("match", "teammate")),
    ("Quiet Fern", [], "Quiet Fern", ("match", "teammate")),
    ("Quiet Fern", [["you", "Other Player"]], "", ("match", None)),
    ("Quiet Fern", [["you", "Quiet Fern"], ["enemy", "Quiet Fern"]], "", ("match", None)),
    ("", [["you", "Quiet Fern"]], "", ("match", None)),
])
def test_banner_owner_comes_from_the_printed_name(name, rows, watching, expected):
    assert clutch(award(name, *rows, watching=watching), award(name)) == expected


def test_dead_player_does_not_own_a_clutch_with_their_name():
    row = ["you", "Quiet Fern"]
    assert clutch({"deaths": 1}, {"deaths": 1}, award("Quiet Fern", row), award("Quiet Fern", row)) == ("match", None)


def test_recent_kill_alone_does_not_own_a_valorant_banner():
    kill = {"kills": 1, "medal": True}
    part = ClipEvidence(onscreen_text=["ACE"], notable=["ace|ACE"])
    facts = hud.analyze(capture("", "", {"text": ["ACE"], **kill}, {"text": ["ACE"], **kill}), "Valorant", segments=[part])
    assert [(e["type"], e["scope"]) for e in facts["events"]] == [("kill", "player"), ("ace", "match")]


def test_single_frame_banner_confirmed_by_vision_keeps_its_owner():
    rows = capture("", "", award("Quiet Fern", ["you", "Quiet Fern"]), "")
    part = ClipEvidence(onscreen_text=["CLUTCH"])
    facts = hud.corroborate(json.loads(json.dumps(hud.analyze(rows, "Valorant"))), [part], 3)
    assert [(e["type"], e["scope"], e["owner"]) for e in facts["events"]] == [("clutch", "player", "you")]


def deaths(game, *rows):
    return [(e["type"], e.get("detail")) for e in hud.analyze(capture(*rows), game)["events"]]


def test_death_detail_needs_a_repeated_majority():
    def row(*names):
        return {"text": ["killed by"], "cause": list(names)}
    assert deaths("Overwatch", row("RIVAL", "RIVAL"), row("RIVAL", "RNAL")) == [("death", "RIVAL")]
    assert deaths("Overwatch", row("RIVAL"), row("RNAL")) == [("death", None)]
    assert deaths("Overwatch", row("RIVAL", "RIVAL"), row()) == [("death", None)]
    assert deaths("Another arena", "Eliminated by Rival", "Eliminated by Rival") == [("death", "Rival")]


@pytest.mark.parametrize("lines,cause", [
    (["TOU DIED!", "Player_1 was slain by Hither", "Skeleton", "RESPAWN"], "Wither Skeleton"),
    (["You Died!", "Player_1 was slain bu Zombie"], "Zombie"),
    (["You Died!", "Player_1 was slain by Nagma Cube"], "Magma Cube"),
    (["YOU DIED!", "PLAYER_1 FELL FROM A HIGH PLACE", "SCORE: 12"], "fell from a high place"),
    (["YOU DIED!", "Player_1 was slain by Player_2"], ""),
    (["Player_2 was slain by Zombie"], None),
])
def test_minecraft_cause_needs_the_death_screen(lines, cause):
    assert player_events.minecraft_death(lines) == cause


def test_overwatch_credits_are_counted_by_name():
    kill, other = "you eliminated RIVALONE", "you eliminated SOMEBODY 65"
    rows = [[kill], [kill, other], [other], [], [], [], [], [kill], []]
    assert found("Overwatch", *rows) == [("kill", 0, "player"), ("kill", .5, "player")]
    # An assist and an elimination on the same player are one credit.
    both = [kill, "you assisted RIVALONE"]
    assert found("Overwatch", both, both) == [("kill", 0, "player")]
    # Notices during the kill cam belong to the killer.
    assert found("Overwatch", ["killed by", kill], ["killed by", kill]) == [("death", 0, "player")]


def test_kill_cam_keeps_the_death():
    assert found("Another arena", *[["KILL CAM", "Eliminated by Rival", "You killed target"]] * 2) == [
        ("death", 0, "player")]


def test_game_recheck_needs_repeated_map_geometry(tmp_path, monkeypatch):
    from PIL import Image
    path = tmp_path / "frame.png"
    Image.new("RGB", (64, 36)).save(path)
    frames = [path] * 60
    monkeypatch.setattr(games, "visual_vote", lambda _frames: "No Man'S Sky")
    def looks(*names):
        values = iter(names)
        monkeypatch.setattr("clipvault.minimap.match", lambda _image: next(values, ""))
    looks("Breeze", "", "Breeze")
    assert games.recheck(frames, "Overwatch") == "Valorant"
    looks("Breeze")
    assert games.recheck(frames, "Overwatch") == ""
    looks("Breeze", "Ascent")
    assert games.recheck(frames, "Overwatch") == ""
    looks()
    assert games.recheck(frames, "Overwatch") == ""           # layout alone never renames a named clip
    assert games.recheck(frames, "Unknown") == "No Man's Sky"  # it can name an unnamed one
    assert games.recheck([tmp_path / "missing.png"] * 9, "Overwatch") == ""


def test_corrected_game_reaches_the_library_without_new_vision_work(tmp_path, monkeypatch):
    from clipvault.domain import ProbeResult
    from clipvault.media import FFmpegMedia
    from clipvault.pipeline import IndexEngine
    from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
    db = Storage(tmp_path / "data")
    path = tmp_path / "Overwatch__2026-01-04.mp4"
    path.write_bytes(b"clip")
    clip, job, _ = db.discover_clip(path, fingerprint_file(path))
    monkeypatch.setattr(FFmpegMedia, "probe", lambda *args: ProbeResult(3, 0, {"game": "Overwatch"}))
    monkeypatch.setattr(FFmpegMedia, "extract_frames", lambda *args: ["sample"] * 6)
    monkeypatch.setattr(FFmpegMedia, "extract_thumbnail", lambda self, path, thumb, duration: thumb)
    monkeypatch.setattr(hud, "ocr_path", lambda: "test")
    monkeypatch.setattr(games, "visual_vote", lambda paths: "")
    monkeypatch.setattr(hud, "collect", lambda *args: (capture("", "SPIKE PLANTED", "SPIKE PLANTED"), {}))
    calls = []

    class Reader(FakeVisionProvider):
        def analyze(self, paths, prompt):
            calls.append(prompt)
            return ClipEvidence()

    def run(corrected):
        monkeypatch.setattr(games, "recheck", lambda frames, game: corrected)
        engine = IndexEngine(db, FFmpegMedia(), Reader(), FakeTranscriptionProvider(), FakeEmbeddingProvider())
        assert engine.run_job(job)["state"] == "complete"
        return db.get_clip_detail(clip)

    assert run("")["game"] == "Overwatch"
    first = len(calls)
    monkeypatch.setattr(hud, "VERSION", "next")
    detail = run("Valorant")
    assert (detail["game"], detail["game_source"]) == ("Valorant", "HUD")
    assert [e["type"] for e in detail["events"]] == ["spike planted"]
    assert len(calls) == first


def test_stored_lines_replay_and_stay_private(tmp_path):
    secret = "Quiet Fern: private words"
    rows = capture("", [secret, "ELIMINATED BY", " "], [secret, "ELIMINATED BY"], ["x", secret])
    rows[1]["cause"] = rows[2]["cause"] = ["Rival", "Rival"]
    facts = dict(hud.analyze(rows, "Fortnite"), raw=hud.pack(rows))
    raw = json.loads(json.dumps(facts["raw"]))
    assert raw["lines"].count(secret) == 1
    again = hud.analyze(hud.unpack(raw), "Fortnite")
    assert again["events"] == facts["events"] == [dict(type="death", start=.5, title="Death", scope="player",
                                                       source="HUD", detail="Rival")]
    # The text is only in the HUD artifact, not in what search and the app read.
    db = Storage(tmp_path)
    path = tmp_path / "clip.mp4"
    path.write_bytes(b"clip")
    fingerprint = fingerprint_file(path)
    clip, job, _ = db.discover_clip(path, fingerprint)
    db.put_artifact(clip, "hud", fingerprint, ProviderIdentity("clipvault", "pipeline"), facts)
    db.complete_clip(clip, hud.describe({}, "Fortnite", {}, facts, 5), [])
    db.transition_job(job, JobState.COMPLETE)
    shown = json.dumps([db.get_clip_detail(clip), db.list_clips(), db.indexed_facts()])
    assert "private words" not in shown and '"raw"' not in shown
    assert not db.fts_search("private words")


def test_name_matching_allows_one_bad_letter_not_another_player():
    assert player_events.named("Blissfulcoot", "it Blisstulcoot")
    assert not player_events.named("Quiet Fern", "Quick Finn")
    assert not player_events.named("ab", "ab")
