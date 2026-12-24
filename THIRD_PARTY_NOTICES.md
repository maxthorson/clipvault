# Third-party notices

Clipvault's own code is under the [MIT License](LICENSE). The models and tools
below keep their own licenses. Models are not stored in this repository; they
are downloaded on your Mac when you choose to install them in Settings.

## Models

| Model | Used for | License |
| --- | --- | --- |
| [Qwen3.5 9B](https://huggingface.co/Qwen/Qwen3.5-9B) (MLX 4-bit conversion [`lmstudio-community/Qwen3.5-9B-MLX-4bit`](https://huggingface.co/lmstudio-community/Qwen3.5-9B-MLX-4bit)) | Game and on-screen visual analysis | Apache-2.0 |
| [Whisper large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo) (MLX conversion by mlx-community) | Speech transcription | MIT |
| [BGE Small English v1.5](https://huggingface.co/BAAI/bge-small-en-v1.5) | Search embeddings | MIT |
| Laya (MLX conversion `aac6fef/laya-mlx`), optional | Tag decision council | Apache-2.0 (code); see the model card for the weights |
| GLiClass Edge v3 (`knowledgator/gliclass-edge-v3.0`), optional | Tag decision council | See the model card |

Earlier versions of Clipvault used [Qwen2.5-VL 7B Instruct](https://huggingface.co/Qwen/Qwen2.5-VL-7B-Instruct)
(Apache-2.0). A copy already on your Mac is no longer used. Other models and sizes can
use different licenses. Check again before switching models.

## Bundled tools

- **FFmpeg 9.0.2** is bundled in packaged builds as separate `ffmpeg` and
  `ffprobe` programs. It is built with `--disable-gpl --disable-nonfree`, so it
  is licensed under the GNU LGPL v2.1 or later. The license text ships inside
  the app bundle. Source: https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz, built
  with [`tools/build_ffmpeg_macos.sh`](tools/build_ffmpeg_macos.sh).
- **Tesseract OCR** (Apache-2.0) is installed separately by the user and is not bundled.

## Fonts in the Windows app

- **Mona Sans** (copyright 2022 The Mona Sans Project Authors) is under the SIL
  Open Font License 1.1. The font is unchanged. Its license is next to it, in
  [`windows/crates/cv-app/assets/OFL.txt`](windows/crates/cv-app/assets/OFL.txt).

## Python libraries

The engine uses MLX, mlx-vlm, mlx-whisper and mlx-embedding-models (MIT),
huggingface-hub, OpenCV, watchdog and transformers (Apache-2.0), NumPy and
PyTorch (BSD-style) and Pillow (MIT-CMU). Exact versions are pinned in
`uv.lock` and `requirements-macos.lock`.
