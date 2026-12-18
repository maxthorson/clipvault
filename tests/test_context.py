import json
from pathlib import Path

import pytest

from clipvault import games, hud, places, minimap
from clipvault.details import sections
from clipvault.domain import JobState
from clipvault.fingerprint import fingerprint_file
from clipvault.recording import recording_info
from clipvault.search import SearchService
from clipvault.storage import Storage


def captured(*lines):
    return [{"time": i/2, "text": [line]} for i,line in enumerate(lines)]


@pytest.mark.parametrize("name, pair", [
    ("Split", ["Mid Mail","Mid Vent"]), ("Fracture", ["B Bench","A Hall"]),
    ("Icebox", ["A Belt","A Nest"]), ("Lotus", ["C Mound","C Waterfall"]),
])
def test_trained_callouts(name, pair):
    assert places.infer({p: 3 for p in pair}) == (name, [])
    assert places.infer({p: 1 for p in pair}) == ("", [])


def test_ambiguous_callouts_and_visual_disagreement():
    heard = {"a elbow": 12, "a lobby": 17, "a site": 28}
    data = captured("", "")
    info = hud.analyze(data, "Valorant", heard)
    assert not info["map"] and set(info["map_candidates"]) == {"Sunset","Corrode"}
    for row in data:
        row["minimap"] = "Corrode"
    assert hud.analyze(data, "Valorant", heard)["map"] == "Corrode"
    assert not hud.analyze(data, "Valorant", {"mid mail": 4, "mid vent": 3})["map"]
    assert not minimap.consensus([{"minimap":"Ascent"},{"minimap":"Ascent"},{"minimap":"Bind"}])
    assert not places.infer({"a site":15, "a lobby":8, "attacker side spawn":10})[0]


def test_no_minimap_on_flat_background():
    pytest.importorskip("cv2")
    from PIL import Image
    assert not minimap.match(Image.new("RGB", (400,400)))
    assert len(minimap.references()) == 32


def test_named_context_is_game_specific():
    assert hud.analyze(captured("King's Row", "King’s Row"), "Overwatch")["map"] == "King's Row"
    assert not hud.analyze(captured("King's Row", "King's Row"), "Valorant")["map"]
    assert not hud.analyze(captured("Ace","Ace"), "Roblox")["events"]
    assert not games.canonical("moments.desktopModeGameName")
    assert games.identify("ASTRONEER__recording.mp4", {"game":"ASTRONEER"}, [], None)["game"] == "Astroneer"
    assert not hud.analyze(captured("Map: Wrong Menu", "Map: Wrong Menu"), "Valorant")["map"]
    assert hud.analyze(captured(*["Defend the Throne Room"]*3), "Marvel Rivals")["map"] == "Royal Palace"
    assert not hud.analyze(captured("Throne Room","Throne Room"), "Marvel Rivals")["map"]
    assert hud.analyze(captured(*["Hive 7786-0958-2481"]*3), "Fortnite")["map"] == "Pillars"
    assert not hud.analyze(captured(*["Hive 7786-0958-2481"]*2), "Fortnite")["map"]
    assert hud.analyze(captured(*["Biome: minecraft:cherry_grove"]*2), "Minecraft")["areas"][0]["name"] == "Cherry Grove"


def test_recorder_allowlist_and_decimal_rates():
    meta = dict(audio_tracks_props=[dict(name="Game", muted=False, volume=0)], is_autoclipped=False,
                hdr_enabled=False, audio_drop=0, thumbnail_path="sensitive", game_session_id="sensitive",
                gamesense_events=[{"localized_name_key":"moments.timelineEvents.savedClip","clip_timestamp":3.1}])
    raw = {"format":{"duration":"10","tags":{"STEELSERIES_META0000":json.dumps(meta)}},
           "streams":[{"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"60000/1001"},
                      {"codec_type":"audio","codec_name":"aac","sample_rate":"48000","bit_rate":"N/A"}]}
    result = recording_info(Path("example.mp4"), raw)
    media = result["media"]
    assert media["video"]["fps"] == 59.94
    assert media["markers"] == [{"name":"Clip saved","start":3.1}]
    assert "sensitive" not in json.dumps(result)
    fields = {field["label"]:field["value"] for group in sections(result) for field in group["fields"]}
    assert fields["Recorder gain"] == "0%"
    assert fields["HDR capture"] == "No"
    assert fields["Audio drops"] == "0"
    assert fields["Sample rate"] == "48 kHz"


def test_location_and_technical_search(tmp_path):
    db = Storage(tmp_path/"db")
    path = tmp_path/"record.mp4"
    path.write_bytes(b"x")
    clip,job,_ = db.discover_clip(path, fingerprint_file(path))
    rows = captured("", "You killed rival", "You killed rival", "", "", "")
    for row,place in zip(rows, ["Mid Vent","Mid Yent","Mid Vent","", "Mid Mail","Mid Mail"]):
        row["callout"] = place
    info = hud.analyze(rows, "Valorant")
    media = {"video":{"codec_name":"h264","height":1080,"fps":59.94},"audio":[{"name":"Mic"}]}
    db.complete_clip(clip, hud.describe({}, "Valorant", {"media":media},info,5), [])
    db.transition_job(job,JobState.COMPLETE)
    search = SearchService(db,None).search
    assert search("Split Mid Mail")[0]["match_start"] == 2
    assert search("my kills Mid Vent")[0]["match_start"] == .5
    assert not search("my kills Mid Mail")
    assert search("1080p 60 fps H.264 1 audio track")
    assert not search("1080p 30fps")
    assert db.get_clip_detail(clip)["detail_sections"]
