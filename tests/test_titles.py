import pytest

from clipvault import hud, titles
from clipvault.domain import JobState
from clipvault.fingerprint import fingerprint_file
from clipvault.search import SearchService
from clipvault.storage import Storage

PLAYER = {"kill", "death", "goal", "save", "assist", "drift", "near miss", "first place"}


def event(kind, start, area="", **extra):
    return dict(type=kind, start=start, source="HUD", title=kind.capitalize(),
                scope="player" if kind in PLAYER else "match", **({"area": area} if area else {}), **extra)


def title(*events, game="Valorant", name="Pearl", when="", **facts):
    return titles.clip_title(game, name, when, list(events), facts)


def test_outcome_place_and_round():
    assert title(event("death", 30, "A Site"), event("defeat", 38)) == "Died at A Site on Pearl, round lost"
    assert title(event("kill", 40, "A Site"), event("kill", 52, "A Site"),
                 event("victory", 53)) == "2 kills at A Site on Pearl, round won"
    assert title(event("match point", 2), event("buy phase", 5), event("death", 34)) == "Died on Pearl, match point"
    assert title(event("kill", 10), event("kill", 25), event("spike defused", 40)) == "2 kills on Pearl, spike defused"


def test_place_must_hold_for_every_key_moment():
    assert title(event("kill", 5, "A Main"), event("kill", 20, "B Site")) == "2 kills on Pearl"
    assert title(event("kill", 5, "C Long"), event("kill", 20, "C Cubby")) == "2 kills around C on Pearl"
    assert title(event("kill", 5, "A Main"), event("kill", 20)) == "2 kills on Pearl"


def test_fall_uses_last_label_loosely():
    spans = [dict(name="B Main", start=10, end=28.5), dict(name="A Site", start=31, end=40)]
    assert title(event("death", 30), areas=spans) == "Died near B Main on Pearl"
    assert title(event("death", 45), areas=spans) == "Died on Pearl"


def test_fast_kills_and_trades():
    assert title(event("kill", 5), event("kill", 6), event("kill", 8)) == "3 quick kills on Pearl"
    assert title(event("kill", 5), event("kill", 25)) == "2 kills on Pearl"
    assert title(event("kill", 5, "B Hall"), event("death", 6, "B Hall")) == "Traded kills at B Hall on Pearl"
    # A death read before the kill in the same frame still follows it.
    assert title(event("death", 5), event("kill", 5)) == "Traded kills on Pearl"
    assert title(event("kill", 5), event("death", 15)) == "Kill before dying on Pearl"


@pytest.mark.parametrize("award", ["ace", "clutch"])
def test_award_wording_follows_proven_owner(award):
    verb = "aced" if award == "ace" else "clutched"
    article = "an" if award == "ace" else "a"
    assert title(event(award, 20, owner="you")) == f"You {verb} on Pearl"
    assert title(event(award, 20, owner="teammate")) == f"Teammate {award} on Pearl"
    assert title(event(award, 20, owner="enemy")) == f"Enemy {award} on Pearl"
    assert title(event(award, 20)) == f"{award.capitalize()} round on Pearl"
    assert title(event("death", 8), event(award, 20)) == f"Died, then {article} {award} on Pearl"
    assert title(event("kill", 8), event("kill", 12), event(award, 20)) == f"2 kills, then {article} {award} on Pearl"


def test_award_outside_a_shooter_needs_an_owner():
    when = "2026-02-03T18:00:00-05:00"
    assert title(event("ace", 20), game="Cozy Kitchen", name="", when=when) == "Cozy Kitchen · 2026-02-03 18:00:00"


def test_round_wording_needs_live_round_evidence():
    assert title(event("defeat", 10), event("buy phase", 16)) == "Round lost on Pearl"
    assert title(event("spike planted", 5), event("victory", 30)) == "Round won on Pearl"
    assert title(event("spike defused", 30), event("victory", 31)) == "Defuse won the round on Pearl"
    assert title(event("defeat", 10)) == "Loss on Pearl"
    assert title(event("defeat", 10), game="Fortnite", name="") == "Loss in Fortnite"
    assert title(event("victory", 10), game="Unknown", name="") == "Win"
    assert title(event("kill", 5), event("victory", 9), game="Fortnite", name="Pillars") == "Kill on Pillars, then a win"


def test_separate_rounds_are_not_joined():
    assert title(event("death", 5), event("buy phase", 20), event("victory", 45)) == "Died on Pearl"
    # Too long after the death to be the same round.
    assert title(event("death", 2), event("victory", 58)) == "Died on Pearl"
    assert title(event("spike planted", 2), event("death", 55)) == "Died on Pearl"


def test_respawn_modes_read_as_a_tally():
    assert title(event("kill", 1), event("death", 6), event("kill", 20), event("kill", 30)) == "3 kills, 1 death on Pearl"
    assert title(event("death", 5), event("death", 20), event("death", 40)) == "3 deaths on Pearl"
    assert title(event("death", 5), event("death", 20), event("kill", 40)) == "Kill after 2 deaths on Pearl"


def test_menus_and_buy_phase_never_lead():
    areas = [dict(name="Attacker Side Spawn", start=0, end=30), dict(name="B Main", start=31, end=40)]
    assert title(event("buy phase", 0), areas=areas) == "Around B Main on Pearl"
    assert title(event("buy phase", 0)) == "Valorant · Pearl"
    assert title(event("match replay", 0), name="", modes=["Match History"]) == "Valorant"
    assert title(event("quick match", 3), game="Marvel Rivals", name="", when="2026-02-03T18:00:00") \
        == "Marvel Rivals · 2026-02-03 18:00:00"
    assert title(game="Overwatch", name="", modes=["Control", "Escort"]) == "Overwatch"


@pytest.mark.parametrize("detail,expected", [
    ("Wither Skeleton", "Killed by a Wither Skeleton on Day 25"),
    ("was slain by Enderman", "Killed by an Enderman on Day 25"),
    ("Ender Dragon", "Killed by the Ender Dragon on Day 25"),
    ("fell from a high place", "Fell from a high place on Day 25"),
    ("Lava", "Died to lava on Day 25"),
    ("Brass Golem", "Killed by Brass Golem on Day 25"),
    ("", "Died on Day 25"),
    ("x" * 60, "Died on Day 25"),
])
def test_cause_of_death(detail, expected):
    assert title(event("death", 9, detail=detail), game="Minecraft", name="", days=["25"]) == expected


def test_shooter_title_never_names_the_opponent():
    assert title(event("death", 9, detail="Sample Rival"), game="Fortnite", name="Pillars") == "Died on Pillars"


def test_racing_and_repeated_awards():
    race = dict(game="Forza Horizon 6", name="")
    assert title(event("drift", 1), event("drift", 9), event("near miss", 12), **race) == "2 drifts and a near miss"
    assert title(event("first place", 50), race_name="Sample Circuit", **race) == "1st place at Sample Circuit"
    assert title(event("goal", 1), event("goal", 30), game="Rocket League", name="") == "2 goals"
    # A combat report repeats the same assist line.
    assert title(event("assist", 1), event("assist", 9), game="Overwatch", name="") == "Assist"


def test_titles_stay_short_and_plain():
    for area in ("", "Attacker Side Spawn", "Mid Connector"):
        for name in ("", "Fracture", "The Pit - Free For All"):
            for ending in ((), ("victory",), ("defeat",), ("clutch",), ("ace",)):
                text = title(event("spike planted", 5), event("kill", 10, area), event("kill", 12, area),
                             event("death", 18, area), *(event(kind, 22) for kind in ending), name=name)
                assert len(text) <= titles.LIMIT, text
                assert text[0].isalnum() and text[-1] not in ".!" and "  " not in text


def test_summary_keeps_an_omitted_map_and_exact_title_is_searchable(tmp_path):
    db = Storage(tmp_path / "data")
    for index, (area, kind) in enumerate([("Attacker Side Spawn", "defeat"), ("B Hall", "victory")]):
        path = tmp_path / f"clip{index}.mp4"
        path.write_bytes(bytes([index]))
        clip, job, _ = db.discover_clip(path, fingerprint_file(path))
        facts = dict(events=[event("kill", 10), event("death", 11), event(kind, 20)], map="Pearl", map_source="minimap",
                     ocr=True, areas=[dict(name=area, start=5, end=13)])
        metadata = hud.describe({}, "Valorant", {}, facts, 30)
        assert "Pearl" in metadata["summary"] and "(inferred map)" in metadata["summary"]
        db.complete_clip(clip, metadata, [])
        db.transition_job(job, JobState.COMPLETE)
    search = SearchService(db, None).search
    for row in db.list_clips():
        found = search(row["title"])
        assert found[0]["id"] == row["id"] and found[0]["match_start"] == 10


def test_placeholder_is_not_a_map():
    facts = dict(events=[], map="Loading", map_source="HUD", ocr=True)
    highlights = hud.describe({}, "Sample Game", {}, facts, 30)["highlights"]
    assert (highlights["title"], highlights["map_name"]) == ("Sample Game", "")
