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
- Added an explicit model download manager with local-only readiness checks,
  disk preflight, progress events, resumable retries, and offline handling.
- Made MLX provider construction download-free with actionable missing-model
  errors, and exposed model status/download controls in SwiftUI Settings.
- Installed all three pinned model snapshots in the ClipVault Application
  Support cache and verified that each resolves in local-only mode.
- Replaced six-frame spot sampling with 0.5-second full-timeline extraction and
  bounded six-frame vision chunks, preserving all chronological segment evidence.
- Added upstream-aware artifact checkpoints, Transformers 5 embedding
  compatibility, throttled download events, and per-segment indexing progress.
- Completed real-MLX full-timeline baselines for control ordinals 1–3. Peak MLX
  memory remained below 9.2 GB and each game label was correct.

## Verification ledger

- Python tests: 22 passed.
- Python bytecode compilation: passed.
- JSONL protocol smoke test: passed.
- Native Swift application target: builds successfully with Swift 6.4.
- MLX Metal initialization and API introspection: passed outside the sandbox.
- `git diff --check`: passed.
- Built a 614-clip source manifest and a 100-clip control corpus with complete
  0.5-second visual timelines, governed labels, and 25 retrieval queries.
- Recorded the governed dynamic-taxonomy design and future Jev provider seam.
- Three-clip controlled-tag score: 100% game accuracy, 1.0 controlled precision,
  0.20 controlled recall, and 86 ungoverned tags. ASR remains draft.

## Next action

Implement the first controlled taxonomy/decision-provider pass over the saved
evidence for control ordinals 1–3, score it, then resume the calibration at
ordinal 4. Benchmark job 4 is intentionally back in `queued` state; source media
was not modified. Do not start the 100-clip run until the tag configuration is
frozen from this calibration.

## Remaining release work

- Add cooperative in-flight cancellation and segment-level vision resume.
- Implement the versioned tag registry, decision-provider interface, proposal
  quarantine/deduplication, and taxonomy evaluation harness.
- Bundle Python and an LGPL-compatible FFmpeg build in the `.app`.
- Run the 100-clip soak, restart, quality, and 36 GB memory gates.
- Complete signing, notarization, and owner workflow testing.

## Blockers

- Full native tests, packaging, signing, and release UI validation require Xcode;
  this host currently has Command Line Tools only. The app target does compile.
- Raw vision tags fail the taxonomy quality gate (0.20 recall and 86 ungoverned
  tags across three clips), so the governed decision layer is required before
  expanding the baseline.
