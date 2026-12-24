"""A finished clip has everything that was said in it, at the right time, or says why not."""
import subprocess
import wave
from pathlib import Path

import pytest

from clipvault import speech
from clipvault.domain import JobState, ProbeResult, ProviderIdentity, Transcript
from clipvault.media import FFmpegMedia, MediaError
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeVisionProvider
from clipvault.server import Backend
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia


def heard(*parts, text=None):
    segments = [{"start": s, "end": e, "text": t, **more} for s, e, t, more in
                [(*part, {}) if len(part) == 3 else part for part in parts]]
    return Transcript("".join(p["text"] for p in segments) if text is None else text, "en", segments)


SILENT = {"no_speech_prob": 0.9, "avg_logprob": -0.8}


@pytest.mark.parametrize("transcript,expected,noise", [
    (heard((0, 1, " .")), [], 1),
    (heard((0, 1, " Thank you.", SILENT)), [], 1),
    # Real speech stays whatever its words are, unless the model doubted it.
    (heard((0, 1, " Thank you.", {"no_speech_prob": 0.1, "avg_logprob": -0.8})), ["Thank you."], 0),
    (heard((0, 1, " Thank you.", {"no_speech_prob": 0.9, "avg_logprob": -0.2})), ["Thank you."], 0),
    (heard((0, 1, " Thank you.")), ["Thank you."], 0),
    (heard((0, 1, " he is one shot", SILENT)), ["he is one shot"], 0),
    (heard((0, 1, " 3"), (1, 2, " ...")), ["3"], 1),
    (heard(text="push left"), ["push left"], 0),
    (heard((None, "x", " push left")), ["push left"], 0),
    (heard((float("nan"), 2, " push left")), ["push left"], 0),
])
def test_only_noise_is_left_out(transcript, expected, noise):
    cleaned, dropped = speech.clean(transcript, 30)
    assert ([part["text"] for part in cleaned.segments], dropped) == (expected, noise)
    assert cleaned.text == " ".join(expected)
    assert all(0 <= part["start"] <= part["end"] for part in cleaned.segments)


def listen(names, said):
    asked = []

    def transcribe(path, language):
        asked.append(path)
        return said.get(path, heard())

    found, _ = speech.listen(names, names, transcribe, duration=30)
    return [transcript.text for transcript in found], asked


CALL = heard((5, 7, "enemy behind you"))


def test_a_mix_is_heard_when_the_separate_tracks_are_silent():
    assert listen(["Mix", "Game", "Mic", "Chat"], {"Mix": CALL}) == (
        ["enemy behind you", "", "", ""], ["Game", "Mic", "Chat", "Mix"])


def test_a_mix_is_skipped_when_both_sides_were_heard():
    assert "Mix" not in listen(["Mix", "Game", "Mic", "Chat"], {"Mic": CALL, "Mix": CALL})[1]


def test_a_mix_adds_only_what_the_other_tracks_miss():
    mix = heard((1, 2, "Going left!"), (1.5, 2.5, "wait for me please"), (5, 7, "enemy behind you"))
    assert listen(["Mix", "Game", "Mic"], {"Mic": heard((1.2, 2.2, "going left")), "Mix": mix})[0] == [
        "wait for me please enemy behind you", "", "going left"]


@pytest.mark.parametrize("payload,version,names,expected", [
    ({}, speech.EARLIER, ["Game", "Mic"], True),
    ({"text": ""}, speech.EARLIER, ["Game", "Mic"], True),
    ({}, speech.EARLIER, ["Mix", "Mic"], True),
    ({"text": ""}, speech.EARLIER, ["Mix", "Mic"], False),
    ({"text": ""}, speech.VERSION, ["Mix", "Mic"], True),
    ({"unread": [1]}, speech.VERSION, ["Game", "Mic"], False),
    ({"tracks": 1}, speech.VERSION, ["Game", "Mic"], False),
    ({"language": "fr"}, speech.EARLIER, ["Game", "Mic"], False),
    ({}, "speech-v1:fr", ["Game", "Mic"], False),
])
def test_only_faulty_transcripts_are_made_again(payload, version, names, expected):
    payload = {"text": "hello", "segments": [], "tracks": 2, "language": "en", **payload}
    assert speech.usable(payload, version, 2, names) is expected


# Sound files

def ffmpeg(*arguments):
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *map(str, arguments)], check=True)


def first_sound(path):
    with wave.open(str(path)) as sound:
        data = memoryview(sound.readframes(sound.getnframes())).cast("h")
        return next(i for i, value in enumerate(data) if abs(value) > 500) / 16000, len(data) / 16000


@pytest.fixture(scope="module")
def clip(tmp_path_factory):
    path = tmp_path_factory.mktemp("clip") / "clip.mp4"
    ffmpeg("-f", "lavfi", "-i", "testsrc2=size=64x64:rate=5:duration=6", "-f", "lavfi", "-i", "sine=duration=6",
           "-itsoffset", 2, "-f", "lavfi", "-i", "sine=duration=4", "-map", "0:v", "-map", "1:a", "-map", "2:a",
           "-c:v", "libx264", "-c:a", "aac", path)
    return path


@pytest.mark.parametrize("suffix", [".mp4", ".mkv"])
def test_a_track_that_starts_late_keeps_its_times(clip, tmp_path, suffix):
    path = tmp_path / f"copy{suffix}"
    ffmpeg("-i", clip, "-map", 0, "-c", "copy", path)
    media = FFmpegMedia()
    tracks = media.extract_audio(path, tmp_path / "audio", 2)
    assert [first_sound(track)[0] for track in tracks] == [pytest.approx(0, abs=.1), pytest.approx(2, abs=.1)]
    assert [first_sound(track)[1] for track in tracks] == [pytest.approx(6, abs=.2)] * 2
    assert media.audio_trouble == {}


def breaking(media, broken, code=1, said=b"Invalid data found"):
    run = media._run

    def fake(command, **options):
        if any(f"0:a:{index}" in command for index in broken):
            raise MediaError("ffmpeg failed") from subprocess.CalledProcessError(code, command, b"", said)
        return run(command, **options)

    media._run = fake
    return media


def test_one_broken_track_does_not_silence_the_others(clip, tmp_path):
    media = breaking(FFmpegMedia(), [1])
    assert len(media.extract_audio(clip, tmp_path / "audio", 2)) == 2
    assert media.audio_trouble == {1: "unread"}


@pytest.mark.parametrize("broken,said", [([0, 1], b"Invalid data found"), ([1], b"No space left on device"),
                                         ([1], b"Input/output error")])
def test_sound_that_cannot_be_read_is_a_failure(clip, tmp_path, broken, said):
    with pytest.raises(MediaError):
        breaking(FFmpegMedia(), broken, said=said).extract_audio(clip, tmp_path / "audio", 2)


def test_a_track_damaged_halfway_is_reported(tmp_path):
    path = tmp_path / "clip.mkv"
    ffmpeg("-f", "lavfi", "-i", "testsrc2=size=64x64:rate=5:duration=20", "-f", "lavfi", "-i",
           "sine=duration=20", "-c:v", "libx264", "-c:a", "aac", path)
    whole = path.read_bytes()
    path.write_bytes(whole[:len(whole) // 2] + b"\xa5" * (len(whole) // 2))
    media = FFmpegMedia()
    media.extract_audio(path, tmp_path / "audio", 1)
    assert media.audio_trouble == {0: "partial"}


# Whole clips

class Media(FakeMedia):
    def __init__(self, names, trouble=()):
        self.names, self.trouble = names, dict(trouble)

    def probe(self, path):
        return ProbeResult(30.0, len(self.names), {"tracks": self.names})

    def extract_audio(self, path, output_dir, count):
        self.audio_trouble = self.trouble
        return super().extract_audio(path, output_dir, count)


class Ears:
    identity = ProviderIdentity("mlx-whisper", "ears")

    def __init__(self, said):
        self.said, self.asked = said, []

    def transcribe(self, audio, language="en"):
        self.asked.append(int(audio.stem.split("-")[1]))
        return self.said.get(self.asked[-1], heard())


def library(tmp_path, names, said, trouble=()):
    ears = Ears(said)
    backend = Backend(Storage(tmp_path / "data"), lambda: (FakeVisionProvider(), ears, FakeEmbeddingProvider()))
    backend.media = Media(names, trouble)
    path = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    path.write_bytes(b"clip")
    clip, job, _ = backend.storage.discover_clip(path, "print")
    return backend, ears, clip, job


@pytest.mark.parametrize("names,said,trouble,expected", [
    (["Mic"], {0: CALL}, {}, "ready"), (["Mic"], {}, {}, "no_speech"), ([], {}, {}, "no_audio"),
    (["Mic"], {0: heard((0, 1, "."))}, {}, "no_speech"), (["Game", "Mic"], {0: CALL}, {1: "unread"}, "partial"),
])
def test_the_clip_page_can_explain_an_empty_transcript(tmp_path, names, said, trouble, expected):
    backend, ears, clip, job = library(tmp_path, names, said, trouble)
    status = lambda: backend.dispatch("getClip", {"clipId": clip})["transcript_status"]
    assert status() == "pending"
    backend.storage.transition_job(job, JobState.FAILED_RETRYABLE)
    assert status() == "failed"
    backend.dispatch("processQueueNow", {})
    assert backend.storage.get_job(job)["state"] == JobState.COMPLETE
    assert status() == expected
    codes = {entry["code"] for entry in backend.log.entries()["entries"]}
    assert ("audio_incomplete" in codes) is (expected == "partial")
    asked = len(ears.asked)
    backend.dispatch("processJobs", {"jobIds": [job]})
    assert (len(ears.asked) > asked) is (expected == "partial")


def earlier(backend, clip, ears, text):
    """The transcript as builds before versions saved it."""
    with backend.storage.connect() as db:
        db.execute("DELETE FROM artifacts WHERE clip_id=? AND stage='transcript'", (clip,))
    segments = [{"start": 1, "end": 2, "text": text, "track": 1}] if text else []
    backend.storage.put_artifact(clip, "transcript", "print", ears.identity, {
        "text": text, "segments": segments, "tracks": 2, "language": "en"})


@pytest.mark.parametrize("text", ["", "hello there"])
def test_an_unheard_mix_is_queued_once_when_its_file_is_there(tmp_path, text):
    backend, ears, clip, job = library(tmp_path, ["Mix", "Mic"], {0: CALL})
    backend.dispatch("processQueueNow", {})
    earlier(backend, clip, ears, text)
    ears.asked.clear()
    path = Path(backend.storage.get_clip(clip)["filepath"])

    def reopen():
        # Embeddings and vision here are test models, so only look at the mix.
        from clipvault.fake_mode import queue_unheard
        return queue_unheard(backend.storage)

    away = path.rename(tmp_path / "away")
    assert reopen() == 0 and backend.storage.get_job(job)["state"] == JobState.COMPLETE
    away.rename(path)
    assert reopen() == (0 if text else 1)
    backend.dispatch("processQueueNow", {})
    assert reopen() == 0
    assert ears.asked == ([] if text else [1, 0])
