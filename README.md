# Clipvault

Clipvault is a local open source tool to help organize and create a searchable database of your clips.

The whole point is to be able to find funny moment, times where your friends said things, cool moments, that may not always be tracked by the clipping software you use. Softwares like Medal and Steelseries GG either require an always online approach to have your clips, or a lack of good tagging for things that happen within the clip, making finding an old good clip difficult to do. However, what reason does anyone have to upload all of their clips to the cloud for some simple processing? In comes Clipvault. Everything is locally processed and thus, everything stays on your computer and nice and secure.

## The clips go through multiple stages 

1. Splice the clip into 0.5 second interval frames
2. Run the clip audio through a local Whisper model to extract speech
3. Run the clip through a Llava Vision model to identify what is going on in the clip
4. Run the clip through a GLI model council to determine proper tags for the clips
5. Save everything into an indexable SQL database that allows for quick search

   # THIS IS A WORK IN PROGRESS
     I am making this on my Macbook Pro, using MLX because its currently the most powerful computer I have right now, and its easy to multitask. However I do plan on bringing this to a wider audience, because most of it is made with a python backend, so it can be run with just a simple command, listed below!

   ## This project is majority created with ChatGPT Codex, with responsible use by the developer to ensure output is meaningful and correct.
   <sub><sup> i did write the readme tho <3 <sup><sub>
   
   The project will remain free, open source, and does not collect any data at all. (mainly because i dont know how to do that and think its scummy)
   
   <sub><sup> btw if you charge for products made almost entirely with ai, youre weird <sup><sub>

   also anything related to visual design, like the ui, is fully planned and sketched out by me, and anything artistic (like logos, pngs, icons, etc) are either free to use or created by me, please never replace real artists with ai. 
   

## Implemented foundation

- Durable jobs, fingerprints, artifacts, and SQLite migrations. (this means stuff wont fail and leave some breadcrumbs)
- Stable MP4 discovery and FFmpeg media extraction. (can get pesky multi layered audio tracks like steelseries gg does)
- MLX adapters for Qwen2.5-VL 7B 4-bit, Whisper large-v3-turbo, and BGE Small. (mlx because im on apple silicon, ollama and other stuff coming soon)
- Versioned controlled taxonomy assignments with quarantined novelty proposals. 
- A local decision council: BGE retrieves candidates, while Laya-MLX and 
  GLiClass must agree before a governed tag is accepted. (makes a bunch of GLI decision models decided on the tags, so that the tags are more likely to be right)
- Evidence-only synthesis and hybrid full-text/vector search. (this means the model wont hallucinate stuff in the clip and gum up search results)
- Versioned JSONL protocol with fake-provider test mode. (this is for me, and maybe you, to test)
- SwiftUI library, search, jobs, settings, and menu-bar lifecycle. (because i like apple design and dont want to suffer through making python look good right now)
- Game activity gating with a 60-second post-exit cooldown. (so that local models dont start running while youre whiffing on your opps)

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
