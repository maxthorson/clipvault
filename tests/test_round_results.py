import pytest
from PIL import Image, ImageDraw, ImageFont

from clipvault import hud
from clipvault.domain import ClipEvidence


def segments(*groups):
    return [ClipEvidence(onscreen_text=list(lines)) for lines in groups]


def printed(*lines, frames=60):
    """On-screen text that stayed up for the whole clip, as the HUD artifact stores it."""
    return hud.pack([{"time": i/2, "text": list(lines)} for i in range(frames)])


def results(groups, events=(), game="valorant", text=("R0UND TEAM ELIMINATI0N", "TEAM ELIMINATFD")):
    facts = {"events": list(events), "observations": [], "game": game, "raw": printed(*text)}
    found = hud.corroborate(facts, segments(*groups), 3)["events"]
    return [(e["type"], e["start"], e["scope"]) for e in found]


@pytest.mark.parametrize("groups,expected", [
    ([[], ["WON", "ROUND TEAM ELIMINATION"]], [("victory", 3, "match")]),
    ([["LOST\nTEAM ELIMINATED"]], [("defeat", 0, "match")]),
    ([["WON"], ["WON", "BUY PHASE"], ["WON"]], [("victory", 0, "match")]),
    ([["WON", "ALLIES 5"], ["VICTORY"]], [("victory", 0, "match")]),
])
def test_supported_round_result_survives_an_ocr_miss(groups, expected):
    assert results(groups) == expected


@pytest.mark.parametrize("groups", [
    [["WON"]],                          # one bare word
    [["WON"], [], ["WON"]],             # not consecutive
    [["WON"], ["DEFEAT"]],
    [["WON", "LOST"], ["WON", "LOST"]], # contradictory
    [["WON", "TEAM ELIMINATED"]],       # subtitle belongs to a loss
    [["we won that", "TEAM ELIMINATED"]],
])
def test_unsupported_round_result_stays_empty(groups):
    assert results(groups) == []


def test_round_result_is_valorant_only_and_defers_to_hud_text():
    assert results([["WON"], ["WON"]], game="fortnite") == []
    seen = hud._event("defeat", 2.0, "match", "HUD")
    assert results([["WON"], ["WON"]], [seen]) == [("defeat", 2.0, "match")]


@pytest.mark.parametrize("groups,label,text", [
    ([["WON", "ENEMY TEAM ELIMINATED"]], "victory", "ENEMV TEAM ELIMINATFD"),
    ([["LOST"], ["LOST"]], "defeat", "TEAM ELIMNATED"),
    ([["BUY PHASE"], ["BUY PHASE"]], "buy phase", "BUV PHASF"),
    ([["MATCH REPLAY"], ["MATCH REPLAY"]], "match replay", "MATE H REPLAY"),
])
def test_vision_alone_never_makes_an_event(groups, label, text):
    """The model can invent a likely phrase, even in two groups running."""
    assert [event[0] for event in results(groups, text=[text])] == [label]
    assert results(groups, text=["SPONSORED CASE", "ONE OF THE TEAMS"]) == []
    # Without the on-screen reader there is nothing to check against.
    facts = {"events": [], "observations": [], "game": "valorant", "ocr": False}
    assert hud.corroborate(facts, segments(*groups), 3)["events"] == []


@pytest.mark.parametrize("groups,label,text", [
    ([["MATCH REPLAY"], ["MATCH REPLAY"]], "match replay", "MATCH REPLAY 01:22 / 14:30"),
    ([["BUY PHASE"], ["BUY PHASE"]], "buy phase", "BUY PHASE - PRESS B TO OPEN SHOP"),
])
def test_a_phrase_printed_inside_a_longer_line_is_a_trace(groups, label, text):
    assert [event[0] for event in results(groups, text=[text])] == [label]


def test_one_word_inside_a_longer_line_is_no_trace():
    assert results([["WON"], ["WON"]], text=["we won that one easily"]) == []


def test_a_trace_from_another_moment_is_no_support():
    rows = [{"time": i/2, "text": ["TEAM ELIMINATED"] if i > 40 else []} for i in range(60)]
    facts = {"events": [], "observations": [], "game": "valorant", "raw": hud.pack(rows)}
    assert hud.corroborate(facts, segments(["LOST"], ["LOST"]), 3)["events"] == []


@pytest.mark.skipif(not hud.ocr_path(), reason="Tesseract is not installed")
@pytest.mark.parametrize("word,label,color", [
    ("WON", "victory", (70, 150, 130)), ("LOST", "defeat", (190, 80, 85)),
    ("CLUTCH", "clutch", (120, 150, 120)),
])
def test_banner_letters_are_read_whole(tmp_path, word, label, color):
    image = Image.new("RGB", (1920, 1080), (60, 70, 60))
    draw = ImageDraw.Draw(image)
    draw.rectangle((831, 135, 1089, 279), fill=color)
    draw.text((960, 197), word, font=ImageFont.load_default(84), fill="white", anchor="mm")
    path = tmp_path / "frame.png"
    image.save(path)
    lines, _, _ = hud._observe(path, "valorant")
    assert label in {hud.classify(line) for line in lines}
