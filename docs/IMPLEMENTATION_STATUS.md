# Clipvault Implementation Status

## Context build · December 18, 2026

The current [handoff](HANDOFF.md) covers game identification, searchable personal
events, adaptive metadata, multiple audio tracks, content titles and the CLI.
See [game context](GAME_CONTEXT.md) for reference data and [the walkthrough](PRESENTATION.md)
for the owner build. Earlier benchmark scores below belong to their dated builds.

## Presentation build · December 14, 2026

The packaged run saved after the September notes completed 100/100 jobs.
All 100 have FTS records, timed transcripts, visual moments and vectors.
The stored game accuracy was 92%. Tag precision was 75.6% and recall 75%.
The old BGE path truncated 45 of these summaries to 16 tokens. The replacement
uses 480-token windows, first-token pooling and a normalized weighted mean.
To update an older index, select the source clips for another scan so the
engine can reuse upstream checkpoints and rebuild the vector. No schema change.

On a copy of that index, the same local BGE weights with CPU inference and
new ranking returned 23/25 curated targets in the top five, 15/25 first.
This is a development benchmark used during tuning. Queries 003 and 005 missed.
It does not establish accuracy on unseen videos or spoken-phrase recall.
The packaged MLX run was tested separately on short owner-provided clips.
70 Python tests and six Swift tests passed. See [the walkthrough](PRESENTATION.md).

The presentation profile uses an adjacent, isolated database, references the
owner's existing model cache and disables Hugging Face network access.
The local ad-hoc signature is for the owner's Mac. Clean-Mac distribution,
notarization and broader acceptance gates are still open.

## Historical checkpoint · September 22, 2026

## Current milestone

Milestone 7 — finish the owner workflow, bundle the runtime, and pass the
packaged release soak. `MVP_FINISH_PLAN.md` is the ordered source of truth.

## Completed

- Preserved the original Windows/Ollama prototype for reference.
- Built the Python package, SQLite migration, durable jobs, media layer,
  providers, synthesis, hybrid search, and JSONL protocol.
- Built the SwiftUI shell and menu-bar lifecycle.
- Added the first native UI design pass: a quiet utilitarian library/search
  shell, reusable visual tokens, responsive clip cards, clear empty states,
  and a persisted user-selectable accent color without remote UI assets.
- Refined the native shell with a compact idle/indexing footer, removed redundant
  page eyebrows, standardized the user-facing `Clipvault` name, and added
  accessible sidebar folder creation plus clip assignment controls.
- Added schema v3 for owner-defined folders and many-to-many clip membership,
  including create/rename/delete/assign/remove JSON-RPC operations, folder clip
  counts, library statistics, and legacy Application Support path compatibility.
- Added bounded targeted scans for one or multiple selected MP4s. The JSON-RPC
  engine processes exactly the selected job IDs and leaves other queued clips
  untouched; the native UI exposes both scan modes through one compact control.
- Added the native clip-review surface with AVKit playback, seekable timed
  moments, synchronized transcript highlighting, Finder reveal, and original
  MP4 export. Transcript and visual timing stay in engine-owned artifacts.
- Added stable-file discovery, game gating, and the post-exit coordinator.
- Installed FFmpeg 9.0.2 and the locked Python/MLX environment.
- Validated provider APIs against the installed MLX packages.
- Added an explicit model download manager with local-only readiness checks,
  disk preflight, progress events, resumable retries, and offline handling.
- Made MLX provider construction download-free with actionable missing-model
  errors, and exposed model status/download controls in SwiftUI Settings.
- Installed all three pinned model snapshots in the Clipvault Application
  Support cache and verified that each resolves in local-only mode.
- Replaced six-frame spot sampling with 0.5-second full-timeline extraction and
  bounded six-frame vision chunks, preserving all chronological segment evidence.
- Added upstream-aware artifact checkpoints, Transformers 5 embedding
  compatibility, throttled download events, and per-segment indexing progress.
- Completed real-MLX full-timeline baselines for control ordinals 1–3. Peak MLX
  memory remained below 9.2 GB and each game label was correct.
- Added schema v2 with versioned tag assignments, proposal/support tables, and
  a non-destructive migration from schema v1.
- Implemented `controlled-visual-v1`, the local top-down decision-provider seam,
  mutually exclusive family resolution, and proposal quarantine/deduplication.
- Reclassified controls 1–3 from saved evidence without rerunning MLX: controlled
  precision 1.0, recall 0.85, and zero uncontrolled active tags.
- Implemented the shadow decision council: BGE candidate retrieval,
  Laya-MLX primary decisions, GLiClass challenge decisions, weighted agreement,
  per-member vote/disagreement audit data, local-only model-manager entries, and
  non-blocking shadow execution that cannot alter active searchable tags.
- Installed the locked Laya-MLX and GLiClass packages and downloaded both model
  snapshots through the explicit manager; all five local models resolve offline.
- Ran the real council read-only over controls 1–4. It accepted two correct tags
  and no false positives (precision 1.0, recall 0.08), proving the integration
  but confirming that strict agreement is not ready to replace the active
  keyword baseline.
- Added a reproducible raw-score calibration harness, bounded head/tail evidence,
  typed Laya choices for exclusive families, and complete per-family candidate
  coverage. Compared the general and specialized Laya checkpoints; neither
  approached the active baseline, so the general checkpoint remains configured
  and no experimental threshold was promoted. See `COUNCIL_CALIBRATION.md`.
- Added a bounded vision JSON recovery retry and precision-first segment
  abstention so isolated malformed model responses do not fail a full clip.
- Completed control ordinal 4 from the remounted source drive: 118 timeline
  samples, 20 segments, correct game, 261.8 seconds, 8.24 GB peak MLX memory.
  Three malformed segments safely abstained.
- Optimized the full local pipeline: 512-pixel full-timeline frames, compact
  bounded vision output, immediate segment checkpoints, upstream-aware stage
  caches, and lazy MLX/council model loading. Eight development clips ran 21.8%
  faster than 640 pixels while improving aggregate controlled-tag results.
- Passed a five-clip cold end-to-end soak with flat post-clip MLX memory, then a
  cached run averaging 0.025 seconds per clip with zero MLX allocation.
- Closed SQLite connections deterministically and added memory/stage telemetry.
- Added MP4, MOV, and M4V ingestion plus original-container export.
- Added the standalone `clipvault` CLI for configuration, scan/index, status,
  jobs, search, and model management over the same engine as SwiftUI.
- Built and inspected the wheel; it contains both console scripts and the
  versioned game-profile data.
- Added guided first-run setup, required-versus-optional model readiness,
  cooperative segment-boundary cancellation, retry controls, interrupted-job
  recovery, and source-drive disconnect/reconnect handling.
- Added repeatable arm64 release tooling with a hash-pinned LGPL-only FFmpeg
  9.0.2 build, a hash-locked Python 3.12/MLX environment, bundle-relative
  runtime discovery, and relocatable `clipvault`/`clipvault-engine` wrappers.
- Built and ad-hoc signed a self-contained 1.5 GB `Clipvault.app`. It passed
  strict signature verification, build-path and Homebrew-link audits, a
  random-path relocation test, JSONL handshake, and a packaged end-to-end
  configure/scan/index/search smoke test over a generated MP4.
- Made the experimental decision council cleanly opt-in at runtime: packaged
  core indexing no longer attempts optional shadow classifiers unless both
  their packages and local model snapshots are present.

## Verification ledger

- Python tests: 66 passed.
- Python bytecode compilation: passed.
- JSONL protocol smoke test: passed.
- Native Swift application target: builds successfully with the matching Xcode
  beta Swift 6.4 toolchain; 5 tests passed.
- MLX Metal initialization and API introspection: passed outside the sandbox.
- `git diff --check`: passed.
- Built a 614-clip source manifest and a 100-clip control corpus with complete
  0.5-second visual timelines, governed labels, and 25 retrieval queries.
- Recorded the governed dynamic-taxonomy design and future Jev provider seam.
- Three-clip controlled-tag score: 100% game accuracy, 1.0 controlled precision,
  0.20 controlled recall, and 86 ungoverned tags. ASR remains draft.

## Next action

Run Chunk 5 of `MVP_FINISH_PLAN.md`: install/resolve the required model snapshots
for the packaged runtime, then execute the varied 100-clip packaged soak plus
restart, cancellation/resume, newly-added-clip, retrieval, memory, and source
integrity gates.

## Remaining release work

- Add an optional local novelty-proposal provider and owner review/approval UI;
  keep proposal activation impossible for model output alone.
- Run the 100-clip soak, restart, quality, and 36 GB memory gates.
- Add final icon/assets, complete a clean-Mac owner workflow test, and replace
  the current ad-hoc signature with Developer ID signing and notarization.

## Blockers

- Developer ID signing, notarization, clean-Mac validation, and the packaged
  100-clip soak remain incomplete. The app itself no longer depends on a
  repository checkout, Homebrew, or a caller-provided Python runtime.
- GLiClass emits a Transformers model-type compatibility warning and PyTorch
  warns that Python 3.14 TorchScript support may break. Inference completed, but
  the bundled runtime should pin Python 3.12 and these warnings require soak
  coverage before council promotion.
