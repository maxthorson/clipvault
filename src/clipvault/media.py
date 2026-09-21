from __future__ import annotations

import json
import subprocess
from pathlib import Path

from clipvault.domain import ProbeResult


FRAME_TIMES = (0.10, 0.22, 0.38, 0.55, 0.72, 0.90)


class MediaError(RuntimeError):
    pass


class FFmpegMedia:
    def __init__(self, ffmpeg: str = "ffmpeg", ffprobe: str = "ffprobe"):
        self.ffmpeg = ffmpeg
        self.ffprobe = ffprobe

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
        return ProbeResult(duration=duration, audio_streams=streams)

    def extract_frames(self, path: Path, output_dir: Path, duration: float) -> list[Path]:
        output_dir.mkdir(parents=True, exist_ok=True)
        frames = []
        for index, fraction in enumerate(FRAME_TIMES, start=1):
            output = output_dir / f"frame-{index}.jpg"
            seek = max(duration * fraction, 0)
            self._run([
                self.ffmpeg, "-ss", str(seek), "-i", str(path), "-frames:v", "1",
                "-q:v", "2", "-vf", "scale=1280:-1", str(output), "-y", "-loglevel", "error",
            ])
            if output.exists():
                frames.append(output)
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
            if output.exists():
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
