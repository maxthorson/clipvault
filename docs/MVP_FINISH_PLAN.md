# Clipvault MVP finish plan

Status: active product-completion plan, 2026-09-22.

The priority is a dependable product that accepts a folder of supported clips,
finishes local indexing without supervision, survives interruption, and makes
the result searchable. Further model tuning is subordinate to that workflow.

## Chunk 1 — lock the engine baseline

- Keep full-timeline sampling at 0.5 seconds and bounded six-frame inference.
- Lock 512-pixel input, 320 output tokens, segment checkpoints, and versioned
  taxonomy/game profiles.
- Keep models lazy and batch-resident; close database/file resources promptly.
- Retain reproducible performance, quality, and memory reports.

Exit: a healthy clip completes locally, a retry resumes expensive work, cached
work allocates no model memory, and the selected configuration has no measured
quality regression.

Status: complete for the current configuration. See `PERFORMANCE_PLAN.md`.

## Chunk 2 — make the engine usable without the app

- Support MP4, MOV, and M4V consistently in discovery, targeted scans, native
  file selection, review, and original-format export.
- Provide a human-facing `clipvault` CLI for configuration, scan/index, status,
  jobs, search, and model management over the same engine services as SwiftUI.
- Build the wheel and verify scripts plus non-Python package data.

Exit: a user or recovery script can configure a folder, index it, inspect jobs,
and search without launching SwiftUI.

Status: complete and covered by the full Python suite.

## Chunk 3 — harden the owner workflow

- Turn first-run setup into an explicit guided state: clip folder, model
  readiness/download, optional game applications, and a small test clip.
- Surface actionable failures and retry controls without requiring logs.
- Add cooperative cancellation at segment boundaries and preserve completed
  segment checkpoints.
- Verify startup recovery for queued, interrupted, unavailable, and completed
  clips, including an unexpectedly disconnected source drive.

Exit: the owner can complete setup, start/stop/retry indexing, and recover from
ordinary failures without Terminal.

Status: complete. First-run setup guidance, required/optional model states,
segment-boundary cancellation, retry controls, interrupted-job recovery, and
source-drive disconnect/reconnect handling are implemented and covered.

## Chunk 4 — build a self-contained application

- Bundle an arm64 Python runtime, the engine wheel, and an LGPL-compatible
  FFmpeg/ffprobe pair inside `Clipvault.app`.
- Resolve all runtime paths from the application bundle and keep development
  overrides opt-in.
- Add a repeatable build script, version metadata, icon/assets, and a clean-Mac
  launch smoke test.

Exit: copying `Clipvault.app` to another compatible Apple Silicon Mac launches
the engine without Homebrew, a repository checkout, or Terminal.

Status: implementation complete. The 1.5 GB arm64 app bundle contains Python
3.12, the engine, locked MLX dependencies, and a pinned LGPL-only FFmpeg 9.0.2
build. Signature verification, a random-path relocation test, JSONL handshake,
and a packaged configure/scan/index/search smoke test pass. An icon and a true
clean-Mac launch test remain release-polish checks.

## Chunk 5 — release soak and acceptance

- Run at least 100 varied clips through the packaged application, then repeat
  cached, interrupted, restart, search, and newly-added-clip flows.
- Verify no unbounded memory, SQLite handles, temporary files, duplicate jobs,
  or duplicate taxonomy proposals.
- Exercise the curated retrieval queries and record failures as release issues.
- Confirm source clips are byte-for-byte unchanged.

Exit: all core acceptance gates in `DEVELOPMENT_PLAN.md` pass on the M5 Pro.

Status: five-clip engine soak passed; packaged 100-clip soak remains.

## Chunk 6 — distribute

- Sign hardened runtime components, notarize the application, staple the
  ticket, and validate Gatekeeper from a downloaded archive or disk image.
- Publish a concise install/onboarding guide after the owner-controlled README
  is updated.

Exit: a non-development user can download, open, configure, index, and search.

Status: blocked on Chunks 5 and the remaining clean-Mac release checks.

## Explicitly after the core MVP

- Automatic novelty-tag activation and owner proposal-review UI.
- Voice diarization, named people, and uncertain voice suggestions.
- Hosted/API providers, Windows/Linux shells, export transcoding/cropping, and
  additional containers that require playback proxies.
