from __future__ import annotations

import json
import re
import subprocess
import uuid
import wave
from functools import lru_cache
from pathlib import Path

from clipvault.domain import ProbeResult
from clipvault.recording import recording_info


TIMELINE_SAMPLE_INTERVAL_SECONDS = 0.5
HDR_TRANSFERS = {"smpte2084", "arib-std-b67"}
PLAYABLE_CONTAINERS = {".mp4", ".mov", ".m4v"}
# Where to look for a clip's picture, as parts of its length, until one is clear.
THUMBNAIL_MOMENTS = (0.3, 0.5, 0.7, 0.15, 0.9, 0.0)
CLEAR_PICTURE = 8.0


def picture_detail(path: Path) -> float:
    """How much a picture shows: 0 if it cannot be read, below CLEAR_PICTURE if it is about one shade."""
    from PIL import Image, ImageStat
    try:
        with Image.open(path) as image:
            small = image.convert("L").resize((64, 36))
    except (OSError, ValueError):
        return 0.0
    return max(0.01, ImageStat.Stat(small).stddev[0])


@lru_cache(maxsize=4)
def _av1_decoding(ffmpeg: str) -> str:
    """How this FFmpeg can read AV1: by itself, on the video hardware or not at all."""
    def listed(option):
        return subprocess.run([ffmpeg, "-hide_banner", option], capture_output=True, timeout=30).stdout
    try:
        if any(name in listed("-decoders") for name in (b"libdav1d", b"libaom-av1")):
            return "software"
        return "hardware" if b"videotoolbox" in listed("-hwaccels") else ""
    except (OSError, subprocess.SubprocessError):
        return ""


class MediaError(RuntimeError):
    pass


def _is_picture(stream: dict) -> bool:
    return stream.get("codec_type") == "video" and not stream.get("disposition", {}).get("attached_pic")


class FFmpegMedia:
    def __init__(
        self, ffmpeg: str = "ffmpeg", ffprobe: str = "ffprobe", *,
        frame_width: int = 512,
    ):
        if frame_width < 64:
            raise ValueError("frame_width must be at least 64 pixels")
        self.ffmpeg = ffmpeg
        self.ffprobe = ffprobe
        self.frame_width = frame_width
        self._streams: tuple = ()
        # What was wrong with each track last extracted: silent, unread or partial.
        self.audio_trouble: dict[int, str] = {}

    def _run(self, command: list[str], timeout: int = 180) -> subprocess.CompletedProcess:
        try:
            return subprocess.run(command, check=True, capture_output=True, timeout=timeout)
        except (OSError, subprocess.SubprocessError) as error:
            raise MediaError(str(error)) from error

    def probe(self, path: Path) -> ProbeResult:
        result = self._run([
            self.ffprobe, "-v", "error", "-print_format", "json",
            "-show_format", "-show_streams", str(path),
        ], timeout=30)
        data = json.loads(result.stdout)
        if not any(_is_picture(stream) for stream in data.get("streams", [])):
            raise MediaError("This file has no video, only sound")
        duration = float(data.get("format", {}).get("duration", 0) or 0) or self._measure(path)
        data.setdefault("format", {}).setdefault("duration", str(duration))
        streams = sum(1 for stream in data.get("streams", []) if stream.get("codec_type") == "audio")
        return ProbeResult(duration=duration, audio_streams=streams, recording=recording_info(path, data))

    def _measure(self, path: Path) -> float:
        """Find the length of a recording that was cut off before it was finished."""
        result = self._run([
            self.ffprobe, "-v", "error", "-show_entries", "packet=pts_time",
            "-of", "csv=p=0", str(path),
        ], timeout=self._patience(path))
        times = [float(t) for line in result.stdout.split() if (t := line.strip(b",")) not in (b"", b"N/A")]
        return max(times, default=0.0)

    @staticmethod
    def _patience(path: Path) -> int:
        """Allow a long recording on a slow drive the time it takes to read."""
        return max(180, path.stat().st_size // 20_000_000)

    def _video(self, path: Path) -> dict:
        key = (path, path.stat().st_mtime)
        known = self._streams  # Indexing and playback can ask at the same time.
        if not known or known[0] != key:
            result = self._run([
                self.ffprobe, "-v", "error", "-print_format", "json", "-select_streams", "V:0",
                "-show_entries", "stream=codec_name,codec_tag_string,color_transfer", str(path),
            ], timeout=30)
            known = self._streams = key, next(iter(json.loads(result.stdout).get("streams", [])), {})
        return known[1]

    def _reading(self, path: Path) -> tuple[list[str], str]:
        """Extra input options and scaling needed for this file's picture.

        Both are empty for ordinary H.264 and HEVC, so their frames stay the same.
        """
        video = self._video(path)
        options, color = [], ""
        if video.get("codec_name") == "av1":
            decoding = _av1_decoding(self.ffmpeg)
            if not decoding:
                raise MediaError("This build of FFmpeg cannot read AV1 video")
            if decoding == "hardware":
                options = ["-hwaccel", "videotoolbox"]
        if video.get("color_transfer") in HDR_TRANSFERS:
            # Without this, HDR frames look gray to the vision model and in thumbnails.
            color = ":out_color_matrix=bt709:out_primaries=bt709:out_transfer=bt709:out_range=pc"
        return options, color

    def _run_picture(self, options: list[str], command: list[str], timeout: int) -> None:
        try:
            self._run([self.ffmpeg, *options, *command], timeout=timeout)
        except MediaError as error:
            if options:
                raise MediaError("This Mac could not read this AV1 video. AV1 needs an M3 chip or newer") from error
            raise

    def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
        output_dir.mkdir(parents=True, exist_ok=True)
        output_pattern = output_dir / "frame-%06d.jpg"
        rate = 1.0 / TIMELINE_SAMPLE_INTERVAL_SECONDS
        options, color = self._reading(path)
        self._run_picture(options, [
            "-i", str(path), "-vf",
            f"fps={rate:g},scale={self.frame_width}:-1{color}",
            "-q:v", "2", str(output_pattern), "-y", "-loglevel", "error",
        ], timeout=max(180, int(duration * 4)))
        frames = sorted(output_dir.glob("frame-*.jpg"))
        if not frames:
            raise MediaError("ffmpeg produced no frames")
        return frames

    def _audio_lengths(self, path: Path) -> tuple[float, list[float]]:
        """The recording's length, and when each audio track should end."""
        data = json.loads(self._run([
            self.ffprobe, "-v", "error", "-print_format", "json",
            "-show_entries", "stream=codec_type,start_time,duration:format=start_time,duration", str(path),
        ], timeout=30).stdout)

        def number(row, key):
            try:
                return float(row.get(key) or 0)
            except ValueError:
                return 0.0

        file = data.get("format", {})
        began, total = number(file, "start_time"), number(file, "duration")
        tracks = [row for row in data.get("streams", []) if row.get("codec_type") == "audio"]
        return total, [max(0.0, number(row, "start_time") - began) + number(row, "duration")
                       if number(row, "duration") else total for row in tracks]

    def extract_stills(self, path: Path, output_dir: Path, times: list[float], width: int = 1920) -> list[Path]:
        """Single large frames. Seeking to a few is much faster than decoding the whole clip."""
        output_dir.mkdir(parents=True, exist_ok=True)
        options, color = self._reading(path)
        stills = []
        for index, at in enumerate(times):
            output = output_dir / f"still-{index:02d}.jpg"
            seek, source = ["-ss", f"{at:.3f}"], ["-i", str(path)]
            picture = ["-frames:v", "1", "-q:v", "2", "-vf", f"scale={width}:-2{color}",
                       str(output), "-y", "-loglevel", "error"]
            try:
                self._run_picture(options, [*seek, *source, *picture], timeout=180)
            except MediaError:
                # TS files have no index to jump with, so read up to that point instead.
                self._run_picture(options, [*source, *seek, *picture], timeout=self._patience(path))
            if output.exists():  # A time after the last frame gives no picture.
                stills.append(output)
        return stills

    def extract_audio(self, path: Path, output_dir: Path, stream_count: int) -> list[Path]:
        """Write each track as the speech model reads it, on the clip's own timeline.

        One broken track does not cost the others their transcript. `audio_trouble`
        names the tracks with nothing to hear, or less than the file promised.
        """
        output_dir.mkdir(parents=True, exist_ok=True)
        self.audio_trouble = {}
        outputs, failure = [], None
        total, lengths = self._audio_lengths(path) if stream_count else (0.0, [])
        # A track can start late or have gaps. Without silence in their place, all speech
        # after them would be timed too early. A damaged time must not write hours of it.
        timeline = ["-af", "aresample=async=1:first_pts=0", "-t", f"{total + 1:.3f}"] if total else []
        for index in range(stream_count):
            output = output_dir / f"audio-{index}.wav"
            output.unlink(missing_ok=True)
            error = None
            try:
                said = self._run([
                    self.ffmpeg, "-i", str(path), "-map", f"0:a:{index}", "-vn", *timeline,
                    "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1",
                    str(output), "-y", "-loglevel", "error",
                ], timeout=self._patience(path)).stderr
            except MediaError as problem:
                if not isinstance(problem.__cause__, subprocess.CalledProcessError):
                    raise
                error, said = problem, problem.__cause__.stderr
            # A lost drive or a full disk says nothing about the track.
            if not path.exists() or re.search(rb"no space left|input/output error|permission denied", said or b"", re.I):
                raise error or MediaError(f"Audio track {index + 1} could not be read to its end")
            heard = self._wav_seconds(output)
            expected = lengths[index] if index < len(lengths) else 0.0
            if not heard:
                self.audio_trouble[index] = "unread" if said else "silent"
                failure = failure or error
                self._write_silence(output)
            elif said and heard < expected - max(1.0, expected / 20):
                self.audio_trouble[index] = "partial"
            outputs.append(output)
        unread = [index for index, kind in self.audio_trouble.items() if kind == "unread"]
        if unread and len(unread) == stream_count:
            raise MediaError(f"Audio track {unread[0] + 1} could not be decoded") from (
                failure.__cause__ if failure else None)
        return outputs

    @staticmethod
    def _wav_seconds(path: Path) -> float:
        try:
            with wave.open(str(path)) as sound:
                return sound.getnframes() / sound.getframerate()
        except (OSError, EOFError, wave.Error):
            return 0.0

    @staticmethod
    def _write_silence(path: Path) -> None:
        with wave.open(str(path), "wb") as sound:
            sound.setparams((1, 2, 16000, 0, "NONE", ""))

    def extract_thumbnail(self, path: Path, output: Path, duration: float) -> Path:
        """Write one picture that stands for the clip.

        The first choice can be a black loading screen, or lie after the last frame of
        a file whose sound runs longer than its video. So other moments get a turn, and
        the clearest picture is kept. An earlier picture stays until there is a new one.
        """
        output.parent.mkdir(parents=True, exist_ok=True)
        options, color = self._reading(path)
        partial = output.with_name(f"{output.stem}-{uuid.uuid4().hex[:8]}.partial.jpg")
        chosen = partial.with_suffix(".best")
        source = ["-i", str(path)]
        picture = ["-frames:v", "1", "-q:v", "3", "-vf", f"scale=640:-1{color}",
                   str(partial), "-y", "-loglevel", "error"]
        best, failure, patience = 0.0, None, 2
        try:
            for at in dict.fromkeys(round(max(duration * part, 0), 3) for part in THUMBNAIL_MOMENTS):
                partial.unlink(missing_ok=True)
                seek = ["-ss", f"{at:.3f}"]
                try:
                    self._run_picture(options, [*seek, *source, *picture], timeout=180)
                except MediaError as error:
                    failure = error
                    if best or not patience or not path.exists():
                        continue
                    patience -= 1
                    try:
                        # TS files have no index to jump with, so read up to that point instead.
                        self._run_picture(options, [*source, *seek, *picture], timeout=self._patience(path))
                    except MediaError as error:
                        failure = error
                        continue
                shown = picture_detail(partial)
                if shown > best:
                    best = shown
                    partial.replace(chosen)
                if best >= CLEAR_PICTURE:
                    break
            if not best:
                raise MediaError("No picture could be made from this video") from failure
            chosen.replace(output)
        finally:
            partial.unlink(missing_ok=True)
            chosen.unlink(missing_ok=True)
        return output

    def plays_as_is(self, path: Path) -> bool:
        """Whether macOS can open this file. It rejects HEVC tagged hev1, as Steam writes it."""
        return (path.suffix.lower() in PLAYABLE_CONTAINERS
                and self._video(path).get("codec_tag_string") != "hev1")

    def rewrap(self, path: Path, output: Path) -> Path:
        """Copy the same picture and sound, unchanged, into an MP4 that macOS opens."""
        output.parent.mkdir(parents=True, exist_ok=True)
        partial = output.with_suffix(".partial")
        tag = ["-tag:v", "hvc1"] if self._video(path).get("codec_name") == "hevc" else []
        try:
            self._run([
                self.ffmpeg, "-i", str(path), "-map", "0:V:0", "-map", "0:a?", "-c", "copy", *tag,
                "-f", "mp4", str(partial), "-y", "-loglevel", "error",
            ], timeout=self._patience(path))
            partial.replace(output)
        finally:
            partial.unlink(missing_ok=True)
        return output
