from __future__ import annotations

import json
import subprocess
from pathlib import Path

from clipvault.domain import ProbeResult
from clipvault.recording import recording_info


TIMELINE_SAMPLE_INTERVAL_SECONDS = 0.5


class MediaError(RuntimeError):
    pass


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
        duration = float(data.get("format", {}).get("duration", 0) or 0)
        streams = sum(1 for stream in data.get("streams", []) if stream.get("codec_type") == "audio")
        return ProbeResult(duration=duration, audio_streams=streams, recording=recording_info(path, data))

    def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
        output_dir.mkdir(parents=True, exist_ok=True)
        output_pattern = output_dir / "frame-%06d.jpg"
        rate = 1.0 / TIMELINE_SAMPLE_INTERVAL_SECONDS
        self._run([
            self.ffmpeg, "-i", str(path), "-vf",
            f"fps={rate:g},scale={self.frame_width}:-1",
            "-q:v", "2", str(output_pattern), "-y", "-loglevel", "error",
        ], timeout=max(180, int(duration * 4)))
        frames = sorted(output_dir.glob("frame-*.jpg"))
        if not frames:
            raise MediaError("ffmpeg produced no frames")
        return frames

    def extract_audio(self, path: Path, output_dir: Path, stream_count: int) -> list[Path]:
        output_dir.mkdir(parents=True, exist_ok=True)
        outputs = []
        for index in range(stream_count):
            output = output_dir / f"audio-{index}.wav"
            self._run([
                self.ffmpeg, "-i", str(path), "-map", f"0:a:{index}", "-vn",
                "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1",
                str(output), "-y", "-loglevel", "error",
            ])
            if not output.exists() or output.stat().st_size <= 44:
                raise MediaError(f"Audio track {index + 1} could not be decoded")
            outputs.append(output)
        return outputs

    def extract_thumbnail(self, path: Path, output: Path, duration: float) -> Path:
        output.parent.mkdir(parents=True, exist_ok=True)
        self._run([
            self.ffmpeg, "-ss", str(max(duration * 0.3, 0)), "-i", str(path),
            "-frames:v", "1", "-q:v", "3", "-vf", "scale=640:-1",
            str(output), "-y", "-loglevel", "error",
        ])
        return output
