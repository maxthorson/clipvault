# ClipVault Implementation Status

Last updated: 2026-09-21

## Current milestone

Milestone 4 — calibrate the governed taxonomy before expanding the MLX baseline.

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
- Completed control ordinal 4 from the remounted LEXAR drive: 118 timeline
  samples, 20 segments, correct game, 261.8 seconds, 8.24 GB peak MLX memory.
  Three malformed segments safely abstained.

## Verification ledger

- Python tests: 38 passed.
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

Keep ordinals 5–10 untouched as unseen validation data. When the LEXAR source
drive is available, create a larger labeled development split and collect saved
evidence for it. Use that split to test a task-specific or fine-tuned classifier;
freeze the complete council configuration before validation. Do not promote the
current council or begin the 100-clip run: the keyword baseline across controls
1–4 remains at 0.95 precision and 0.76 recall, well ahead of every tested council
configuration.

## Remaining release work

- Add cooperative in-flight cancellation and segment-level vision resume.
- Add an optional local novelty-proposal provider and owner review/approval UI;
  keep proposal activation impossible for model output alone.
- Bundle Python and an LGPL-compatible FFmpeg build in the `.app`.
- Run the 100-clip soak, restart, quality, and 36 GB memory gates.
- Complete signing, notarization, and owner workflow testing.

## Blockers

- Full native tests, packaging, signing, and release UI validation require Xcode;
  this host currently has Command Line Tools only. The app target does compile.
- GLiClass emits a Transformers model-type compatibility warning and PyTorch
  warns that Python 3.14 TorchScript support may break. Inference completed, but
  the bundled runtime should pin Python 3.12 and these warnings require soak
  coverage before council promotion.
