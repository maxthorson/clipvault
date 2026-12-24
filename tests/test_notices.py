"""Each game's own wordings, one kill per victim, and the recorder's marks. Every name is invented."""
import pytest

from clipvault import hud
from clipvault.domain import ClipEvidence


def capture(*rows):
    return [{"time": i / 2, "text": [row] if isinstance(row, str) else row} for i, row in enumerate(rows)]


def found(game, *rows, segments=()):
    facts = hud.corroborate(hud.analyze(capture(*rows), game, segments=segments), list(segments), 3)
    return [(e["type"], e["start"], e["scope"]) for e in facts["events"]]


@pytest.mark.parametrize("game,line,event", [
    ("GTA V", "WASTED", "death"), ("Grand Theft Auto V", "WASTED", "death"), ("Red Dead Redemption 2", "DEAD", "death"),
    ("Elden Ring", "YOU DIED", "death"), ("DayZ", "YOU ARE DEAD", "death"), ("Rust", "YOU'RE DEAD", "death"),
    ("Terraria", "You were slain", "death"), ("PUBG", "QuietFern killed you with M416", "death"),
    ("Rust", "You were killed by QuietFern", "death"), ("Halo Infinite", "You have been killed by QuietFern", "death"),
    ("Elden Ring", "GREAT ENEMY FELLED", "victory"), ("Apex Legends", "YOU ARE THE CHAMPIONS", "victory"),
    ("PUBG", "You killed QuietFern with M416", "kill"), ("Rust", "You killed Quiet Fern", "kill"),
    ("Apex Legends", "ELIMINATED QuietFern", "kill"), ("Minecraft", "You killed QuietFern", "kill"),
    ("Call of Duty", "ENEMY KILLED", "kill"), ("Smite", "You have slain QuietFern", "kill"),
    ("Halo Infinite", "DOUBLE KILL", "double kill"),
])
def test_games_word_the_same_event_differently(game, line, event):
    assert found(game, "", line, line, line) == [(event, .5, "match" if event == "victory" else "player")]


@pytest.mark.parametrize("game,line", [
    ("Vein", "WASTED"), ("GTA V", "wasted"), ("Vein", "DEAD"), ("Rust", "you're dead"), ("Vein", "ENEMY KILLED"),
    ("Rust", "ELIMINATED QuietFern"), ("Vein", "You killed my father"), ("Vein", "You killed him"),
    ("Vein", "You killed Arthur and you will pay"), ("Vein", "He killed you"), ("Vein", "You killed everyone here"),
    ("PUBG", "QuietFern killed SlowMoss with M416"),
    ("Counter-Strike 2", "You killed a teammate"), ("League of Legends", "DOUBLE KILL QuietFern"),
])
def test_speech_feeds_and_other_games_wordings_are_not_events(game, line):
    assert found(game, "", line, line, line) == []


def kills(game, *rows):
    return [e["start"] for e in hud.analyze(capture(*rows), game)["events"] if e["type"] == "kill"]


def test_quick_kills_in_any_game_are_counted_by_victim():
    one, two, three = (f"You killed {name} with M416" for name in ("QuietFern", "SlowMoss", "Brindle"))
    assert kills("PUBG", "", one, [one, two], [one, two], [two, three], three) == [.5, 1, 2]
    # Misread letters are still the same victim, and a notice from before the clip is no kill.
    assert kills("PUBG", "", one, one.replace("Fern", "Fem"), one) == [.5]
    assert kills("PUBG", one, one, one) == []
    # Without a steady name there is still one kill.
    assert kills("PUBG", "", "You killed QuietFern", "You killed Zzxw", "") == [.5]


def marked(events, *markers, game="Counter-Strike 2"):
    rows = [{"type": label, "start": t, "scope": "player", "source": "HUD", "title": label} for label, t in events]
    facts = hud.recorded({"events": rows, "game": game},
                         {"media": {"markers": [{"name": name, "start": t} for name, t in markers]}})
    return [(e["type"], e["start"], e["source"]) for e in facts["events"]]


def test_a_recorder_mark_becomes_an_event_the_picture_did_not_prove():
    assert marked([], ("Kill", 4), ("Round won", 9), ("Clip saved", 12), ("Eliminated", 5), ("Headshot", 6)) == [
        ("kill", 4.0, "recorder"), ("victory", 9.0, "recorder")]
    # One mark confirms one event. The third kill was missing on screen.
    assert marked([("kill", 4.5), ("kill", 6)], ("Kill", 4), ("Kill", 5.4), ("Kill", 6.2)) == [
        ("kill", 4.5, "HUD"), ("kill", 5.4, "recorder"), ("kill", 6, "HUD")]
    # Clocks that never agree would count every kill twice.
    assert marked([("kill", 4), ("kill", 9)], ("Kill", 24), ("Kill", 29)) == [("kill", 4, "HUD"), ("kill", 9, "HUD")]
    assert marked([("kill", 4)]) == [("kill", 4, "HUD")]
    assert hud.recorded({"events": []}, {}) == {"events": []}


def test_a_local_notice_may_differ_by_a_letter_between_the_two_readers():
    segment = ClipEvidence(onscreen_text=["You vanquished Brindle"], notable=["kill|You vanquished Brindle"])
    assert found("Vein", "", "You vanqulshed Brindle", "You vanqulshed Brindle", segments=[segment]) == [
        ("kill", .5, "player")]
    assert found("Vein", "", "vanquished by Brindle", "vanquished by Brindle", segments=[segment]) == []
