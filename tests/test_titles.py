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
    assert title(event("death", 2), event("victory", 66)) == "Died on Pearl"
    # A slow round still has one result, up to a minute after the last fight.
    assert title(event("death", 8), event("defeat", 53.5)) == "Died on Pearl, round lost"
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
    ("Brass Golem", "Died on Day 25"),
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
    assert title(event("drift", 1), **race) == "Drift in Forza Horizon 6"
    assert title(event("near miss", 1), race_name="Sample Circuit", **race) == "Near miss at Sample Circuit"
    assert title(event("first place", 50), race_name="Sample Circuit", **race) == "1st place at Sample Circuit"
    assert title(event("goal", 1), event("goal", 30), game="Rocket League", name="") == "2 goals in Rocket League"
    # A combat report repeats the same assist line.
    assert title(event("assist", 1), event("assist", 9), game="Overwatch", name="") == "Assist in Overwatch"


def test_titles_stay_short_and_plain():
    for area in ("", "Attacker Side Spawn", "Mid Connector"):
        for name in ("", "Fracture", "The Pit - Free For All"):
            for ending in ((), ("victory",), ("defeat",), ("clutch",), ("ace",)):
                text = title(event("spike planted", 5), event("kill", 10, area), event("kill", 12, area),
                             event("death", 18, area), *(event(kind, 22) for kind in ending), name=name)
                assert titles.width(text) <= 248, text
                assert text[0].isalnum() and text[-1] not in ".!" and "  " not in text


@pytest.mark.parametrize("mark", [dict(level="match"), dict(kind="match"), dict(label="match won"), dict(of="match"), dict(result="match")])
def test_match_result_outranks_a_round_result(mark):
    end = dict(event("victory", 40), **mark)
    assert title(event("kill", 10), event("kill", 30), end) == "2 kills on Pearl, match won"
    assert title(event("death", 30), end, name="Lotus") == "Match won on Lotus"
    assert title(event("defeat", 5), event("buy phase", 12), end) == "Match won on Pearl"
    assert title(event("kill", 28), event("clutch", 32, owner="you"), end) == "You clutched to win on Pearl"
    lost = dict(event("defeat", 40), **{k: v.replace("won", "lost") for k, v in mark.items()})
    assert title(event("kill", 10), event("death", 30), lost) == "Kill before dying on Pearl, match lost"
    assert title(lost) == "Match lost on Pearl"


def test_round_marker_and_missing_marker():
    assert title(event("victory", 40, level="round"), name="Lotus") == "Round won on Lotus"
    assert title(event("victory", 40), name="Lotus") == "Win on Lotus"
    assert title(event("kill", 5), event("victory", 9), name="Lotus") == "Kill on Lotus, round won"


def test_victory_royale_leads_even_when_read_before_the_last_kill():
    win = dict(event("victory", 53.5), title="Victory Royale")
    pillars = dict(game="Fortnite", name="Pillars")
    assert title(win, event("kill", 54.5), **pillars) == "Victory Royale on Pillars"
    assert title(event("kill", 5), event("kill", 7), event("double kill", 7), event("kill", 20), event("kill", 30),
                 win, **pillars) == "Victory Royale with 4 kills on Pillars"
    assert title(event("victory", 53.5), event("kill", 54.5), **pillars) == "Kill on Pillars, then a win"


def test_multikill_medal_never_hides_more():
    double = event("double kill", 7)
    assert title(event("kill", 5), event("kill", 7), double) == "Double kill on Pearl"
    assert title(event("kill", 5), event("kill", 7), double, event("kill", 30)) == "3 kills on Pearl"
    assert title(event("kill", 5), event("kill", 7), double, event("victory", 9)) == "Double kill on Pearl, round won"
    penta = event("penta kill", 30, owner="you")
    assert title(*(event("kill", t) for t in (1, 20, 22, 24, 26, 28)), penta, name="Split") \
        == "6 kills with a pentakill on Split"


def test_a_menu_is_never_the_title():
    queue = dict(game="Marvel Rivals", name="", activities=["Matchmaking"], when="2026-02-03T18:00:00")
    assert title(**queue, modes=["Competitive"]) == "In queue for Competitive"
    assert title(**queue) == "In queue for Marvel Rivals"
    for mode in ("Competitive", "Ranked", "Unrated"):
        assert title(game="Marvel Rivals", name="", modes=[mode], when="2026-02-03T18:00:00") \
            == "Marvel Rivals · 2026-02-03 18:00:00"


def test_no_bare_kill_when_the_screen_gives_context():
    assert title(event("kill", 5), game="Fortnite", name="") == "Kill in Fortnite"
    assert title(event("kill", 5), event("kill", 25), game="Overwatch", name="", modes=["Escort"]) == "2 kills in an Escort match"
    assert title(event("kill", 5), game="Overwatch", name="", modes=["Competitive"]) == "Kill in Overwatch"


def test_place_with_the_longest_stay_leads():
    areas = [dict(name="Bluffs", start=0, end=16.5), dict(name="Station", start=17.5, end=58.5)]
    assert title(game="Marathon", name="", areas=areas) == "Around Station in Marathon"
    ship = [dict(name="Communications", start=0, end=20), dict(name="Lower Engine", start=21, end=35)]
    assert title(game="Among Us", name="The Skeld", areas=ship) == "Around Communications"


def test_result_of_an_earlier_match_keeps_its_own_map():
    lost = event("defeat", 0, map="Pearl", level="match")
    assert title(lost, event("buy phase", 55), name="Breeze") == "Match lost on Pearl, then Breeze"
    assert title(lost, event("buy phase", 55), name="Pearl") == "Match lost on Pearl"
    assert title(lost, event("buy phase", 55), name="") == "Match lost on Pearl"
    assert title(event("defeat", 0, map=""), event("buy phase", 55), name="Breeze") == "Loss"
    assert title(lost, event("buy phase", 55), event("kill", 58), name="Breeze") == "Kill on Breeze"


def test_enemy_clutch_reads_plainly():
    assert title(event("death", 8), event("clutch", 20, owner="enemy")) == "Enemy clutch after your death"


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


def test_a_long_game_name_drops_the_time_before_the_day():
    when = "2026-02-08T00:06:15"
    assert title(game="PEAK", name="", when=when) == "PEAK · 2026-02-08 00:06:15"
    assert title(game="Planet Coaster 2", name="", when=when) == "Planet Coaster 2 · 2026-02-08 00:06"
    assert title(game="Sledding Game Demo", name="", when=when) == "Sledding Game Demo · 2026-02-08"


def test_a_match_result_on_screen_reaches_the_title():
    def clip(*lines):
        samples = [{"time": i/2, "text": [lines[i // 4]] if i // 4 < len(lines) and lines[i // 4] else []} for i in range(40)]
        facts = hud.analyze(samples, "Valorant")
        return hud.describe({}, "Valorant", {}, hud.corroborate(facts, [], 3), 20)["highlights"]

    match, rounds = clip("", "", "VICTORY"), clip("", "", "WON")
    assert [(e["result"], e["level"], e["title"]) for e in match["events"]] == [("match", "match", "Match victory")]
    assert [(e["result"], e["level"], e["title"]) for e in rounds["events"]] == [("round", "round", "Round won")]
    assert match["title"] == "Match won in Valorant" and rounds["title"] == "Round won in Valorant"
