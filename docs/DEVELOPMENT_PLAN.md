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
- Vision samples the full clip timeline every 0.5 seconds and analyzes every
  sample in bounded chronological chunks; six-frame spot sampling is not the
  accepted MVP behavior.
- Heavy providers run sequentially and may use batch-scoped subprocesses so
  process exit deterministically releases unified memory.

## Governed dynamic taxonomy

ClipVault will support both assigning existing tags and discovering useful new
ones without allowing every clip detail to become a permanent tag.

1. Vision, transcript, filename, and media metadata produce a compact evidence
   record. Jev does not consume raw video or audio directly.
2. A decision provider walks the active taxonomy from broad parent categories
   toward narrower children. At each level it returns typed choices,
   probabilities, and an explicit `none-of-these` outcome.
3. A tag is assigned only when its confidence and winning margin meet calibrated
   thresholds. Otherwise the evidence is sent to the novelty path rather than
   forced into the closest existing tag.
4. The novelty path asks a generative model for a bounded proposal: normalized
   name, parent, definition, aliases, supporting evidence, and exclusions. The
   model may propose a tag but cannot activate one directly.
5. Proposals are deduplicated against names, aliases, definitions, and embedding
   similarity. They begin in `proposed` state and become active only after the
   configured evidence rule is met (initially recurrence across multiple clips
   or explicit owner approval).
6. Maximum hierarchy depth, per-batch proposal limits, minimum support,
   cooldowns, merge/deprecate operations, and an audit log prevent recursive tag
   growth. Generic, near-duplicate, one-off, uncertain, and proper-name tags are
   rejected unless explicitly allowed by policy.
7. Every assignment stores taxonomy version, provider, confidence, evidence,
   and whether it was automatic or approved. Activating, merging, or deprecating
   a tag queues affected clips for deterministic reclassification.

The accepted local decision implementation is a three-member council with
unequal roles. BGE retrieves a bounded candidate set, Laya-MLX makes the primary
typed decisions, and GLiClass independently challenges them. Existing tags are
assigned only on classifier agreement above per-tag thresholds; BGE contributes
support to the weighted confidence but cannot create a two-of-three majority.
Member votes are retained in the taxonomy artifact for auditing. Disagreement
is an abstention and may enter the governed novelty/review path. The council runs
in shadow mode while it is calibrated; `controlled-visual-v1` remains active so
low initial council recall cannot degrade searchable tags.

The taxonomy and decision-provider interfaces are part of the local MVP design.
The default MVP implementation remains local through the council above.
TypeSafe's hosted Jev integration is an optional API-backed provider after MVP
cloud credentials are supported; it must not be required to index or search
clips locally.

## Milestones

1. Characterize pure prototype behavior with tests and a corpus manifest.
2. Establish the typed Python package, provider interfaces, migrations, durable
   job state machine, search fusion, and JSON-RPC server.
3. Implement and benchmark MLX providers on the reference Mac. Stop if peak
   memory exceeds 36 GB or quality gates fail.
4. Add the versioned tag registry, top-down decision-provider interface,
   proposal quarantine, deduplication policy, and taxonomy evaluation tests.
5. Build the SwiftUI app and menu-bar lifecycle against a fake then real worker.
6. Add stable-file watching and selected-game exit gating.
7. Bundle Python and LGPL-compatible ffmpeg, harden downloads and diagnostics,
   then run the release soak test.

## Acceptance gates

- Every healthy corpus clip completes or exposes an actionable error.
- Source media is never modified, moved, renamed, or deleted.
- Cancellation/restart creates no duplicate jobs or clips.
- At least 90% of curated queries return a relevant clip in the top five.
- Confirmed-event false positives remain below 2% on labeled negatives.
- At least 90% of labeled spoken phrases are searchable.
- Existing-tag assignment reaches agreed precision/recall on the control set;
  novelty evaluation creates no active tags without satisfying governance.
- Re-indexing the same corpus and taxonomy creates no duplicate proposals, and
  taxonomy growth stays within the configured per-batch limit.
- Peak ClipVault memory remains at or below 36 GB.
- A 100-clip run has no unbounded memory, database, or temporary-file growth.
- Clips captured during play remain queued and process once after game exit.
- The owner completes setup, indexing, search, restart, and quit without Terminal.

## Continuity protocol

Implementation proceeds in small verified checkpoints. `docs/IMPLEMENTATION_STATUS.md`
records completed work, checks, blockers, and the exact next action. Stable
architectural decisions also update `AGENTS.md`. Commits are local unless the
owner explicitly requests a push.
