"""Regressions found by viewing frames. Every name here is invented."""
import json

import pytest

from clipvault import games, hud, ocr, player_events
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
    return [(e["type"], e.get("detail")) for e in hud.analyze(capture("", *rows), game)["events"]]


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
    assert found("Overwatch", "", *rows) == [("kill", .5, "player"), ("kill", 1, "player")]
    # An assist and an elimination on the same player are one credit.
    both = [kill, "you assisted RIVALONE"]
    assert found("Overwatch", "", both, both) == [("kill", .5, "player")]
    # Notices during the kill cam belong to the killer, also once its title fades.
    assert found("Overwatch", "", ["killed by", kill], ["killed by", kill], [kill], [kill]) == [("death", .5, "player")]


def test_kill_cam_keeps_the_death():
    assert found("Another arena", "", *[["KILL CAM", "Eliminated by Rival", "You killed target"]] * 2) == [
        ("death", .5, "player")]


def test_winning_subtitle_proves_a_round_when_the_word_is_unread():
    line = "ENEMY TEAM ELIMINATED"
    assert found("Valorant", "", line, line) == [("victory", .5, "match")]
    assert found("Valorant", "", line) == []
    # The losing line could be the winning one with its first word missing.
    assert found("Valorant", "", "TEAM ELIMINATED", "TEAM ELIMINATED") == []
    assert found("Fortnite", "", line, line) == []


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
    assert player_events.named("Marshlantern", "it Marshlantem")
    assert not player_events.named("Quiet Fern", "Quick Finn")
    assert not player_events.named("ab", "ab")


def test_spellings_of_one_killer_are_counted_together():
    def row(*names):
        return {"text": ["killed by"], "cause": list(names)}
    assert deaths("Overwatch", row("RIVALONE", "RIVALONE"), row("RIVALQNE"), row("RIVALOME", "OTHER")) == [
        ("death", "RIVALONE")]
    assert deaths("Overwatch", row("RIVALONE", "SOMEBODY"), row("RIVALQNE", "SOMEB0DY")) == [("death", None)]


@pytest.mark.parametrize("game,line", [
    ("Valorant", "DEFEAT"), ("Marvel Rivals", "DEFEAT"), ("Overwatch", "DEFEAT")])
def test_one_unbroken_result_screen_is_one_event(game, line):
    segments = [ClipEvidence(onscreen_text=[line])] * 14
    # Tabs and a scoreboard cover it now and then.
    rows = [line if i % 11 else "" for i in range(1, 80)]
    assert found(game, *rows, "", "", segments=segments) == [("defeat", 0, "match")]


def test_a_match_result_is_distinct_from_a_round_result():
    rows = ["", "WON", "WON", *[""] * 20, "WON", "WON", "", "VICTORY", "VICTORY", *[""] * 18, "VICTORY", "VICTORY"]
    events = hud.analyze(capture(*rows), "Valorant")["events"]
    assert [(e["type"], e["start"], e["result"], e["title"]) for e in events] == [
        ("victory", .5, "round", "Round won"), ("victory", 11.5, "round", "Round won"),
        ("victory", 13, "match", "Match victory")]


def test_what_was_under_way_at_the_first_frame_is_no_event():
    assert found("Another arena", *["You were killed"] * 4) == []
    assert found("Overwatch", *["you eliminated RIVALONE"] * 4) == []
    assert found("Fortnite", *["you eliminated RIVALONE"] * 4) == []
    assert found("Marvel Rivals", *[{"feed": [90]}] * 4) == []
    segment = ClipEvidence(onscreen_text=["You were killed"], notable=["death|You were killed"])
    assert found("Another arena", *["You were killed"] * 4, segments=[segment]) == []
    # A result still holds.
    assert found("Marvel Rivals", *["DEFEAT"] * 4) == [("defeat", 0, "match")]


def test_flawless_takes_its_winner_from_the_score_or_none():
    def rows(before, after):
        return [*[{"score": before} if before else {}] * 20, *[{"text": ["'FLAWLESS"]}] * 3,
                *[{"score": after} if after else {}] * 10]
    assert found("Valorant", *rows((3, 2), (4, 2))) == [("victory", 10, "match")]
    assert found("Valorant", *rows((3, 2), (3, 3))) == [("defeat", 10, "match")]
    for before, after in (((3, 2), (3, 2)), ((3, 2), (5, 2)), ((3, 2), (4, 3)), (None, (4, 2)), ((3, 2), None)):
        assert found("Valorant", *rows(before, after)) == []


def test_flawless_in_the_last_moment_uses_the_score_that_just_changed():
    def rows(*last):
        return [*[{"score": (2, 4)}] * 20, *[{"score": s} for s in last], {"text": ["FLAWLESS"], "score": last[-1]}]
    assert found("Valorant", *rows((3, 4), (3, 4))) == [("victory", 11, "match")]
    assert found("Valorant", *rows((2, 4), (2, 5), (2, 5))) == [("defeat", 11.5, "match")]
    assert found("Valorant", *rows((2, 4), (3, 4))) == []
    assert found("Valorant", *rows((2, 4), (2, 4))) == []


def kills(game, *rows):
    return [e["start"] for e in hud.analyze(capture(*rows), game)["events"] if e["type"] == "kill"]


def test_two_valorant_rows_at_once_are_two_kills():
    one, two, three = [1, 300, 1], [2, 340, 1], [0, 300, 1]
    both = {"kills": [one, two], "medal": True}
    assert kills("Valorant", {}, both, both, {"kills": [three, [1, 340, 1]]}) == [.5, .5]


def test_a_valorant_medal_may_be_late_or_missing_but_not_for_a_watched_teammate():
    row = {"kills": [[0, 300, 1]]}
    assert kills("Valorant", {}, row, row, dict(row, medal=True)) == [.5]
    assert kills("Valorant", {}, row, row, row) == [.5]
    assert kills("Valorant", {}, row, row) == []
    assert kills("Valorant", {}, row, dict(row, watching="Quiet Fern"), row, row) == []
    # A blank frame does not start the same row again.
    assert kills("Valorant", {}, row, row, {}, {}, row, row) == [.5]


def test_the_same_victim_can_die_twice_within_seconds():
    row, medal = {"kills": [[0, 300, 1]]}, {"kills": [[0, 300, 1]], "medal": True}
    assert kills("Valorant", {}, row, medal, {}, {}, {}, row, medal) == [.5, 3]


def feed_row(sign, *, cover=0):
    """A kill feed row of flat colors with the yellow outline on the local side."""
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), (70, 80, 90))
    draw = ImageDraw.Draw(image)
    top, seam = 98, 1650
    teal, red = ((80, 190, 160), (225, 80, 80))[::sign]
    draw.rectangle((1480, top, seam-1, top+32), fill=teal)
    draw.rectangle((seam, top, 1890, top+32), fill=red)
    side = (1480, seam-1) if sign > 0 else (seam, 1890)
    for y in (top, top+31):
        draw.rectangle((side[0], y, side[1], y+1), fill=(235, 235, 110))
    if cover:
        draw.rectangle((1890-cover, top-6, 1910, top+45), fill=(20, 20, 24))
    return image


def test_a_valorant_death_under_an_overlay_is_still_read():
    assert [len(player_events.valorant(feed_row(sign))[key]) for sign, key in ((1, "kills"), (-1, "deaths"))] == [1, 1]
    covered = player_events.valorant(feed_row(-1, cover=90))
    assert len(covered["deaths"]) == 1 and not covered["kills"]


def shown(image, *, down=0, scale=1.0, height=1080):
    """The same feed lower on the screen, in another HUD size or a smaller video."""
    from PIL import Image
    corner = image.crop((1300, 40, 1920, 300))
    corner = corner.resize((round(620*scale), round(260*scale)), Image.Resampling.LANCZOS)
    page = Image.new("RGB", (1920, 1080), (70, 80, 90))
    page.paste(corner, (1920-corner.width, 40+down))
    return page.resize((height*16//9, height), Image.Resampling.LANCZOS).resize((1920, 1080))


@pytest.mark.parametrize("sign,key", [(1, "kills"), (-1, "deaths")])
@pytest.mark.parametrize("change", [
    *[{"down": n} for n in range(-10, 39, 4)], {"scale": .9}, {"scale": 1.1}, {"scale": 1.2}, {"height": 720}])
def test_a_valorant_row_is_found_wherever_the_feed_puts_it(sign, key, change):
    rows = player_events.valorant(shown(feed_row(sign), **change))
    assert [row[2] for row in rows[key]] == [1] and not rows["deaths" if sign > 0 else "kills"]


def test_a_valorant_row_that_belongs_to_someone_else_stays_out_wherever_it_is():
    from PIL import Image
    import numpy as np
    image = np.asarray(feed_row(1)).copy()
    image[(image == (235, 235, 110)).all(axis=2)] = (80, 190, 160)
    for down in range(-10, 39, 4):
        rows = player_events.valorant(shown(Image.fromarray(image), down=down))
        assert not rows["kills"] and not rows["deaths"]


def test_a_faint_valorant_row_counts_only_with_a_lasting_medal_of_its_own():
    faint = {"kills": [[0, 300, 0]]}
    medal = dict(faint, medal=True)
    assert kills("Valorant", {}, faint, medal, medal) == [.5]
    assert kills("Valorant", {}, faint, faint, medal) == []
    assert kills("Valorant", {}, medal, medal) == []
    assert kills("Valorant", {}, faint, dict(medal, watching="Quiet Fern"), medal, medal) == []
    # The medal belongs to the clear row beside it.
    both = {"kills": [[0, 300, 1], [1, 340, 0]], "medal": True}
    assert kills("Valorant", {}, both, both, both) == [.5]
    one = {"kills": [[0, 300, 0]], "medal": True}
    assert kills("Valorant", {}, one, {"kills": [[0, 300, 1]], "medal": True}) == [.5]


def rivals_row(*, down=0, scale=1.0, sign=1):
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (620, 300), (60, 66, 74))
    draw = ImageDraw.Draw(image)
    draw.rectangle((260, 38, 560, 63), fill=(226, 227, 231))
    for left, ink in zip((275, 445), ((30, 50, 110), (170, 30, 40))[::sign]):
        for x in range(left, left+90, 12):
            draw.rectangle((x, 44, x+6, 56), fill=ink)
    image = image.resize((round(620*scale), round(300*scale)), Image.Resampling.LANCZOS)
    page = Image.new("RGB", (1920, 1080), (60, 66, 74))
    page.paste(image, (1920-image.width, down))
    return page


@pytest.mark.parametrize("change", [*[{"down": n} for n in range(-10, 40, 5)], {"scale": .9}, {"scale": 1.15}])
def test_a_rivals_knockout_is_found_wherever_the_feed_puts_it(change):
    assert len(player_events.rivals_feed(rivals_row(**change))) == 1
    assert player_events.rivals_feed(rivals_row(sign=-1, **change)) == []


def lettering(text, box, size, color="white", ground=(60, 70, 80)):
    from PIL import Image, ImageDraw, ImageFont
    image = Image.new("RGB", (1920, 1080), ground)
    draw = ImageDraw.Draw(image)
    font = ImageFont.load_default(size)
    left, top, right, bottom = draw.textbbox((0, 0), text, font=font)
    draw.text(((box[0]+box[2]-left-right)/2, (box[1]+box[3]-top-bottom)/2), text, font=font, fill=color)
    return image


def read_valorant(image, tmp_path):
    path = tmp_path / "frame.png"
    image.save(path)
    from PIL import Image
    lines = []
    with Image.open(path) as frame:
        lines += hud._valorant_banner(frame.convert("RGB"), lambda box: _white(frame.crop(box)), ocr.read)
    return lines


def _white(crop):
    return crop.convert("L").point(lambda v: 0 if v > 193 else 255)


@pytest.mark.parametrize("word", ["VICTORY", "DEFEAT"])
def test_the_large_match_result_is_read(tmp_path, word):
    image = lettering(word, (560, 480, 1360, 600), 165)
    assert read_valorant(image, tmp_path) == [word]


def test_a_blank_valorant_frame_starts_no_ocr():
    read = lambda *a: pytest.fail("OCR on an empty crop")
    image = lettering("", (0, 0, 9, 9), 20)
    assert hud._valorant_banner(image, lambda box: _white(image.crop(box)), read) == []


def test_fortnite_kills_are_tracked_per_victim():
    one, two = "you eliminated RIVALONE", "you eliminated SOMEBODY"
    assert kills("Fortnite", "", one, one, [one, two], two, two, "", "") == [.5, 1.5]
    # Spellings, a medal without a name and a short gap stay one kill.
    assert kills("Fortnite", "", one, "you eliminated", "", "you eliminated RIVALQNE", one) == [.5]
    assert kills("Fortnite", "", one, "", "") == []


def test_a_fortnite_knockdown_dates_the_kill_that_follows():
    knock, kill = "you knocked down", "you eliminated RIVALONE"
    assert kills("Fortnite", "", knock, knock, knock, "", kill, kill) == [.5]
    assert kills("Fortnite", "", knock, knock, knock, "", "") == []
    assert kills("Fortnite", "", knock, *[""] * 9, kill, kill) == [5.5]


def test_one_fortnite_swing_can_defeat_two():
    line = "you eliminated RIVALONE"
    feed = [[150, 300, 380], [175, 300, 420]]
    rows = [{}, {"text": [line], "feed": feed}, {"text": [line], "feed": feed}, {"text": [line]}]
    assert kills("Fortnite", *rows) == [.5, .5]
    # Bright scenery can hide one of the lines for a moment, but not both kills.
    rows[1] = dict(rows[1], feed=feed[:1])
    assert kills("Fortnite", *rows[:3], rows[2]) == [.5, .5]
    # One line whose width is read in two ways is never seen beside itself.
    split = [{"text": [line], "feed": [[150, 300, right]]} for right in (380, 400, 380, 400)]
    assert kills("Fortnite", {}, *split) == [.5]
    # Feed lines alone, without the player's own notice, prove nothing.
    assert kills("Fortnite", {}, {"feed": feed}, {"feed": feed}) == []


def test_the_fortnite_feed_settles_a_misread_name_and_a_late_notice():
    def row(line, *feed):
        return {"text": [line] if line else [], "feed": [list(f) for f in feed]}
    one, two, lone, ltwo = "you eliminated RIVALONE", "you eliminated Zunget", (177, 228, 283), (203, 228, 325)
    assert kills("Fortnite", {}, row(one, lone), row(one, lone), row(two, lone), row(two, lone)) == [.5]
    assert kills("Fortnite", {}, row(one, lone), row(one, lone), row(two, lone, ltwo), row(two, lone, ltwo)) == [.5, 1.5]
    assert kills("Fortnite", {}, row("", lone), row("", lone), row(one, lone), row(one, lone)) == [.5]


def test_an_emptied_fortnite_bar_is_a_death():
    alive, empty = {"health": "alive"}, {"health": "empty"}
    assert found("Fortnite", alive, alive, empty, empty, empty, alive) == [("death", 1, "player")]
    assert found("Fortnite", alive, empty, {}, {}) == [("death", .5, "player")]
    assert found("Fortnite", alive, empty, alive, alive) == []          # one odd frame
    assert found("Fortnite", empty, empty, alive, alive) == []          # before the clip
    assert found("Fortnite", alive, {}, {}, {}, {}, empty, empty) == []  # the fall was not seen
    # Hidden for a while and never full in between, so it is the same death.
    assert found("Fortnite", alive, empty, *[{}] * 7, empty, empty, alive) == [("death", .5, "player")]
    panel = dict(empty, text=["ELIMINATED BY"])
    assert found("Fortnite", alive, empty, panel, panel, panel, alive) == [("death", .5, "player")]


def fortnite_bar(ground, bar, *, below=None):
    """The white cross and an empty health bar over one color of ground."""
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), ground)
    draw = ImageDraw.Draw(image)
    if below:
        draw.rectangle((0, 992, 1919, 1079), fill=below)
    draw.rectangle((72, 966, 395, 992), fill=bar)
    draw.rectangle((46, 970, 54, 990), fill="white")
    return image


def test_an_empty_fortnite_bar_is_read_over_bright_ground():
    empty = player_events.fortnite_health
    assert empty(fortnite_bar((235, 125, 20), (100, 40, 18))) == "empty"
    assert empty(fortnite_bar((90, 100, 110), (75, 50, 60))) == "empty"
    # Dark ground that starts at the height of the bar is no bar.
    assert empty(fortnite_bar((235, 125, 20), (100, 40, 18), below=(100, 40, 18))) == ""
    # Neither is plain ground, dark or bright.
    assert empty(fortnite_bar((100, 40, 18), (100, 40, 18))) == ""
    assert empty(fortnite_bar((235, 125, 20), (235, 125, 20))) == ""


def fortnite_award(caps, heading, *, ground=(250, 200, 90), plate=(30, 30, 40)):
    """A medal whose red caps and white heading fill these shares of their places."""
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), ground)
    draw = ImageDraw.Draw(image)
    draw.rectangle((884, 806, 1035, 857), fill=plate)
    for left in (848, 1036):
        if caps:
            draw.rectangle((left, 808, left + 35, 808 + round(50*caps) - 1), fill=(200, 40, 50))
    draw.rectangle((860, 778, 860 + round(200*heading) - 1, 803), fill="white")
    return image


@pytest.mark.parametrize("caps,heading,seen", [
    (.4, .12, True), (.22, .24, True),      # a normal medal, and one washed out by bright scenery
    (.22, .12, False), (.4, .04, False), (.1, .3, False), (0, .3, False),
])
def test_a_washed_out_fortnite_medal_needs_a_clear_heading(caps, heading, seen):
    assert player_events.fortnite_medal(fortnite_award(caps, heading)) is seen
    assert not player_events.fortnite_medal(fortnite_award(caps, heading, plate=(180, 180, 180)))


@pytest.mark.parametrize("words,won", [
    ("#1 VICTORY ROYALE", True), ("#1 VICTORY rovme", True), ("VICTORY rovai", True),
    ("VICTORY", False), ("VICTORY round", False), ("VICTORY crown", False),
    ("rovale", False), ("vicar rovme", False), ("victim rovai", False),
])
def test_a_victory_royale_needs_one_clear_word_and_a_trace_of_the_other(words, won):
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), (60, 70, 80))
    draw = ImageDraw.Draw(image)
    for x in range(760, 1160, 24):  # strokes that look like lettering
        draw.rectangle((x, 180, x + 9, 260), fill="white")
    asked = []
    lines = player_events.fortnite(image, lambda page, mode: asked.append(page) or [words])
    assert asked and ("victory royale" in lines) is won


def test_one_frame_of_a_royale_banner_is_not_enough():
    assert found("Fortnite", *[""] * 4, "victory royale", *[""] * 4) == []
    assert found("Fortnite", *[""] * 4, *["victory royale"] * 2, *[""] * 4) == [("victory", 2, "match")]


def test_rivals_rows_are_told_apart_by_their_left_edge():
    assert kills("Marvel Rivals", {}, {"feed": [90]}, {"feed": [92, 140]}, {"feed": [140]}, {}) == [.5, 1]
    assert kills("Marvel Rivals", {}, {"feed": [90]}, {}) == []


def test_an_overwatch_box_is_found_on_orange_ground():
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), (215, 120, 40))
    ImageDraw.Draw(image).rectangle((860, 770, 1060, 800), fill=(200, 40, 60))
    seen = []
    player_events.overwatch(image, lambda crop, mode: seen.append(crop.size) or ["RIVALONE 100"])
    assert len(seen) == 1


def notice(verb, color, *, bright=False):
    """The line under the crosshair, drawn as a white block and a colored one."""
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), (60, 70, 80))
    draw = ImageDraw.Draw(image)
    for x in range(810, 925, 8):
        draw.rectangle((x, 664, x+4, 682), fill="white")
    for x in range(936, 1100, 8):
        draw.rectangle((x, 664, x+4, 682), fill=color)
    if bright:
        draw.rectangle((1110, 640, 1300, 702), fill="white")
    pages = iter([[verb], ["RIVALONE"]])
    return player_events._notice(image, lambda page, mode: next(pages))


def test_a_fortnite_notice_is_read_beside_bright_scenery():
    for bright in (False, True):
        assert notice("ELIMINATED", (225, 40, 40), bright=bright) == "you eliminated RIVALONE"
    assert notice("KNOCKED DOWN", (240, 200, 60)) == "you knocked down"


@pytest.mark.parametrize("ground", [(60, 70, 80), (250, 250, 250), (225, 40, 40), (240, 200, 60)])
def test_plain_scenery_starts_no_ocr_for_a_notice(ground):
    from PIL import Image
    image = Image.new("RGB", (1920, 1080), ground)
    assert player_events._notice(image, lambda *a: pytest.fail("OCR without a notice")) == ""
    image.paste((250, 250, 250), (0, 0, 960, 1080))
    assert player_events._notice(image, lambda *a: pytest.fail("OCR without a notice")) == ""


def test_the_white_overwatch_notice_dates_a_death_before_the_kill_cam():
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), (150, 110, 60))
    ImageDraw.Draw(image).rectangle((802, 750, 1118, 780), fill=(240, 240, 240))
    assert player_events.overwatch(image, lambda *a: ["A YOU WERE ELIMINATED BY RIVALONE"]) == ["you died"]
    assert player_events.overwatch(image, lambda *a: ["A HOLD TO CHANGE HERO"]) == []
    assert found("Overwatch", "", *["you died"] * 4, *[""] * 5, "killed by", "killed by") == [("death", .5, "player")]


def test_a_short_round_separates_two_buy_phases():
    rows = ["", *["BUY PHASE"] * 30, *[""] * 24, *["BUY PHASE"] * 4]
    assert [t for _, t, _ in found("Valorant", *rows)] == [.5, 27.5]


def counter_strike_feed(*rows, ground=(70, 80, 90)):
    """Kill feed rows as (kind, left edge), from the top right corner down."""
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1920, 1080), ground)
    draw = ImageDraw.Draw(image)
    for i, (kind, left) in enumerate(rows):
        top = 75 + 34*i
        fill = (90, 25, 25) if kind == "death" else tuple(round(c*.3) for c in ground)
        draw.rectangle((left, top, 1910, top+30), fill=fill)
        if kind == "kill":
            draw.rectangle((left, top, 1910, top+30), outline=(225, 0, 0), width=2)
        for x in (left+12, left+130, left+220):
            draw.rectangle((x, top+9, x+50, top+20), fill=(200, 200, 210))
    return image


@pytest.mark.parametrize("ground", [(70, 80, 90), (196, 170, 128), (150, 190, 225), (150, 80, 65)])
def test_only_the_players_own_counter_strike_rows_are_read(ground):
    image = counter_strike_feed(("plain", 1500), ("kill", 1560), ("kill", 1480), ("plain", 1650), ground=ground)
    rows = player_events.counter_strike(image)
    assert [round((left+1100)/10) for left in rows["feed"]] == [156, 148] and rows["fallen"] == []
    small = image.resize((1280, 720), 1).resize((1920, 1080))
    assert len(player_events.counter_strike(small)["feed"]) == 2


def test_a_counter_strike_death_is_a_dark_red_row():
    rows = player_events.counter_strike(counter_strike_feed(("plain", 1500), ("death", 1600)))
    assert rows["feed"] == [] and len(rows["fallen"]) == 1
    assert player_events.counter_strike(counter_strike_feed()) == {"feed": [], "fallen": []}


def test_counter_strike_counts_no_kill_of_a_watched_teammate():
    first, second, death = {"feed": [460]}, {"feed": [460, 380]}, {"fallen": [500]}
    def events(*rows):
        return [(e["type"], e["start"]) for e in hud.analyze(capture(*rows), "Counter-Strike 2")["events"]
                if e["scope"] == "player"]
    assert events({}, first, first, second, second) == [("kill", .5), ("kill", 1.5)]
    assert events(first, first, first) == []
    assert events({}, death, death, death, first, first) == [("death", .5)]
    assert events({}, death, death, death, "BUY PHASE", "BUY PHASE", first, first) == [("death", .5), ("kill", 3)]


def rivals_banner(word, *, back=(60, 70, 90)):
    """The result banner of Marvel Rivals: large white letters, slanted and tilted, over a yellow slash."""
    from PIL import Image, ImageDraw, ImageFont
    letters = Image.new("L", (1920, 1080), 0)
    ImageDraw.Draw(letters).text((950, 567), word, font=ImageFont.load_default(230), fill=255, anchor="mm",
                                 stroke_width=5, stroke_fill=255)
    letters = letters.transform(letters.size, Image.Transform.AFFINE, (1, .19, -.19*567, 0, 1, 0),
                                Image.Resampling.BICUBIC).rotate(1.3, Image.Resampling.BICUBIC, center=(950, 567))
    image = Image.new("RGB", (1920, 1080), back)
    ImageDraw.Draw(image).polygon([(300, 560), (1700, 500), (1650, 690), (350, 740)], fill=(240, 210, 40))
    image.paste((250, 245, 250), (0, 0), letters)
    return image


def said(*lines):
    return lambda image, mode=6: list(lines)


@pytest.mark.skipif(not ocr.path(), reason="Tesseract is not installed")
@pytest.mark.parametrize("word,label", [("VICTORY", "victory"), ("DEFEAT", "defeat"), ("OVERTIME", "")])
def test_the_slanted_rivals_result_is_read(word, label):
    assert player_events.rivals_result(rivals_banner(word), ocr.read) == label


@pytest.mark.parametrize("text,label", [
    ("VICTORY", "victory"), ("'VICTORY", "victory"), ("yICTORY", "victory"), ("VICTOR", "victory"),
    ("VIETORV", ""), ("HISTORY", ""), ("FACTORY", ""), ("DEFEAT", "defeat"), ("DEFEAI", ""), ("DEFEATED", ""), ("", "")])
def test_a_rivals_result_allows_one_wrong_letter_in_victory_only(text, label):
    assert player_events.rivals_result(rivals_banner("VICTORY"), said(text)) == label


def test_a_frame_without_large_lettering_is_not_read():
    from PIL import Image

    def read(image, mode=6):
        raise AssertionError("Tesseract was started")
    for shade in ((60, 70, 90), (250, 250, 250)):
        assert player_events.rivals_result(Image.new("RGB", (1920, 1080), shade), read) == ""


def seen_by_vision(*groups):
    return [ClipEvidence(onscreen_text=group) for group in groups]


def test_a_rivals_banner_counts_when_the_vision_model_read_it_too():
    rows = [{}] * 7 + [{"banner": "victory"}] * 3 + [{}] * 4
    agreed = seen_by_vision([], ["Victory"], ["VICTORY", "MVP"])
    assert found("Marvel Rivals", *rows, segments=agreed) == [("victory", 3.5, "match")]
    for other in (seen_by_vision([], [], []), seen_by_vision([], ["DEFEAT"], []), seen_by_vision(["VICTORY"], [], [])):
        assert found("Marvel Rivals", *rows, segments=other) == []


def test_a_rivals_result_read_both_ways_is_one_event():
    rows = [{}] * 7 + [{"text": ["VICTORY"], "banner": "victory"}] * 3 + [{}] * 4
    assert found("Marvel Rivals", *rows, segments=seen_by_vision([], ["VICTORY"], ["VICTORY"])) == [("victory", 3.5, "match")]


@pytest.mark.parametrize("game,expected", [("marvel rivals", "victory"), ("overwatch", None)])
def test_only_rivals_frames_are_searched_for_its_banner(tmp_path, game, expected):
    rivals_banner("VICTORY").save(tmp_path / "frame.png")
    _, signals, _ = hud._observe(tmp_path / "frame.png", game, said("VICTORY"))
    assert signals.get("banner") == expected
