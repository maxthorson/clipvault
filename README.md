# ClipVault

ClipVault is a local-first macOS application that turns a folder of MP4 game
clips into a searchable library. It extracts frames and audio, uses Apple
Silicon-native MLX models to describe and transcribe each clip, and combines
semantic and full-text search. Source videos are never modified.

The MVP targets macOS 15+ on an M5 Pro with 48 GB unified memory. A SwiftUI app
owns the user experience and supervises a Python engine that exclusively owns
SQLite and the ML pipeline. The original Windows/Ollama prototype remains at
the repository root for reference.

## Implemented foundation

- Durable jobs, fingerprints, artifacts, and SQLite migrations.
- Stable MP4 discovery and FFmpeg media extraction.
- MLX adapters for Qwen2.5-VL 7B 4-bit, Whisper large-v3-turbo, and BGE Small.
- Versioned controlled taxonomy assignments with quarantined novelty proposals.
- A local decision council: BGE retrieves candidates, while Laya-MLX and
  GLiClass must agree before a governed tag is accepted.
- Evidence-only synthesis and hybrid full-text/vector search.
- Versioned JSONL protocol with fake-provider test mode.
- SwiftUI library, search, jobs, settings, and menu-bar lifecycle.
- Game activity gating with a 60-second post-exit cooldown.

See [the development plan](docs/DEVELOPMENT_PLAN.md) and
[implementation status](docs/IMPLEMENTATION_STATUS.md) for scope and gates.

## Repository layout

- `src/clipvault/`: Python MLX engine, SQLite owner, indexing pipeline, model
  providers, search, and the JSONL worker protocol.
- `native/`: native SwiftUI macOS application and Python-worker supervision.
- `tests/`: automated tests for the Python engine and protocol behavior.
- `tools/`: Python-only corpus construction, benchmarking, and scoring tools;
  these are development utilities, not bundled application code.
- `evaluation/`: versioned, non-media evaluation definitions and reports.
  Private transcripts, extracted media, databases, and raw runs are ignored.

## Developer setup

```sh
brew install ffmpeg uv
uv sync --extra mlx --extra decisions --extra watch --extra dev
UV_CACHE_DIR=/tmp/clipvault-uv-cache uv run --extra dev pytest
swift build --package-path native --scratch-path /tmp/clipvault-swift-build
```

Run the backend with `uv run clipvault-engine`. Run the native app from the
repository root with:

```sh
CLIPVAULT_REPO="$PWD" swift run --package-path native ClipVaultApp
```

Set `CLIPVAULT_FAKE_PROVIDERS=1` to exercise the pipeline without model
downloads. Production providers never trigger an implicit download: open
Settings to inspect local model readiness and explicitly download missing
weights. The manager checks required disk space, reports progress, retries
interrupted transfers, reuses partial Hugging Face downloads, and respects
offline mode.
