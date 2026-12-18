# Clipvault

[Start here for Claude Code](CLAUDE.md) · [Engineering handoff](docs/HANDOFF.md) · [App walkthrough](docs/PRESENTATION.md)

Clipvault is a local open source tool to help organize and create a searchable database of your clips.

The whole point is to be able to find funny moment, times where your friends said things, cool moments, that may not always be tracked by the clipping software you use. Softwares like Medal and Steelseries GG either require an always online approach to have your clips, or a lack of good tagging for things that happen within the clip, making finding an old good clip difficult to do. However, what reason does anyone have to upload all of their clips to the cloud for some simple processing? In comes Clipvault. Everything is locally processed and thus, everything stays on your computer and nice and secure.

## How clips become searchable

1. Discover stable MP4, MOV and M4V files. Probe recorder metadata and individual audio streams with FFmpeg.
2. Sample the timeline every half second and transcribe speech locally with Whisper.
3. Identify the game using capture metadata, layout features and Qwen2.5-VL when needed. Check on-screen evidence for events and locations.
4. Build a title and timed highlights. Use the optional decision council for controlled tags when its dependencies and weights are installed.
5. Save the result in SQLite for text, metadata and vector search. Try `my kills Mid Vent`, `Forza 1080p` or `chat:"nice try"`.

## This is a work in progress
  I am making this on my Macbook Pro, using MLX because its currently the most powerful computer I have right now, and its easy to multitask. However I do plan on bringing this to a wider audience, because most of it is made with a python backend, so it can be run with just a simple command, listed below!

This project is majority created with ChatGPT Codex, with responsible use by the developer to ensure output is meaningful and correct.
<sub><sup> i did write the readme tho <3 <sup><sub>

The project will remain free, open source, and does not collect any data at all. (mainly because i dont know how to do that and think its scummy)

<sub><sup> btw if you charge for products made almost entirely with ai, youre weird <sup><sub>

also anything related to visual design, like the ui, is fully planned and sketched out by me, and anything artistic (like logos, pngs, icons, etc) are either free to use or created by me, please never replace real artists with ai.

## Implemented foundation

- Durable jobs, fingerprints, artifacts, and SQLite migrations.
- Stable MP4, MOV and M4V discovery and FFmpeg media extraction.
- MLX adapters for Qwen2.5-VL 7B 4-bit, Whisper large-v3-turbo, and BGE Small.
- Versioned controlled taxonomy assignments with quarantined novelty proposals.
- An optional local decision council: BGE retrieves candidates, while Laya-MLX and
  GLiClass must agree before a governed tag is accepted.
- Evidence-only synthesis and hybrid full-text/vector search.
- Versioned JSONL protocol with fake-provider test mode.
- SwiftUI library, search, jobs, settings, and menu-bar lifecycle.
- Whole-library scanning plus bounded one-clip or multi-clip test runs.
- In-app clip playback with timed moments, synchronized transcripts, and
  original-file export.
- Game activity gating with a 60-second post-exit cooldown.

See [the development plan](docs/DEVELOPMENT_PLAN.md) and
[implementation status](docs/IMPLEMENTATION_STATUS.md) for scope and gates.

## Repository layout

- `src/clipvault/`: Python MLX engine, SQLite owner, indexing pipeline, model
  providers, search, and the JSONL worker protocol.
- `native/`: native SwiftUI macOS application and Python-worker supervision.
- `tests/`: automated tests for the Python engine and protocol behavior.
- `tools/`: packaging scripts, corpus construction, benchmarking and scoring tools;
  these are development utilities, not bundled application code.
- `evaluation/`: versioned, non-media evaluation definitions and reports.
  Private transcripts, extracted media, databases, and raw runs are ignored.

## Developer setup

Target Apple Silicon, macOS 15+, Xcode with Swift 6 and Python 3.12.
For a fresh checkout, run these commands from the repository root.

```sh
brew install ffmpeg tesseract uv
uv sync --locked --python 3.12 --extra mlx --extra watch --extra dev
.venv/bin/python -m pytest
swift test --package-path native -c release
```

Launch with a temporary library and fake model providers for a smoke test.

```sh
CLIPVAULT_REPO="$PWD" CLIPVAULT_DATA_DIR="$(mktemp -d)" CLIPVAULT_FAKE_PROVIDERS=1 \
  swift run --package-path native Clipvault
```

For a real local library, omit the temporary directory and fake-provider overrides.
Use Settings to download missing models explicitly. For the headless CLI, run
`.venv/bin/clipvault --help`. See the [handoff](docs/HANDOFF.md) for the
worker protocol, optional models, packaging, testing and current limitations.
