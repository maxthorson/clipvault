import json
from pathlib import Path

import pytest

from clipvault import hud
from clipvault.domain import JobState, ProviderIdentity
from clipvault.fingerprint import fingerprint_file
from clipvault.recording import recording_info
from clipvault.search import SearchService
from clipvault.storage import Storage


def samples(*lines):
    return [{"time": idx / 2, "text": [line]} for idx, line in enumerate(lines)]


def test_capture_metadata_order_and_filename_fallback():
    raw = json.dumps({"recording_timestamp": "2026-10-21T22:11:59-04:00",
                      "last_game_name": "A game",
                      "audio_tracks_props": [{"name": "Game"}, {"name": "Mic"}, {"name": "Chat"}]})
    source = Path("A_game__2026-10-21__18-00-00.mp4")
    payload = {"format": {"tags": {"STEELSERIES_META0001": raw[18:], "STEELSERIES_META0000": raw[:18]}},
               "streams": [{"codec_type": "video"}] + [{"codec_type": "audio"} for _ in range(3)]}
    info = recording_info(source, payload)
    assert info["tracks"] == ["Game", "Mic", "Chat"]
    assert info["recorded_at"] == "2026-10-21T22:11:59-04:00"
    assert info["game"] == "A game"
    payload["format"]["tags"] = {"STEELSERIES_META0000": "{"}
    info = recording_info(source, payload)
    assert info["recorded_at"] == "2026-10-21T18:00:00"
    assert info["tracks"] == ["Track 1", "Track 2", "Track 3"]
    assert recording_info(Path("old.mp4"), {})["recorded_at"] == ""


@pytest.mark.parametrize("game,banner,label", [
    ("Counter-Strike 2", "ACE", "ace"), ("Rainbow Six Siege", "CLUTCH!", "clutch"),
    ("Fortnite", "ELIMINATED player", "kill"), ("Overwatch 2", "TRIPLE KILL", "triple kill"),
    ("Valorant", "TEAM ACE", "team ace"), ("Counter-Strike 2", "You killed player", "kill"),
])
def test_timed_cross_game_announcements(game, banner, label):
    result = hud.analyze(samples("nothing", banner, banner, banner, banner), game)
    assert [(e["type"], e["start"]) for e in result["events"]] == [(label, .5)]


def test_abstain_on_talk_and_one_frame_claims():
    data = samples("ACE", "CLUTCH", "ACE next time", "nice clutch", "kills 5",
                   "you were eliminated", "you were eliminated", "kill assist", "kill assist")
    assert [e["type"] for e in hud.analyze(data, "Example Arena")["events"]] == ["death"]


def test_feed_is_not_attributed_to_player():
    data = samples(*[""] * 8)
    for frame, n in zip(data, [1, 1, 0, 0, 1, 1, 2, 2]):
        frame["feed"] = ["red"] * n
    events = hud.analyze(data, "Valorant")["events"]
    assert not events


def test_reopen_filter_and_match_offset(tmp_path):
    db = Storage(tmp_path / "index")
    for i, banner in enumerate(["CLUTCH", "ACE", "BUY PHASE"]):
        p = tmp_path / f"test{i}.mp4"
        p.write_bytes(bytes([i]))
        fp = fingerprint_file(p)
        clip, job, _ = db.discover_clip(p, fp)
        data = hud.analyze(samples("", "", banner, banner), "XDefiant")
        recording = {"tracks": ["Game", "Chat", "Mic"], "map": "Ice Harbor",
                     "recorded_at": "2026-10-22T21:07:40-04:00"}
        meta = hud.describe({"transcript": "nice ace"}, "XDefiant", recording, data, 10)
        db.put_artifact(clip, "transcript", fp, ProviderIdentity("fake", "audio"),
                        {"segments": [{"start": 2, "end": 3, "text": "nice ace", "track": 2}]})
        db.complete_clip(clip, meta, [])
        db.transition_job(job, JobState.COMPLETE)
    db = Storage(tmp_path / "index")
    search = SearchService(db, None).search
    assert [x["id"] for x in search("aces")] == [2]
    assert not search("kills")
    assert not search("Fortnite clutch")
    assert not search("clutch 2026-10-21")
    assert len(search("2026-10-22 9:07pm")) == 3
    assert len(search("XDefiant Ice Harbor October 22")) == 3
    assert search("clutches on Ice Harbor")[0]["match_start"] == 1
    assert not search('chat:"nice ace"')
    assert len(search('mic:"nice ace"')) == 3
    assert len(search('"nice ace"')) == 3
    assert db.get_clip_detail(1)["transcript_segments"][0]["channel"] == "Mic"
    assert db.list_clips()[0]["audio_tracks"] == ["Game", "Chat", "Mic"]
