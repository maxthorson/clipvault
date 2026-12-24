"""Every clip gets a picture. The videos here are drawn by FFmpeg, not recorded."""
import shutil
import subprocess
from pathlib import Path

import pytest

from clipvault.domain import JobState
from clipvault.fingerprint import fingerprint_file
from clipvault.media import CLEAR_PICTURE, FFmpegMedia, MediaError, picture_detail
from clipvault.pipeline import IndexEngine
from clipvault.providers.fake import FakeEmbeddingProvider, FakeTranscriptionProvider, FakeVisionProvider
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage
from tests.test_pipeline import FakeMedia

needs_ffmpeg = pytest.mark.skipif(not shutil.which("ffmpeg"), reason="FFmpeg is not installed")


def film(path, video, *more):
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", video, *more, str(path)], check=True)
    return path


def drawn(path, shades=(0, 255)):
    from PIL import Image
    path.parent.mkdir(parents=True, exist_ok=True)
    image = Image.new("L", (64, 36), shades[0])
    image.paste(shades[1], (0, 0, 32, 36))
    image.save(path)
    return path


class DrawingMedia(FakeMedia):
    """Draws a clear picture, or fails for the names it is given."""
    ffmpeg = ffprobe = "python3"

    def __init__(self, broken=()):
        self.broken, self.asked = broken, []

    def extract_thumbnail(self, path, output, duration):
        self.asked.append(Path(path).name)
        if Path(path).name in self.broken:
            raise MediaError("no picture")
        return drawn(output)


def library(tmp_path, *names):
    storage = Storage(tmp_path / "data")
    ids = []
    for name in names:
        source = tmp_path / name
        source.write_bytes(name.encode())
        ids.append(storage.discover_clip(source, fingerprint_file(source))[0])
    return storage, ids


@needs_ffmpeg
def test_a_black_first_choice_is_passed_over(tmp_path):
    source = film(tmp_path / "dark.mp4", "testsrc=d=10:r=10:s=320x180,drawbox=c=black:t=fill:enable='lt(t,6)'")
    picture = FFmpegMedia().extract_thumbnail(source, tmp_path / "out" / "1.jpg", 10)
    assert picture_detail(picture) > CLEAR_PICTURE
    assert [path.name for path in picture.parent.iterdir()] == ["1.jpg"]


@needs_ffmpeg
def test_a_clip_that_is_black_throughout_still_gets_its_picture(tmp_path):
    source = film(tmp_path / "black.mp4", "color=c=black:d=4:r=10:s=320x180")
    assert 0 < picture_detail(FFmpegMedia().extract_thumbnail(source, tmp_path / "1.jpg", 4)) < CLEAR_PICTURE


@needs_ffmpeg
def test_sound_that_runs_on_after_the_video(tmp_path):
    source = film(tmp_path / "long.mp4", "testsrc=d=2:r=10:s=320x180", "-f", "lavfi", "-i", "sine=d=40")
    assert picture_detail(FFmpegMedia().extract_thumbnail(source, tmp_path / "1.jpg", 40)) > CLEAR_PICTURE


@needs_ffmpeg
def test_a_failed_try_keeps_the_earlier_picture(tmp_path):
    source = tmp_path / "broken.mp4"
    source.write_bytes(b"not a video")
    earlier = drawn(tmp_path / "1.jpg").read_bytes()
    with pytest.raises(MediaError):
        FFmpegMedia().extract_thumbnail(source, tmp_path / "1.jpg", 5)
    assert (tmp_path / "1.jpg").read_bytes() == earlier
    assert len(list(tmp_path.iterdir())) == 2


def test_a_clip_without_a_picture_is_still_indexed(tmp_path):
    storage, (clip,) = library(tmp_path, "one.mp4")
    engine = IndexEngine(storage, DrawingMedia(broken=("one.mp4",)), FakeVisionProvider(),
                         FakeTranscriptionProvider(), FakeEmbeddingProvider())
    assert engine.run_job(storage.list_jobs()[0]["id"])["state"] == JobState.COMPLETE.value
    assert storage.list_clips()[0]["thumbnail_path"] == ""


def test_a_clip_that_fails_later_already_has_its_picture(tmp_path):
    class NoFrames(DrawingMedia):
        def extract_frames(self, *_):
            raise MediaError("no frames")
    storage, (clip,) = library(tmp_path, "one.mp4")
    IndexEngine(storage, NoFrames(), FakeVisionProvider(), FakeTranscriptionProvider(),
                FakeEmbeddingProvider()).run_job(storage.list_jobs()[0]["id"])
    assert storage.list_jobs()[0]["state"] != JobState.COMPLETE.value
    assert Path(storage.get_clip(clip)["thumbnail_path"]).is_file()


def test_pictures_are_found_after_the_library_folder_moves(tmp_path):
    storage, (clip,) = library(tmp_path, "one.mp4")
    IndexEngine(storage, DrawingMedia(), FakeVisionProvider(), FakeTranscriptionProvider(),
                FakeEmbeddingProvider()).run_job(storage.list_jobs()[0]["id"])
    (tmp_path / "data").rename(tmp_path / "moved")
    moved = Storage(tmp_path / "moved")
    assert moved.list_clips()[0]["thumbnail_path"] == str(tmp_path / "moved" / "thumbnails" / f"{clip}.jpg")
    moved.thumbnail_file(clip).unlink()
    assert moved.get_clip(clip)["thumbnail_path"] == ""
    assert [row["id"] for row in moved.clips_without_picture()] == [clip]


def test_many_rows_are_matched_the_same_way(tmp_path):
    storage, ids = library(tmp_path, *(f"{i}.mp4" for i in range(30)))
    for clip in ids[::2]:
        drawn(storage.thumbnail_file(clip))
    storage.thumbnail_file(ids[1]).write_bytes(b"")  # Cut short by a full disk.
    assert {row["id"] for row in storage.clips_without_picture()} == set(ids[1::2])


def test_missing_pictures_are_made_between_folder_checks(tmp_path):
    storage, (one, two, gone) = library(tmp_path, "one.mp4", "two.mp4", "gone.mp4")
    (tmp_path / "gone.mp4").unlink()
    backend = Backend(storage, provider_factory=fake_provider_factory)
    backend.media = DrawingMedia(broken=("two.mp4",))
    heard = []
    backend.emit = lambda event, payload: heard.append(event)
    assert backend.make_pictures() == 1
    assert heard == ["libraryChanged"]
    assert storage.get_clip(one)["thumbnail_path"]
    # A clip that cannot give one is not tried again on every check.
    assert backend.make_pictures() == 0
    assert sorted(backend.media.asked) == ["one.mp4", "two.mp4"]


def test_an_earlier_black_picture_gets_one_more_try(tmp_path):
    storage, (dark, clear) = library(tmp_path, "dark.mp4", "clear.mp4")
    drawn(storage.thumbnail_file(dark), (0, 0))
    drawn(storage.thumbnail_file(clear))
    backend = Backend(storage, provider_factory=fake_provider_factory)
    backend.media = DrawingMedia()
    backend.make_pictures()
    assert backend.media.asked == ["dark.mp4"]
    drawn(storage.thumbnail_file(dark), (0, 0))
    again = Backend(storage, provider_factory=fake_provider_factory)
    again.media = DrawingMedia()
    again.make_pictures()
    assert again.media.asked == []
