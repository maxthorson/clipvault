"""Clips from other recorders. Every file and name here is invented and made locally."""
import hashlib
import json
import shutil
import subprocess
from datetime import datetime, timezone
from pathlib import Path

import pytest

from clipvault import games, hud
from clipvault.details import sections
from clipvault.discovery import DiscoveryService
from clipvault.domain import ClipEvidence, JobState
from clipvault.media import FFmpegMedia, MediaError
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.recording import recording_info
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage


def read(path, tags=None, *streams):
    path = Path(path)
    info = recording_info(path, {"format": {"tags": tags or {}}, "streams": list(streams)})
    game, source = games.written(path.name, info)
    return info, game, source


@pytest.mark.parametrize("path,recorder,game,recorded", [
    ("MedalTVCounterStrike220260407101112345.mp4", "Medal", "Counter-Strike 2", "2026-04-07T10:11:12"),
    ("MedalTVCyberpunk207720260407101112.mp4", "Medal", "Cyberpunk 2077", "2026-04-07T10:11:12"),
    ("1700000000-medaltvvalorant20260407101112-tr-edit.mp4", "Medal", "Valorant", "2026-04-07T10:11:12"),
    ("Medal/Clips/Made by Hand/MedalTVMadebyHand20260407101112.mp4", "Medal", "Made By Hand", "2026-04-07T10:11:12"),
    ("Medal/Clips/Rust/aB3_dE6-gH9jK2.mp4", "Medal", "Rust", ""),
    ("NVIDIA/Made Up/Made Up 2026.04.07 - 10.11.12.02.DVR.mp4", "NVIDIA App / ShadowPlay", "Made Up", "2026-04-07T10:11:12"),
    ("Desktop 2026.04.07 - 10.11.12.02.DVR.mp4", "NVIDIA App / ShadowPlay", "", "2026-04-07T10:11:12"),
    ("Base Profile 2026.04.07 - 10.11.12.02.mp4", "NVIDIA App / ShadowPlay", "", "2026-04-07T10:11:12"),
    ("ab" * 20 + " 2026.04.07 - 10.11.12.02.mp4", "NVIDIA App / ShadowPlay", "", "2026-04-07T10:11:12"),
    ("2026-04-07 10-11-12.mkv", "OBS Studio", "", "2026-04-07T10:11:12"),
    ("Replay 2026-04-07 10-11-12 (2).mkv", "OBS Studio", "", "2026-04-07T10:11:12"),
    ("Replay_2026-04-07_10-11-12.mp4", "", "", "2026-04-07T10:11:12"),
    ("Made Up - 2026-04-07 1-11-12 PM.mp4", "Steam", "Made Up", "2026-04-07T13:11:12"),
    ("Made Up - 2026-04-07 12-11-12\u202fAM.mp4", "Steam", "Made Up", "2026-04-07T00:11:12"),
    ("Captures/Made Up 2026-04-07 10-11-12.mp4", "Xbox Game Bar", "Made Up", "2026-04-07T10:11:12"),
    ("(640, 480) Minecraft 2026-04-07 10-11-12.mp4", "", "Minecraft", "2026-04-07T10:11:12"),
    ("Made Up 4_27_2026 1_11_12 PM.mp4", "Xbox Game Bar", "Made Up", "2026-04-27T13:11:12"),
    ("Made Up_replay_2026.04.07-10.11.mp4", "AMD Adrenalin", "Made Up", "2026-04-07T10:11:00"),
    ("Replay_2026.04.07-10.11_01.mp4", "AMD Adrenalin", "", "2026-04-07T10:11:00"),
    ("Radeon ReLive/unknown/2026.04.07-10.11.mp4", "AMD Adrenalin", "", "2026-04-07T10:11:00"),
    ("Outplayed/Made Up/Made Up_4-7-2026_10-11-12-3/Made Up 04-07-2026_10-11-12-345.mp4", "Outplayed", "Made Up", "2026-04-07T10:11:12"),
    ("Made Up 04-07-2026 0-11-12-345_1.mp4", "Overwolf app", "Made Up", "2026-04-07T00:11:12"),
    ("Insights Capture/Made Up 04-07-2026_10-11-12-345.mp4", "Insights Capture", "Made Up", "2026-04-07T10:11:12"),
    ("Made-Up_2_01234567-89ab-4cde-8f01-23456789abcd.mp4", "Discord Clips", "Made Up 2", ""),
    ("Made-Up__2026-04-07__10-11-12.mp4", "SteelSeries Moments", "Made Up", "2026-04-07T10:11:12"),
    ("CREATE/Video Clips/Made Up/Made Up_20260407101112.webm", "PlayStation 5", "Made Up", "2026-04-07T10:11:12"),
    ("bandicam 2026-04-07 10-11-12-345.mp4", "Bandicam", "", "2026-04-07T10:11:12"),
])
def test_names_and_folders(path, recorder, game, recorded):
    info, found, _ = read("/Volumes/Share/" + path)
    assert (info["media"]["recorder"], found, info["recorded_at"]) == (recorder, game, recorded)


def test_ordinary_files_are_read_as_before():
    for name in ("holiday.mp4", "Forza Horizon 5 2026-04-07 10-11-12.mp4", "my edit.mov"):
        info, _, source = read(f"/Volumes/Share/{name}")
        assert info["media"]["recorder"] == "" and "source" not in info["media"] and source == {}
    # An app's name elsewhere in the path is not evidence.
    assert not read("/Users/medal/clips/holiday.mp4")[0]["media"]["recorder"]
    assert not read("/Volumes/Share/Captures/holiday.mp4")[0]["media"]["recorder"]


def test_discord_id_holds_the_time():
    moment = datetime(2026, 4, 7, 10, 11, 12, tzinfo=timezone.utc)
    clip_id = (int(moment.timestamp() * 1000) - 1_420_070_400_000) << 22
    info, game, _ = read(f"Made_Up_{clip_id}.mp4")
    assert datetime.fromisoformat(info["recorded_at"]) == moment
    assert (game, info["date_source"]) == ("Made Up", "clip ID")
    assert read(f"Screen_1_{clip_id}.mp4")[1] == ""


def test_ambiguous_date_needs_a_witness(tmp_path):
    clip = tmp_path / "Made Up 3_4_2026 1_11_12 PM.mp4"
    assert read(clip)[0]["recorded_at"] == ""
    assert read(clip, {"creation_time": "2026-04-03T12:00:00Z"})[0]["recorded_at"] == "2026-04-03T13:11:12"
    assert read(clip, {"creation_time": "2026-03-04T12:00:00Z"})[0]["recorded_at"] == "2026-03-04T13:11:12"


def test_name_says_which_end_it_marks():
    marks = {name: read(name)[2].get("marks") for name in (
        "Made Up 2026.04.07 - 10.11.12.02.DVR.mp4", "Made Up 2026.04.07 - 10.11.12.02.mp4",
        "Made Up 2026.04.07 - 10.11.12.02.Doppelkill.mp4", "2026-04-07 10-11-12.mkv",
        "Replay 2026-04-07 10-11-12.mkv")}
    assert list(marks.values()) == ["end", "start", "end", "start", "end"]
    info = read("Made Up 2026.04.07 - 10.11.12.02.Doppelkill.DVR.mp4")[0]
    shown = {f["label"]: f["value"] for g in sections(info) for f in g["fields"]}
    assert shown["Highlight"] == "Doppelkill" and shown["Name shows"] == "When the clip was saved"


def audio(**tags):
    return {"codec_type": "audio", "tags": tags}


def test_tracks_are_named_only_with_evidence():
    medal = [audio(name=n, handler_name="SoundHandler") for n in ("All Audio", "Game", "Mic", "Discord")]
    assert read("MedalTVRust20260407101112.mp4", None, *medal)[0]["tracks"] == ["Mix", "Game", "Mic", "Chat"]
    obs = [audio(name=n, handler_name="OBS Audio Handler") for n in ("Track1", "simple_aac_recording0", "Desktop Audio", "Mic/Aux")]
    info = read("Custom 2026-04-07 10-11-12.mp4", None, *obs)[0]
    assert info["tracks"] == ["Track 1", "Track 2", "Desktop", "Mic"]
    assert (info["media"]["recorder"], info["media"]["source"]["evidence"]) == ("OBS Studio", "file tags")
    overwolf = "Outplayed/Made Up/Made Up 04-07-2026_10-11-12-345.mp4"
    assert read(overwolf, None, *[audio()] * 3)[0]["tracks"] == ["Mix", "Desktop", "Mic"]
    assert read(overwolf, None, *[audio()] * 2)[0]["tracks"] == ["Track 1", "Track 2"]
    # NVIDIA's order is only likely, and Insights Capture's is a guess.
    assert read("Made Up 2026.04.07 - 10.11.12.02.DVR.mp4", None, audio(), audio())[0]["tracks"] == ["Track 1", "Track 2"]
    assert read("Insights Capture/a.mp4", None, *[audio()] * 3)[0]["tracks"] == ["Track 1", "Track 2", "Track 3"]


def test_steelseries_tags_win_and_keep_their_shape():
    meta = json.dumps({"last_game_name": "Made Up", "audio_tracks_props": [{"name": "Desktop"}, {"name": "Mic"}]})
    info = read("MedalTVRust20260407101112.mp4", {"STEELSERIES_META0000": meta}, audio(name="Game"), audio())[0]
    assert info["media"]["recorder"] == "SteelSeries Moments" and "source" not in info["media"]
    assert info["game"] == "Made Up" and info["tracks"] == ["Track 1", "Mic"] and info["recorded_at"] == ""


class Eyes:
    def __init__(self, *names):
        self.names = list(names)

    def analyze(self, paths, prompt):
        return ClipEvidence(game=self.names.pop(0) if self.names else "Unknown")


def test_recorder_game_stands_unless_the_picture_disagrees(monkeypatch):
    monkeypatch.setattr(games, "visual_vote", lambda frames: "")

    def identify(path, *seen):
        found = games.identify(Path(path).name, read(path)[0], list(range(30)), Eyes(*seen))
        return found["game"], found["source"]

    detected = "Made_Up_01234567-89ab-4cde-8f01-23456789abcd.mp4"
    assert identify(detected) == ("Made Up", "filename")
    assert identify(detected, "Other Game", "Other Game") == ("Other Game", "vision")
    assert identify("Medal/Clips/Made Up/x.mp4") == ("Made Up", "folder")
    # A window title could be a web page, so it needs support.
    assert identify("Captures/Bank Statement 2026-04-07 10-11-12.mp4") == ("Unknown", "unresolved")
    assert identify("Captures/Replay 2026-04-07 10-11-12.mp4")[0] == "Unknown"
    # The picture supplies the spaces a joined name lost.
    assert identify("MedalTVDeadbyDaylight20260407101112.mp4", "Dead by Daylight")[0] == "Dead By Daylight"


def test_scan_skips_copies_and_reports_steam_pieces(tmp_path):
    library = tmp_path / "library"
    transport = b"\x47" + b"\0" * 187 + b"\x47"
    files = {
        "Medal/Clips/Rust/MedalTVRust20260407101112.mp4": b"1", "Medal/Clips/Rust/MedalTVRust20260407101112_Mic.mp4": b"2",
        "Medal/Clips/Rust/MedalTVRust20260407101113_Mic.mp4": b"3", "Medal/Editor/draft.mp4": b"4",
        "Outplayed/temp-capture/part.mp4": b"5", "2026-04-07 10-11-12.mkv": b"6", "2026-04-07 10-11-12.mp4": b"7",
        "2026-04-07 11-11-12.mkv": b"8", "._2026-04-07 11-11-12.mkv": b"9", "stream.ts": transport, "code.ts": b"const a = 1" * 40,
        "old.avi": b"10", "Radeon ReLive/out.mp4": b"11", "gamerecordings/clips/clip_7_20260407_101112/video/bg_7_20260407_101000/session.mpd": b"",
        "gamerecordings/clips/clip_7_20260407_101112/video/bg_7_20260407_101000/chunk-stream0-00001.m4s": b"",
    }
    for name, content in files.items():
        (library / name).parent.mkdir(parents=True, exist_ok=True)
        (library / name).write_bytes(content)
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    result = backend.dispatch("scanLibrary", {"folder": str(library), "assumeStable": True})
    assert {job["filename"] for job in backend.storage.list_jobs()} == {
        "MedalTVRust20260407101112.mp4", "MedalTVRust20260407101113_Mic.mp4", "2026-04-07 10-11-12.mp4",
        "2026-04-07 11-11-12.mkv", "stream.ts"}
    [notice] = result["notices"]
    assert "1 Steam recording was" in notice and "Export Video File" in notice

    rust = library / "Medal/Clips/Rust"
    chosen = backend.discovery.scan_files(sorted(rust.glob("*1112*")), assume_stable=True)
    assert len(chosen) == 1
    with pytest.raises(ValueError, match="sound"):
        backend.discovery.scan_files([rust / "MedalTVRust20260407101112_Mic.mp4"])
    with pytest.raises(ValueError, match="Export Video File"):
        backend.discovery.scan_files([next(library.rglob("session.mpd"))])


# Real files, made here with FFmpeg.

needs_ffmpeg = pytest.mark.skipif(not shutil.which("ffmpeg"), reason="FFmpeg is not installed")


def encoders():
    return subprocess.run(["ffmpeg", "-hide_banner", "-encoders"], capture_output=True, text=True).stdout


def make(path, *, video="libx264", sound="aac", names=("",), handler="", extra=(), size="320x180", filters=""):
    for codec in (video, sound):
        if f" {codec} " not in encoders():
            pytest.skip(f"this FFmpeg has no {codec} encoder")
    path.parent.mkdir(parents=True, exist_ok=True)
    command = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", f"testsrc2=size={size}:rate=20"]
    for index in range(len(names)):
        command += ["-f", "lavfi", "-i", f"sine=frequency={300 + 100 * index}"]
    command += ["-t", "3", "-map", "0:v"]
    for index, name in enumerate(names):
        command += ["-map", f"{index + 1}:a"]
        if name:
            command += [f"-metadata:s:a:{index}", f"title={name}"]
        if handler:
            command += [f"-metadata:s:a:{index}", f"handler_name={handler}"]
    if filters:
        command += ["-vf", filters]
    command += ["-c:v", video, "-c:a", sound, *extra, str(path)]
    subprocess.run(command, check=True, capture_output=True)
    return path


HEVC10 = ("-pix_fmt", "yuv420p10le", "-x265-params", "log-level=error", "-tag:v", "hvc1")
PQ = ("scale=in_transfer=bt709:in_primaries=bt709:in_color_matrix=bt709:out_transfer=smpte2084"
      ":out_primaries=bt2020:out_color_matrix=bt2020nc,format=yuv420p10le")
APPS = {
    "Medal": ("Medal/Clips/Minecraft/MedalTVMinecraft20260407101112345.mp4",
              dict(names=("All Audio", "Game", "Mic")), "Minecraft", ["Mix", "Game", "Mic"], False),
    "NVIDIA App / ShadowPlay": ("NVIDIA/Valorant/Valorant 2026.04.07 - 10.11.12.02.DVR.mp4",
                                dict(video="libsvtav1", names=("", ""), extra=("-pix_fmt", "yuv420p10le")),
                                "Valorant", ["Track 1", "Track 2"], False),
    "OBS Studio": ("Replay 2026-04-07 10-11-12.mkv",
                   dict(video="libx265", extra=HEVC10[:4], names=("Track1", "Mic/Aux")), "Unknown", ["Track 1", "Mic"], True),
    "Steam": ("Minecraft - 2026-04-07 1-11-12 PM.mp4",
              dict(video="libx265", extra=("-x265-params", "log-level=error", "-tag:v", "hev1")), "Minecraft", ["Track 1"], True),
    "Xbox Game Bar": ("Captures/Minecraft 2026-04-07 10-11-12.mp4", {}, "Minecraft", ["Track 1"], False),
    "AMD Adrenalin": ("Radeon ReLive/Minecraft/Minecraft_replay_2026.04.07-10.11.mp4",
                      dict(video="libx265", extra=HEVC10, filters=PQ), "Minecraft", ["Track 1"], False),
    "Outplayed": ("Overwolf/Outplayed/Minecraft/Minecraft 04-07-2026_10-11-12-345.mp4",
                  dict(names=("", "", "")), "Minecraft", ["Mix", "Desktop", "Mic"], False),
    "SteelSeries Moments": ("Minecraft__2026-04-07__10-11-12.mp4",
                            dict(names=("Game", "Mic", "Chat")), "Minecraft", ["Game", "Mic", "Chat"], False),
    "Discord Clips": ("Discord Clips/Minecraft_01234567-89ab-4cde-8f01-23456789abcd.mp4", {}, "Minecraft", ["Track 1"], False),
    "Insights Capture": ("Insights Capture/Minecraft 04-07-2026_10-11-12-345.mp4", {}, "Minecraft", ["Track 1"], False),
    "PlayStation 5": ("CREATE/Video Clips/Minecraft/Minecraft_20260407101112.webm",
                      dict(video="libvpx-vp9", sound="libopus"), "Minecraft", ["Track 1"], True),
}


@needs_ffmpeg
@pytest.mark.parametrize("app", APPS)
def test_each_app_from_scan_to_export(app, tmp_path, monkeypatch):
    name, recipe, game, tracks, copied = APPS[app]
    monkeypatch.setattr(hud, "ocr_path", lambda: None)
    clip = make(tmp_path / "library" / name, **recipe)
    original = hashlib.sha256(clip.read_bytes()).hexdigest()
    backend = Backend(Storage(tmp_path / "data"), fake_provider_factory)
    backend.dispatch("scanLibrary", {"folder": str(tmp_path / "library"), "assumeStable": True})
    [job] = backend.dispatch("processQueueNow", {})["jobs"]
    assert job["state"] == "complete", job["error_message"]

    detail = backend.dispatch("getClip", {"clipId": job["clip_id"]})
    assert (detail["media"]["recorder"], detail["game"], detail["audio_tracks"]) == (app, game, tracks)
    assert 2.9 < detail["duration"] < 3.2 and Path(detail["thumbnail_path"]).stat().st_size > 1000
    heard = {segment["track"] for segment in detail["transcript_segments"]}
    assert heard == {i for i, track in enumerate(tracks) if track != "Mix"}
    vision = backend.storage.get_artifact(job["clip_id"], "vision")["payload"]
    assert vision["sample_count"] == 6

    playback = backend.dispatch("getPlayback", {"clipId": job["clip_id"]})
    assert playback["copied"] == copied and (copied or Path(playback["path"]) == clip.resolve())
    probe = FFmpegMedia().probe(Path(playback["path"]))
    assert probe.audio_streams == len(tracks) and abs(probe.duration - detail["duration"]) < .2

    exported = tmp_path / f"export{clip.suffix}"
    backend.dispatch("exportClip", {"clipId": job["clip_id"], "destination": str(exported)})
    assert {hashlib.sha256(p.read_bytes()).hexdigest() for p in (clip, exported)} == {original}


@needs_ffmpeg
def test_playback_copy_is_lossless_reused_and_pruned(tmp_path, monkeypatch):
    def packets(path):
        listed = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", str(path), "-map", "0", "-c", "copy",
                                 "-f", "framemd5", "-"], capture_output=True, check=True, text=True).stdout
        rows = [line.split(",") for line in listed.splitlines() if not line.startswith("#")]
        return sorted((row[0], row[5]) for row in rows)  # Stream and hash. Side data may follow.
    clips = [make(tmp_path / f"2026-04-07 10-11-1{i}.mkv", names=("", ""), size=f"{320 + 32 * i}x180") for i in range(2)]
    storage = Storage(tmp_path / "data")
    backend = Backend(storage, fake_provider_factory)
    backend.discovery.scan(tmp_path, assume_stable=True)
    leftover = tmp_path / "data" / "playback" / "9-old.partial"
    leftover.parent.mkdir()
    leftover.write_bytes(b"cut short")
    first, second = (job["clip_id"] for job in sorted(storage.list_jobs(), key=lambda j: j["filename"]))
    copy = Path(backend.get_playback({"clipId": first})["path"])
    assert not leftover.exists()
    assert packets(copy) == packets(clips[0])  # The compressed picture and sound are unchanged.
    monkeypatch.setattr(backend.media, "rewrap", lambda *_: pytest.fail("the copy should be reused"))
    assert Path(backend.get_playback({"clipId": first})["path"]) == copy
    monkeypatch.undo()
    monkeypatch.setattr("clipvault.server.PLAYBACK_BYTES", 1)
    newest = Path(backend.get_playback({"clipId": second})["path"])
    assert list(copy.parent.iterdir()) == [newest]
    assert all(clip.is_file() for clip in clips)


@needs_ffmpeg
def test_hdr_frames_keep_their_colors(tmp_path, monkeypatch):
    from PIL import Image, ImageChops, ImageStat
    media = FFmpegMedia(frame_width=320)
    plain = make(tmp_path / "plain.mp4")
    hdr = make(tmp_path / "hdr.mp4", video="libx265", extra=HEVC10, filters=PQ)
    frames = [media.extract_frames(p, tmp_path / p.stem, 3)[2] for p in (plain, hdr)]

    def gap(frame):
        return max(ImageStat.Stat(ImageChops.difference(*(Image.open(f).convert("RGB") for f in (frames[0], frame)))).mean)
    corrected = gap(frames[1])
    assert media._reading(plain) == ([], "")
    monkeypatch.setattr(media, "_reading", lambda _: ([], ""))
    washed_out = gap(media.extract_frames(hdr, tmp_path / "raw", 3)[2])
    assert corrected < washed_out / 3


@needs_ffmpeg
@pytest.mark.parametrize("suffix", [".ts", ".flv", ".mkv", ".mov"])
def test_other_obs_containers(tmp_path, suffix):
    extra = ("-movflags", "frag_keyframe+empty_moov") if suffix == ".mov" else ()
    clip, media = make(tmp_path / f"2026-04-07 10-11-12{suffix}", extra=extra), FFmpegMedia()
    assert DiscoveryService(Storage(tmp_path / "data")).find_videos(tmp_path) == [clip]
    probe = media.probe(clip)
    assert len(media.extract_frames(clip, tmp_path / "frames", probe.duration)) == 6
    assert media.extract_audio(clip, tmp_path / "audio", 1)
    assert media.extract_thumbnail(clip, tmp_path / "thumb.jpg", probe.duration).stat().st_size
    assert media.plays_as_is(clip) == (suffix == ".mov")
    assert media.probe(media.rewrap(clip, tmp_path / "copy" / "clip.mp4")).audio_streams == 1


@needs_ffmpeg
def test_variable_frame_rate_keeps_time(tmp_path):
    from PIL import Image, ImageStat
    # The picture gets brighter by 80 each second, so its brightness is a clock.
    clip = make(tmp_path / "vfr.mp4", filters="geq=lum='T*80':cb=128:cr=128,select='lt(t,1)+not(mod(n,10))+gt(t,2.9)'",
                extra=("-fps_mode", "vfr"))
    frames = FFmpegMedia().extract_frames(clip, tmp_path / "frames", 3)
    light = [ImageStat.Stat(Image.open(frame).convert("L")).mean[0] for frame in frames]
    assert len(frames) == 6 and light == pytest.approx([40 * i for i in range(6)], abs=30)


@needs_ffmpeg
def test_unfinished_recording_still_has_a_length(tmp_path):
    whole = make(tmp_path / "whole.mkv", extra=("-live", "1", "-f", "matroska"))
    cut = tmp_path / "2026-04-07 10-11-12.mkv"
    cut.write_bytes(whole.read_bytes()[:int(whole.stat().st_size * .7)])
    probe = FFmpegMedia().probe(cut)
    assert 1 < probe.duration < 3 and probe.recording["media"]["recorder"] == "OBS Studio"
    assert FFmpegMedia().extract_frames(cut, tmp_path / "frames", probe.duration)


@needs_ffmpeg
def test_sound_only_file_says_so(tmp_path):
    clip = tmp_path / "MedalTVRust20260407101112_Mic.mp4"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "sine", "-t", "1", "-c:a", "aac", str(clip)], check=True)
    with pytest.raises(MediaError, match="only sound"):
        FFmpegMedia().probe(clip)


@needs_ffmpeg
def test_separate_microphone_file_is_mentioned(tmp_path):
    clip = make(tmp_path / "Minecraft_replay_2026.04.07-10.11.mp4")
    clip.with_suffix(".m4a").write_bytes(b"sound")
    info = FFmpegMedia().probe(clip).recording
    fields = {f["label"]: f["value"] for g in sections(info) for f in g["fields"]}
    assert fields["Microphone file"] == "Minecraft_replay_2026.04.07-10.11.m4a"
    assert DiscoveryService(Storage(tmp_path / "data")).find_videos(tmp_path) == [clip]


def test_av1_without_a_decoder_is_explained(tmp_path, monkeypatch):
    clip = tmp_path / "clip.mp4"
    clip.write_bytes(b"x")
    monkeypatch.setattr(FFmpegMedia, "_video", lambda *_: {"codec_name": "av1"})
    monkeypatch.setattr("clipvault.media._av1_decoding", lambda _: "")
    with pytest.raises(MediaError, match="cannot read AV1"):
        FFmpegMedia().extract_frames(clip, tmp_path / "frames", 1)
    monkeypatch.setattr("clipvault.media._av1_decoding", lambda _: "hardware")
    assert FFmpegMedia()._reading(clip)[0] == ["-hwaccel", "videotoolbox"]
    with pytest.raises(MediaError, match="M3"):
        FFmpegMedia(ffmpeg="/usr/bin/false").extract_frames(clip, tmp_path / "frames", 1)


@needs_ffmpeg
def test_older_results_stand_on_reimport(tmp_path, monkeypatch):
    """SteelSeries clips are not probed again. Others are probed, and nothing else reruns."""
    monkeypatch.setattr(hud, "ocr_path", lambda: None)
    meta = json.dumps({"last_game_name": "Minecraft", "recording_timestamp": "2026-04-07T10:11:12-04:00"})
    steel = make(tmp_path / "a" / "Minecraft__2026-04-07__10-11-12.mp4",
                 extra=("-metadata", f"STEELSERIES_META0000={meta}", "-movflags", "use_metadata_tags"))
    plain = make(tmp_path / "b" / "Minecraft 2026-04-07 10-11-12.mp4", size="352x180")
    storage = Storage(tmp_path / "data")
    jobs = DiscoveryService(storage).scan_files([steel, plain], assume_stable=True)

    class Counting(FakeVisionProvider):
        calls = 0

        def analyze(self, images, prompt):
            Counting.calls += 1
            return super().analyze(images, prompt)

    def run():
        engine = IndexEngine(storage, FFmpegMedia(), Counting(), FakeTranscriptionProvider(), FakeEmbeddingProvider())
        return [engine.run_job(job) for job in jobs]
    assert all(job["state"] == JobState.COMPLETE for job in run())
    before = [storage.get_clip_detail(job["clip_id"]) for job in run()]
    with storage.connect() as db:  # What an index made before recorder support looks like.
        db.execute("UPDATE artifacts SET prompt_version=replace(prompt_version,'media-v3:','media-v2:') WHERE stage='probe'")
    probed, probe = [], FFmpegMedia.probe
    monkeypatch.setattr(FFmpegMedia, "probe", lambda self, path: probed.append(path.name) or probe(self, path))
    monkeypatch.setattr(FFmpegMedia, "extract_frames", lambda *_: pytest.fail("frames were read again"))
    Counting.calls = 0
    after = [storage.get_clip_detail(job["clip_id"]) for job in run()]
    assert probed == [plain.name] and Counting.calls == 0
    for old, new in zip(before, after):
        assert {k: v for k, v in old.items() if k != "updated_at"} == {k: v for k, v in new.items() if k != "updated_at"}
    assert storage.get_artifact(before[0]["id"], "probe")["prompt_version"].startswith("media-v2:")


def test_only_new_labels_are_identified_again():
    def key(path):
        return games.label_key(Path(path).name, read(path)[0])
    assert key("Minecraft__2026-04-07__10-11-12.mp4") == key("Forza Horizon 5 2026-04-07 10-11-12.mp4") == ""
    assert key("2026-04-07 10-11-12.mp4") == key("Captures/Minecraft 2026-04-07 10-11-12.mp4") == ""
    assert key("MedalTVRust20260407101112.mp4") == ":label=rust"
    assert key("bandicam 2026-04-07 10-11-12-345.mp4") == ":label="
