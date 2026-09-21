# ClipVault Implementation Status

Last updated: 2026-09-20

## Current milestone

Milestone 3 — validate and benchmark the real MLX pipeline on the reference Mac.

## Completed

- Preserved the original Windows/Ollama prototype for reference.
- Built the Python package, SQLite migration, durable jobs, media layer,
  providers, synthesis, hybrid search, and JSONL protocol.
- Built the SwiftUI shell and menu-bar lifecycle.
- Added stable-file discovery, game gating, and the post-exit coordinator.
- Installed FFmpeg 9.0.2 and the locked Python/MLX environment.
- Validated provider APIs against the installed MLX packages.

## Verification ledger

- Python tests: 10 passed.
- Python bytecode compilation: passed.
- JSONL protocol smoke test: passed.
- Native Swift application target: builds successfully with Swift 6.4.
- MLX Metal initialization and API introspection: passed outside the sandbox.
- `git diff --check`: passed.

## Next action

Add an explicit model download manager, then run a representative MP4 corpus
through the real providers while measuring latency, peak memory, and quality.

## Remaining release work

- Add model progress, retry, disk checks, and offline states.
- Add cooperative in-flight cancellation and artifact-level resume.
- Bundle Python and an LGPL-compatible FFmpeg build in the `.app`.
- Run the 100-clip soak, restart, quality, and 36 GB memory gates.
- Complete signing, notarization, and owner workflow testing.

## Blockers

- Full native tests, packaging, signing, and release UI validation require Xcode;
  this host currently has Command Line Tools only. The app target does compile.
- Real benchmarking requires a representative clip corpus and several gigabytes
  of model downloads; neither should be silently fabricated or downloaded.
