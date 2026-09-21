# ClipVault Apple Silicon MVP Plan

Status: accepted on 2026-09-20.

ClipVault will be a native SwiftUI macOS application backed by a bundled arm64
Python 3.12+ MLX engine. The reference and acceptance machine is an M5 Pro with
48 GB unified memory. The owner selects an MP4 clip folder and game apps;
ClipVault builds a resumable local index, remains active in the menu bar, queues
new stable clips during play, and indexes them after every selected game exits
plus a 60-second cooldown.

## Architecture

- Swift owns onboarding, folder/game selection, menu-bar lifecycle, views, and
  child-process supervision.
- Python exclusively owns SQLite, discovery, jobs, media extraction, MLX
  providers, synthesis, and search.
- Swift and Python use versioned newline-delimited JSON-RPC on stdin/stdout;
  diagnostics use stderr.
- Application data lives in `~/Library/Application Support/ClipVault/`.
- Source media is immutable. The prototype `data/` index is not migrated.
- Models are downloaded during onboarding. Defaults are Qwen2.5-VL 7B 4-bit,
  Whisper large-v3-turbo, and BGE Small through MLX.
- Heavy providers run sequentially and may use batch-scoped subprocesses so
  process exit deterministically releases unified memory.

## Milestones

1. Characterize pure prototype behavior with tests and a corpus manifest.
2. Establish the typed Python package, provider interfaces, migrations, durable
   job state machine, search fusion, and JSON-RPC server.
3. Implement and benchmark MLX providers on the reference Mac. Stop if peak
   memory exceeds 36 GB or quality gates fail.
4. Build the SwiftUI app and menu-bar lifecycle against a fake then real worker.
5. Add stable-file watching and selected-game exit gating.
6. Bundle Python and LGPL-compatible ffmpeg, harden downloads and diagnostics,
   then run the release soak test.

## Acceptance gates

- Every healthy corpus clip completes or exposes an actionable error.
- Source media is never modified, moved, renamed, or deleted.
- Cancellation/restart creates no duplicate jobs or clips.
- At least 90% of curated queries return a relevant clip in the top five.
- Confirmed-event false positives remain below 2% on labeled negatives.
- At least 90% of labeled spoken phrases are searchable.
- Peak ClipVault memory remains at or below 36 GB.
- A 100-clip run has no unbounded memory, database, or temporary-file growth.
- Clips captured during play remain queued and process once after game exit.
- The owner completes setup, indexing, search, restart, and quit without Terminal.

## Continuity protocol

Implementation proceeds in small verified checkpoints. `docs/IMPLEMENTATION_STATUS.md`
records completed work, checks, blockers, and the exact next action. Stable
architectural decisions also update `AGENTS.md`. Commits are local unless the
owner explicitly requests a push.
