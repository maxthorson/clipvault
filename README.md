# Clipvault

Find any moment in your gameplay clips by what happened, who said what, or where it was, all on your own computer.

<!-- Hero GIF: type `my kills Mid Vent`, the clip opens at the moment -->

Clipvault is a local open source tool to help organize and create a searchable database of your clips.

The whole point is to be able to find funny moment, times where your friends said things, cool moments, that may not always be tracked by the clipping software you use. Softwares like Medal and Steelseries GG either require an always online approach to have your clips, or a lack of good tagging for things that happen within the clip, making finding an old good clip difficult to do. However, what reason does anyone have to upload all of their clips to the cloud for some simple processing? In comes Clipvault. Everything is locally processed and thus, everything stays on your computer and nice and secure.

## Mac and Windows

| | Mac | Windows |
| --- | --- | --- |
| Built with | SwiftUI app, Python engine | App and engine both in Rust |
| Where | `main` (this branch) | [`windows-rust`](https://github.com/maxthorson/clipvault/tree/windows-rust/windows) branch, in `windows/` |
| State | The main version | Works, but unfinished. Only tested on one Windows 11 laptop so far |

The Windows version is a port of the Mac one, made to look and work the same.

## What it does

- **Search by moment:** `my kills Mid Vent`, `spike planted`, `my ace`, `Forza drift`.
- **Search by speech:** `chat:"nice try"` or `voice:"nice try"` finds what was said, on the right audio channel.
- **Search by details:** game, map, date, resolution and more, like `Forza 1080p`, `60 fps` or `Lotus October 22`.
- **Jump straight there:** timeline markers, synced transcripts, and every original audio track with separate mute.
- **Keep your files as they are:** original filenames and streams stay untouched, and export copies the original file.

## How clips become searchable

1. Find stable MP4, MOV and M4V files and read recorder metadata and each audio track with FFmpeg.
2. Sample the timeline every half second and transcribe speech locally with Whisper.
3. Identify the game from capture info, HUD layout and Qwen2.5-VL when needed, then check on-screen evidence for events and places.
4. Build a title and timed highlights. Unknown stays unknown instead of guessed.
5. Save it all in SQLite for text, filter and vector search.

## Privacy

Everything runs on your computer. Clipvault has no account, no telemetry and no cloud processing. The only time it goes online is when you choose to download the models in Settings. Your index and transcripts stay in `~/Library/Application Support/Clipvault` on Mac or `%LOCALAPPDATA%\Clipvault` on Windows, and your clips stay where they are.

The project will remain free, open source, and does not collect any data at all. (mainly because i dont know how to do that and think its scummy)

## Requirements

### Mac

- A Mac with Apple Silicon (M1 or newer) on macOS 15 or later
- 16 GB of memory or more recommended (indexing peaks around 9 GB; developed on a 48 GB machine)
- About 8 GB of free disk space for the models, plus room for your index
- Tesseract for on-screen text (`brew install tesseract`)

### Windows

- 64-bit Windows 10 (version 1903) or later. Only Windows 11 has been tested
- A graphics card with 10 GB of memory or more recommended. It ran on an 8 GB RTX 4070 Laptop. Smaller cards are slower, and a lighter video model can be picked in Settings
- About 8.4 GB of free disk space for the models, plus room for your index

## Install

### Mac

A prebuilt `Clipvault.app` will be on the [Releases](https://github.com/maxthorson/clipvault/releases) page with v0.1. Until then, build it from source.

```sh
brew install ffmpeg tesseract uv
git clone https://github.com/maxthorson/clipvault
cd clipvault
uv sync --locked --python 3.12 --extra mlx --extra watch
swift run --package-path native Clipvault
```

Building the app needs Xcode with Swift 6. Run the last command from the repository root.

### Windows

There is no download yet. The `windows-rust` branch has scripts that build an installer, `ClipVault-Setup.exe`, with FFmpeg and Tesseract included. See the [build steps](https://github.com/maxthorson/clipvault/tree/windows-rust/windows#build) and the [installer notes](https://github.com/maxthorson/clipvault/blob/windows-rust/windows/native/PROGRAMS.md). The installer isn't signed, so Windows may show a SmartScreen warning.

## Usage

1. Open Clipvault and pick your clips folder in Settings.
2. Download the models in Settings (one time).
3. Try **Import clips** on a few files first. Scanning a whole folder indexes your full backlog, which takes a while.
4. Search. Open a result to jump to the moment, read the transcript, or mute tracks.

Prefer the terminal? On the Mac, `.venv/bin/clipvault --help` covers scanning, indexing, jobs and search without the app.

## Current limits

- The Windows version is unfinished. It lives on its own branch, has only run on one laptop, and has not been compared side by side with the Mac app yet.
- No Linux version yet.
- Event detection is strongest in Valorant, Fortnite and racing games. Other games get a smaller set of supported announcements.
- Unusual HUD layouts, spectator views and non-English text can lead to missed or wrong moments.

## Roadmap

- [x] Local indexing, search and playback
- [ ] Finish and test the Windows version on more PCs
- [ ] Prebuilt, signed downloads for Mac and Windows
- [ ] Labeled test set across more games to measure accuracy
- [ ] Better detection of short events and personal awards
- [ ] Speaker grouping you confirm yourself
- [ ] Linux version

## How it was made

This project is majority created with ChatGPT Codex, with responsible use by the developer to ensure output is meaningful and correct.
<sub><sup> i did write the readme tho <3 </sup></sub>

<sub><sup> btw if you charge for products made almost entirely with ai, youre weird </sup></sub>

also anything related to visual design, like the ui, is fully planned and sketched out by me, and anything artistic (like logos, pngs, icons, etc) are either free to use or created by me, please never replace real artists with ai.

## Developer setup

These steps are for the Mac app and the Python engine. For Windows, see the [Windows README](https://github.com/maxthorson/clipvault/tree/windows-rust/windows#readme).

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

## Contributing

Start with [CLAUDE.md](CLAUDE.md) and the [engineering handoff](docs/HANDOFF.md), which covers developer setup, tests and a smoke test that needs no clips or models. The [app walkthrough](docs/PRESENTATION.md) shows more searches. The old Windows/Tk prototype now lives on the [`windows-prototype`](https://github.com/maxthorson/clipvault/tree/windows-prototype) branch.

## License

MIT. See [LICENSE](LICENSE). Models and FFmpeg keep their own licenses; see [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES.md).
