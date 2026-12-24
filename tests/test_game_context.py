"""Printed context per game. Every frame here is drawn, never captured."""
import json
from types import SimpleNamespace

import pytest

from clipvault import games, hud, pixelfont, places, screen
from clipvault.details import sections
from clipvault.domain import JobState, ProbeResult
from clipvault.filters import filtered
from clipvault.fingerprint import fingerprint_file
from clipvault.media import FFmpegMedia
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.search import SearchService
from clipvault.storage import Storage

DARK = (40, 60, 90)


def seen(*rows, step=.5):
    """Samples from rows of context lines or (lines, signals) pairs."""
    output = []
    for i, row in enumerate(rows):
        lines, signals = row if isinstance(row, tuple) else (row, {})
        output.append({"time": i * step, "text": signals.pop("text", []) if signals else [], "context": lines, **signals})
    return output


def facts(game, samples):
    return hud.analyze(samples, game)


def described(game, info):
    return hud.describe({}, game, {}, info, 60)["highlights"]


def write(image, text, at, scale):
    """Draw bitmap digits with their drop shadow."""
    from PIL import ImageDraw
    pen = ImageDraw.Draw(image)
    for shift, color in ((1, (60, 60, 60)), (0, (255, 255, 255))):
        x = 0
        for mark in text:
            if mark == " ":
                x += 4
                continue
            code = pixelfont.GLYPHS[mark]
            for row in range(7):
                for column in range(5):
                    if int(code[row*2:row*2+2], 16) >> (4 - column) & 1:
                        left, top = at[0] + (x + column + shift) * scale, at[1] + (row + shift) * scale
                        pen.rectangle((left, top, left + scale - 1, top + scale - 1), fill=color)
            x += 2 if mark == "," else 6


def frame(color=DARK):
    from PIL import Image
    return Image.new("RGB", (1920, 1080), color)


@pytest.mark.parametrize("text", ["41, 73, -9", "-3459, 92, -1199", "0, 150, -136", "258, 64, 1077"])
def test_minimap_coordinates_round_trip(text):
    image = frame()
    big = frame()
    write(big, text, (300, 300), 6)
    image.paste(big.crop((280, 280, 1240, 360)).resize((240, 20)), (1655, 294))
    strip = pixelfont.read(image, (1640, 284, 1912, 326), 1.5)
    assert pixelfont.position(strip) == text


def test_bedrock_panel_and_empty_scene():
    image = frame()
    big = frame()
    write(big, "1705, 64, 219", (0, 0), 15)
    image.paste(big.crop((0, 0, 1200, 120)).resize((300, 30)), (175, 214))
    signals = screen.observe(image, "Minecraft", lambda *a, **k: [])
    assert signals["position"] == "1705, 64, 219"
    assert "position" not in screen.observe(frame(), "Minecraft", lambda *a, **k: [])
    assert not pixelfont.position("12,34") and not pixelfont.position("1,900,4")
    assert not pixelfont.position("?41,73,9")


def test_minecraft_days_position_and_death():
    rows = [([], {"day": "61", "position": f"{100+i}, 64, 5"}) for i in range(6)]
    rows[3] = ([], {"day": "61", "position": "4103, 64, 5"})  # one misread digit
    rows += [([], {"text": ["You died!"]})] * 3 + [([], {"position": "900, 70, 900"})] * 3
    info = facts("Minecraft", seen(*rows))
    assert info["days"] == ["61"]
    assert info["positions"] == ["100, 64, 5", "900, 70, 900"]
    assert info["death_places"] == ["105, 64, 5"]


def test_minecraft_biome_dimension_and_toast():
    line = ["hud: BICHE: HIME CRAFT: SOUL SAND VALLEY", "toast: Advancement Made!", "toast: Stuck Together"]
    info = facts("Minecraft", seen(line, line, line))
    assert [a["name"] for a in info["areas"]] == ["Soul Sand Valley"]
    assert info["dimension"] == "The Nether" and info["advancements"] == ["Stuck Together"]
    recipe = ["toast: New Recipes Unlocked!", "toast: Check your recipe book", "hud: Waypoints: the_nether"]
    info = facts("Minecraft", seen(recipe, recipe, recipe))
    assert "dimension" not in info and "advancements" not in info


@pytest.mark.parametrize("taken, mode", [(.65, ["Hybrid"]), (.1, ["Escort"])])
def test_overwatch_payload_modes(taken, mode):
    info = facts("Overwatch", seen(*[(["ESCORTTHE PAYLOAD 2:54"], {"point_taken": taken}) for _ in range(6)]))
    assert info["modes"] == mode and info["objectives"] == ["Escort the payload"]
    mixed = [(["STOP THE PAYLOAD"], {"point_taken": .65 * (i < 2)}) for i in range(8)]
    assert facts("Overwatch", seen(*mixed))["modes"] == []


def test_overwatch_control_push_and_final_map():
    assert facts("Overwatch", seen(*[([], {"shares": 2})] * 6))["modes"] == ["Control"]
    assert facts("Overwatch", seen(*[([], {"shares": 3})] * 6))["modes"] == []
    assert facts("Overwatch", seen(*[["69.17m 5:51 7.27m"]] * 4))["modes"] == ["Push"]
    vote = [([], {"text": ["Havana", "Nepal", "Escort", "Control"]})] * 4
    won = [["title: ) WATCHPOINT: GIBRALTAR", "mode: ESCORT | @"]] * 3
    info = facts("Overwatch", seen(*vote, *won))
    assert info["map"] == "Watchpoint: Gibraltar" and info["modes"] == ["Escort"]
    assert facts("Overwatch", seen(*vote))["map"] == ""
    # The scoreboard may stay open for a single frame.
    info = facts("Overwatch", seen(["header: Q/& HYBRID | NEON JUNCTION"], []))
    assert info["map"] == "Neon Junction" and info["modes"] == ["Hybrid"]
    assert facts("Overwatch", seen(["header: HYBRID | NEON JUNC"], []))["map"] == ""
    assert facts("Overwatch", seen(["header: NEON JUNCTION"], []))["map"] == ""


def test_kill_cam_task_is_not_a_second_objective():
    rows = [(["STOP THE PAYLOAD"], {"text": ["stop the payload"]})] * 8
    rows += [(["ESCORT THE PAYLOAD"], {"text": ["escort the payload"]})] * 4
    assert facts("Overwatch", seen(*rows))["objectives"] == ["Stop the payload"]


def test_overwatch_marks_are_told_apart():
    from PIL import ImageDraw
    image = frame()
    pen = ImageDraw.Draw(image)
    pen.line([(706, 115), (714, 123), (731, 105)], fill="white", width=4)
    assert screen._has_check(image) > .5 > screen._has_check(frame())
    pen.ellipse((732, 67, 764, 99), outline=(0, 200, 255), width=3)
    assert screen._counters(image, 748) > .7 > screen._counters(image, 704)


@pytest.mark.parametrize("line, arena, mode", [
    ("Stop Shou-Lao from Awakening", "Heart of Heaven", "Convergence"),
    ("Use the Montesi Formuta to eliminate all the vampires", "Central Park", "Convergence"),
    ("Stop Spider-Zero from Being Rescued", "Shin-Shibuya", "Convergence"),
    ("Escort Knull's Essence to the Underground.", "Symbiotic Surface", "Convergence"),
    ("Stop Krakoa and Arakko from becoming Okkara", "Arakko", "Convoy"),
    ("Capture the Stellar Spaceport", "Birnin T'Challa", "Domination"),
])
def test_rivals_objectives(line, arena, mode):
    info = facts("Marvel Rivals", seen([line], [line], [line]))
    assert (info["map"], info["map_source"], info["modes"]) == (arena, "objective", [mode])
    assert facts("Marvel Rivals", seen([line]))["map"] == ""


def test_rivals_result_lobby_and_two_matches():
    result = ["result: KLYNTAR-CELESTIAL HUSK", "result: DOMINATION", "result: 00:10:56"]
    info = facts("Marvel Rivals", seen(result, result))
    assert (info["map"], info["modes"]) == ("Celestial Husk", ["Domination"])
    live = ["Capture the Throne Room"]
    info = facts("Marvel Rivals", seen(live, live, live, live, result, result, result))
    assert info["map"] == "" and info["map_candidates"] == ["Celestial Husk", "Royal Palace"]
    queue = ["button: QUICK MATCH Pe", "button: CANCEL MATCH"]
    info = facts("Marvel Rivals", seen(queue, queue, queue))
    assert info["activities"] == ["Matchmaking"] and info["modes"] == ["Quick Match"] and not info["map"]
    assert facts("Marvel Rivals", seen(*[["Capture the Imperial Dueling Ground"]] * 4))["map"] == ""


def test_fortnite_islands_and_rounds():
    pill = ["pill: Q BRAINROT BOXFIGHTS 4274-1432-8830 |", "round: ROUND 02/1,000"]
    info = facts("Fortnite", seen(pill, pill, pill))
    assert info["island_code"] == "4274-1432-8830" and info["map"] == "Brainrot Boxfights"
    assert info["progress"] == "Round 2"
    rounds = [[f"round: ROUND {n}/100"] for n in ("08", "08", "08", "09", "09", "09", "09", "69", "69", "69")]
    assert facts("Fortnite", seen(*rounds))["progress"] == "Round 8 to 9"
    # Similar digits are one code. Two unlike codes stay unknown.
    unsure = [["pill: @ PILLARS 7786-0958-2481"], ["pill: @ PILLARS 7786-0968-2431"]] * 4
    assert facts("Fortnite", seen(*unsure))["island_code"] == "7786-0958-2481"
    other = [["pill: @ RVB 2898-7886-8847"], ["pill: @ RVB 2111-7286-5847"]] * 4
    assert facts("Fortnite", seen(*other))["island_code"] == ""
    hidden = ["pill: Q HIVESPECYATINGS-2481"]
    assert facts("Fortnite", seen(hidden, hidden, hidden))["map"] == "Pillars"
    ready = ["pill: somebody 1840-0571-5702 version 14", "ready: a -", "ready: FULL PIECE 185 - ITALIAN",
             "ready: BRAINROT MUSIC", "ready: NOT READY"]
    info = facts("Fortnite", seen(ready, ready, ready))
    assert info["map"] == "Full Piece 185" and "somebody" not in json.dumps(info).casefold()


def test_fortnite_battle_royale_place():
    entered = ["ready: BATTLE BUS LAUNCHING IN 5", "place: ENTERED", "place: & CALAMARI CANYON"]
    info = facts("Fortnite", seen(entered, entered, entered))
    assert info["modes"] == ["Battle Royale"] and info["areas"][0]["name"] == "Calamari Canyon"
    noise = ["place: KNOCKED", "place: SOMEONE NEW"]
    assert facts("Fortnite", seen(noise, noise, noise))["areas"] == []
    # One heading names the label, which then counts wherever it is read.
    inn = [["place: LANDMARK", "place: 2 PAWS INN"], ["place: & PAWS INN"], ["place: NOT AN INN"]]
    assert [a["name"] for a in facts("Fortnite", seen(*inn))["areas"]] == ["Paws Inn"]
    typo = [["place: ENTERED", f"place: & CALAMARI CAN{c}ON"] for c in "YVVVYY"]
    assert {a["name"] for a in facts("Fortnite", seen(*typo))["areas"]} == {"Calamari Canyon"}


def test_forza_activity_position_and_event():
    racing = (["7 1 % Progress", "Time 01:39.770"], {"rank": 2})
    info = facts("Forza Horizon 6", seen(*[racing] * 6))
    assert info["activities"] == ["Racing"] and info["race_position"] == "2nd"
    drift = ["panel: } Drift Zone", "panel: 43,109 PTS"]
    assert facts("Forza Horizon 6", seen(*[drift] * 3))["activities"] == ["Drift Zone"]
    sign = ["panel: Drift Zone"]
    assert "activities" not in facts("Forza Horizon 6", seen(*[sign] * 3))
    intro = ["event: The Goliath", "car: R 998 1970 Porsche #3 917 LH Forza Edition"]
    info = facts("Forza Horizon 6", seen(intro, intro))
    assert info["race_name"] == "The Goliath" and info["car"] == "1970 Porsche #3 917 LH Forza Edition"
    lone = ([], {"rank": 3})  # a yellow name in a convoy list is not a race
    assert "race_position" not in facts("Forza Horizon 6", seen(*[lone] * 8))


def test_named_areas_of_marathon_and_among_us():
    info = facts("Marathon", seen(*[["place: ; BLUFFS"]] * 5, ["place: XQZKW"]))
    assert [a["name"] for a in info["areas"]] == ["Bluffs"]
    cut = [["place: STATION"]] * 6 + [["place: TATION"]] * 4 + [["place: STAIION"]] * 4 + [["place: HOUR RS"]] * 4
    assert {a["name"] for a in facts("Marathon", seen(*cut))["areas"]} == {"Station"}
    info = facts("Among Us", seen(*[["place: Lower Engine"]] * 4))
    assert info["map"] == "The Skeld" and info["areas"][0]["name"] == "Lower Engine"
    assert facts("Among Us", seen(*[["place: Storage"]] * 4))["map"] == ""


def test_valorant_scores():
    def rows(*totals):
        return seen(*[([], {"score": total}) for total in totals])
    assert facts("Valorant", rows(*[(7, 5)] * 5, (1, 5), *[(8, 5)] * 5))["scores"] == ["7–5", "8–5"]
    assert "scores" not in facts("Valorant", rows(*[(0, 0)] * 9))
    range_rows = [(["panel: SHOOTING RANGE"], {"score": (0, 0)})] * 4
    info = facts("Valorant", seen(*range_rows))
    assert info["map"] == "The Range" and "scores" not in info


def test_score_digits_are_read_in_place_only():
    import numpy as np
    from PIL import Image
    digits = screen._digits()

    def panel(*marks):
        image = np.full((1080, 1920), 70, np.float32)
        for digit, center in marks:
            glyph = digits[digit].astype(np.float32)
            glyph = 70 + 150 * (glyph - glyph.min()) / np.ptp(glyph)
            image[37:61, center-8:center+8] = np.maximum(image[37:61, center-8:center+8], glyph)
        return Image.fromarray(image.astype(np.uint8)).convert("RGB")
    for digit in range(10):
        assert screen._score(panel((digit, 822)), 822) == digit
    assert screen._score(panel((1, 814), (2, 829)), 822) == 12
    assert screen._score(panel((7, 806)), 822) is None
    assert screen._score(panel(), 822) is None


def test_day_counter():
    assert facts("Gamble With Your Friends", seen(*[["counter: DAY 12"]] * 5))["progress"] == "Day 12"


def test_unexplained_headings_are_not_maps():
    def part(locations, text):
        return SimpleNamespace(locations=locations, onscreen_text=text, notable=[])

    def named(game, title, text):
        rows = [{"time": i / 2, "text": [title]} for i in range(6)]
        return hud.analyze(rows, game, segments=[part([title], text)])["map"]
    assert named("Vein", "Employee Locker", ["EMPLOYEE LOCKER", "INVENTORY"]) == ""
    assert named("Gamble With Your Friends", "Packing Box", ["PACKING BOX", "WAKE UP"]) == ""
    assert named("Sledding", "Loading...", ["Loading..."]) == ""
    assert named("Unknown", "Employee Locker", []) == ""
    assert named("Unknown", "Breeze", []) == "Breeze"
    assert named("New game", "New Harbor", ["New Harbor"]) == "New Harbor"


def test_only_known_facts_are_stored_shown_and_found(tmp_path):
    empty = described("Minecraft", facts("Minecraft", seen([], [])))
    assert not set(places.FACTS) & set(empty)
    rows = [([], {"score": (7, 5), "minimap": "Ascent"})] * 6
    info = facts("Valorant", seen(*rows))
    stored = described("Valorant", info)
    assert stored["scores"] == ["7–5"]
    fields = {f["label"]: f["value"] for group in sections(stored) for f in group["fields"]}
    assert fields["Round score"] == "7–5" and "Dimension" not in fields and "Car" not in fields

    db = Storage(tmp_path / "db")
    biome = facts("Minecraft", seen(*[["hud: BIOME: MINECRAFT: CRIMSON FOREST"]] * 3))
    race = facts("Forza Horizon 6", seen(*[(["71 % Progress", "Time 01:39.770"], {"rank": 2})] * 6))
    keys = {}
    for name, game, data in (("a", "Valorant", info), ("b", "Minecraft", biome), ("c", "Forza Horizon 6", race)):
        path = tmp_path / f"{name}.mp4"
        path.write_bytes(name.encode())
        clip, job, _ = db.discover_clip(path, fingerprint_file(path))
        db.complete_clip(clip, hud.describe({}, game, {}, data, 5), [])
        db.transition_job(job, JobState.COMPLETE)
        keys[clip] = name

    def found(query):
        return {keys[row["id"]] for row in SearchService(db, None).search(query)}
    assert found("Valorant 7-5") == {"a"}
    assert found("nether clips") == {"b"} and found("the nether") == {"b"}
    assert found("racing 2nd place") == {"c"}
    assert not found("Minecraft racing")


def library(tmp_path, *clips):
    """A temporary library of (name, game, facts). Returns the storage and a search by name."""
    db, names = Storage(tmp_path / "db"), {}
    for name, game, data in clips:
        path = tmp_path / f"{name}.mp4"
        path.write_bytes(name.encode())
        clip, job, _ = db.discover_clip(path, fingerprint_file(path))
        db.complete_clip(clip, hud.describe({}, game, {}, data, 60), [])
        db.transition_job(job, JobState.COMPLETE)
        names[clip] = name
    return db, lambda query: {names[row["id"]] for row in SearchService(db, None).search(query)}


def happened(*events, **context):
    rows = [dict(type=kind, start=start, title=kind.capitalize(), source="HUD",
                 scope="player" if kind in {"kill", "death", "first place"} else "match", **extra) for kind, start, extra in events]
    return dict(events=rows, map=context.pop("map", ""), ocr=True, **context)


@pytest.mark.parametrize("game", ["Fortnite", "Valorant", "Overwatch", "Marvel Rivals", "Minecraft", "Sample Game"])
def test_another_players_name_never_leaves_the_raw_facts(tmp_path, game):
    name = "Zorblax Quill"
    data = happened(("death", 9, dict(detail=name, victim=name, killer=[name], note=dict(by=name))),
                    ("kill", 20, dict(detail="was slain by " + name, label=name)), ("victory", 30, dict(detail=name)))
    data.update(raw=dict(v=1, lines=["eliminated by " + name], at=[[0]], signals={}),
                observations=[dict(label="death", time=9, detail=name)])
    db, found = library(tmp_path, ("a", game, data))
    clip = db.list_clips()[0]
    shown = json.dumps([hud.describe({}, game, {}, data, 60), db.list_clips(), db.get_clip_detail(clip["id"]),
                        db.indexed_facts()], default=str).casefold()
    assert "zorblax" not in shown and "quill" not in shown
    assert not found("zorblax") and not found("killed by quill")


def test_printed_killers_stay_searchable(tmp_path):
    def slain(by):
        return happened(("death", 9, dict(detail=by)))
    _, found = library(tmp_path, ("a", "Valorant", slain("Harbor")), ("b", "Overwatch", slain("WIDOWMAKER")),
                       ("c", "Minecraft", slain("was slain by Wither Skeleton")))
    assert found("killed by harbor") == {"a"} and found("killed by widowmaker") == {"b"}
    assert found("killed by a wither skeleton") == {"c"}


def test_loading_screen_mode_beats_the_queue_menu():
    queue = ["button: QUICK MATCH", "button: CANCEL MATCH"]
    loading = ["QUICK MATCH - CONVERGENCE"]
    info = facts("Marvel Rivals", seen(queue, queue, queue, (loading, {"text": loading}), (loading, {"text": loading})))
    assert info["modes"] == ["Convergence"]
    result = ["result: KLYNTAR-SYMBIOTIC SURFACE", "result: DOMINATION", "result: 00:07:03"]
    after = [(result, {})] * 8 + [(loading, {"text": loading})] * 2
    assert facts("Marvel Rivals", seen(*after))["modes"] == ["Domination"]


def test_only_known_modes_are_kept():
    menu = {"text": ["MATCH HISTORY ACT RANK", "UNRATED"]}
    assert facts("Valorant", seen(*[([], dict(menu, text=list(menu["text"]))) for _ in range(5)]))["modes"] == ["Unrated"]
    menu["text"].pop()
    assert facts("Valorant", seen(*[([], dict(menu, text=list(menu["text"]))) for _ in range(5)]))["modes"] == []


def test_island_name_is_not_a_mode():
    pill = (["pill: @ PILLARS 7786-0958-2481"], {"text": ["Reload"]})
    info = facts("Fortnite", seen(*[(pill[0], dict(pill[1])) for _ in range(5)]))
    assert info["island_code"] and info["modes"] == []


def test_misread_site_letters():
    rows = [([], {"callout": text}) for text in ("4 Root", "4 Root", "6 Hall", "8 Hall", "9 Hall")]
    assert {a["name"] for a in facts("Valorant", seen(*rows))["areas"]} == {"A Root", "B Hall"}


def test_summary_map_belongs_to_the_finished_match():
    page = ["MATCH SUMMARY", "MAP - PEARL 1 DEFEAT 5"]
    rows = [([], {"text": list(page)}) for _ in range(20)] + [([], {})] * 60
    rows += [([], {"text": ["BREEZE"], "callout": "A Shop", "minimap": "Breeze"}) for _ in range(20)]
    info = hud.analyze(seen(*rows), "Valorant", None)
    assert info["map"] == "Breeze" and info["summary_maps"][0]["name"] == "Pearl"
    info["events"] = happened(("defeat", 0, {}), ("buy phase", 45, {}))["events"]
    stored = described("Valorant", info)
    assert stored["title"] == "Match lost on Pearl, then Breeze" and stored["map_name"] == "Breeze"
    del info["summary_maps"]
    assert "Breeze" not in described("Valorant", info)["title"]


def test_score_drops_the_empty_board_of_the_next_match():
    rows = [([], {"score": total}) for total in [(13, 11)] * 5 + [(0, 0)] * 5]
    assert facts("Valorant", seen(*rows))["scores"] == ["13–11"]


def test_victory_royale_banner_names_the_win():
    raw = dict(v=1, lines=["#1", "VICTORY ROYALE"], at=[[]] * 107 + [[0, 1]] * 4, signals={})
    data = happened(("victory", 53.5, {}), ("kill", 54.5, {}), map="Pillars", raw=raw)
    stored = described("Fortnite", data)
    assert stored["title"] == "Victory Royale on Pillars" and stored["events"][0]["title"] == "Victory Royale"


def test_natural_searches(tmp_path):
    def spans(*names):
        return [dict(name=name, start=5 * i, end=5 * i + 4) for i, name in enumerate(names)]
    _, found = library(
        tmp_path,
        ("loss", "Valorant", happened(("death", 20, {}), ("defeat", 30, {}), map="Pearl", scores=["6–10"])),
        ("old", "Valorant", happened(("defeat", 1, {}), map="Breeze", areas=spans("A Shop"),
                                     summary_maps=[dict(name="Pearl", start=0, end=5)])),
        ("goliath", "Forza Horizon 6", happened(race_name="The Goliath", car="1970 Porsche #3 917 LH Forza Edition")),
        ("won", "Forza Horizon 6", happened(("first place", 50, {}), activities=["Racing"], race_position="1st")),
        ("drive", "Forza Horizon 6", happened()),
        ("rounds", "Fortnite", happened(map="Pillars", progress="Round 12 to 14")),
        ("ship", "Among Us", happened(map="The Skeld", areas=spans("Storage", "Weapons"))),
        ("grave", "Minecraft", happened(("death", 9, {}), death_places=["236, 59, 98"], dimension="The End")),
        ("rivals", "Marvel Rivals", happened(map="Symbiotic Surface", modes=["Convergence"])))
    for query in ("6-10", "score 6-10", "valorant score 6-10", "round score 6-10", "lost 6-10", "6–10", "score 6 - 10"):
        assert found(query) == {"loss"}, query
    assert found("defeat on Breeze") == set() and found("loss on Pearl") == {"loss", "old"}
    for query in ("goliath", "the goliath", "forza goliath", "porsche", "1970 porsche", "porsche 917"):
        assert found(query) == {"goliath"}, query
    for query in ("race", "races", "forza race"):
        assert found(query) == {"goliath", "won"}, query
    assert found("racing") == {"goliath", "won", "drive"} and found("won a race") == {"won"}
    assert not found("Minecraft racing")
    for query in ("round 12", "round 13", "fortnite round 14"):
        assert found(query) == {"rounds"}, query
    for query in ("236, 59, 98", "236 59 98", "died at 236, 59, 98"):
        assert found(query) == {"grave"}, query
    assert found("among us storage") == {"ship"} and found("storage") == {"ship"}
    assert found("minecraft the end") == {"grave"}
    assert found("convergence") == {"rivals"} and found("convergence mode") == {"rivals"}


def test_room_words_do_not_take_over_a_sentence(tmp_path):
    ship = happened(map="The Skeld", areas=[dict(name="Weapons", start=1, end=9)])
    db, _ = library(tmp_path, ("ship", "Among Us", ship), ("other", "Sample Game", happened()))
    assert filtered(db, "weapons on the ground", 5) is None and filtered(db, "funny part at the end", 5) is None
    assert [row["match_title"] for row in filtered(db, "weapons", 5)] == ["Weapons"]


def test_match_results_and_real_races_come_first(tmp_path):
    def won(name, **extra):
        return (name, "Valorant", happened(("victory", 30, extra), map="Lotus"))
    db, found = library(tmp_path, won("match", level="match"), won("round", level="round"), won("plain"),
                        ("race", "Forza Horizon 6", happened(race_name="Sample Circuit")), ("drive", "Forza Horizon 6", happened()))
    order = lambda query: [row["filename"] for row in filtered(db, query, 9)]
    assert order("wins")[0] == "match.mp4" and len(order("wins")) == 3
    assert found("match won") == {"match", "plain"} and found("round won") == {"round", "plain"}
    assert order("racing") == ["race.mp4", "drive.mp4"]


def test_searches_read_like_speech(tmp_path):
    _, found = library(
        tmp_path,
        ("lost", "Valorant", happened(("death", 20, {}), ("defeat", 30, {}), map="Pearl")),
        ("won", "Valorant", happened(("victory", 30, dict(result="match")), map="Lotus")),
        ("box", "Fortnite", happened(("kill", 9, {}), map="Sample Box Fights")))
    assert found("games I lost") == {"lost"} and found("all my wins") == {"won"}
    assert found("killed by a player") == {"lost"} and found("box fight kills") == {"box"}


def test_result_markers_reach_the_title():
    match = happened(("defeat", 5, dict(result="match")), map="Lotus")
    match["events"][0]["title"] = "Match defeat"
    assert described("Valorant", match)["title"] == "Match lost on Lotus"
    # A round banner always belongs to the match being played.
    opening = happened(("defeat", 1, dict(result="round")), ("buy phase", 30, {}), map="Lotus",
                       areas=[dict(name="A Root", start=31, end=40)])
    stored = described("Valorant", opening)
    assert stored["title"] == "Round lost on Lotus" and "map" not in stored["events"][0]
    assert "level" not in stored["events"][1]


def test_a_result_read_on_screen_reaches_the_title():
    def title(*words):
        rows = [([], {"text": [word]}) for word in ("", *(w for w in words for _ in range(4)), "")]
        stored = described("Valorant", dict(facts("Valorant", seen(*rows)), map="Lotus"))
        return stored["title"], [e["level"] for e in stored["events"]]
    assert title("WON") == ("Round won on Lotus", ["round"])
    assert title("LOST", "DEFEAT") == ("Match lost on Lotus", ["round", "match"])
    assert title("VICTORY") == ("Match won on Lotus", ["match"])


@pytest.mark.parametrize("game,lines,cause", [
    ("Fortnite", ["you eliminated zorblax", "killed by"], ["Zorblax"]),
    ("Overwatch", ["you eliminated zorblax", "killed by"], ["Zorblax"]),
    ("Marvel Rivals", ["DEFEATED BY Zorblax", "killed by"], ["Zorblax"]),
    ("Valorant", ["CLUTCH", "Killed by Zorblax"], ["Zorblax"])])
def test_names_read_by_the_event_rules_stay_private(game, lines, cause):
    sample = dict(text=lines, cause=cause, award=dict(names=["zorblax"], rows=[["enemy", "zorblax"]], watching="zorblax"))
    info = facts(game, seen(*[([], {"text": [""]})] * 4, *[([], dict(sample)) for _ in range(6)]))
    assert info["events"] and "zorblax" not in json.dumps(hud.describe({}, game, {}, info, 60)).casefold()


def test_new_readers_refresh_a_finished_clip_without_its_models(tmp_path, monkeypatch):
    db, path, calls = Storage(tmp_path / "data"), tmp_path / "Valorant__2026-01-04__10-20-30.mp4", []
    path.write_bytes(b"clip")
    clip, job, _ = db.discover_clip(path, fingerprint_file(path))
    replies = dict(probe=lambda *a: ProbeResult(3, 1, {"game": "VALORANT"}), extract_frames=lambda *a: [path] * 12,
                   extract_audio=lambda *a: [path], extract_thumbnail=lambda *a: a[2])
    for name, reply in replies.items():
        monkeypatch.setattr(FFmpegMedia, name, reply)
    monkeypatch.setattr(games, "visual_vote", lambda paths: "Valorant")
    monkeypatch.setattr(hud, "ocr_path", lambda: "tesseract")
    monkeypatch.setattr(hud, "scan", lambda *a, **k: calls.append("scan") or happened(map="Lotus", observations=[]))
    models = FakeVisionProvider(), FakeTranscriptionProvider()
    for model, name in zip(models, ("analyze", "transcribe")):
        monkeypatch.setattr(model, name, lambda *a, name=name, real=getattr(model, name): calls.append(name) or real(*a))
    for version, expected in (("old", {"scan", "analyze", "transcribe"}), ("new", {"scan"}), ("new", set())):
        monkeypatch.setattr(places, "VERSION", version)
        assert IndexEngine(db, FFmpegMedia(), *models, FakeEmbeddingProvider()).run_job(job)["state"] == "complete"
        assert set(calls) == expected
        calls.clear()
