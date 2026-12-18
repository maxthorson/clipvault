# Clipvault Apple Silicon MVP Plan

Status: accepted on 2026-09-20.

Clipvault will be a native SwiftUI macOS application backed by a bundled arm64
Python 3.12+ MLX engine. The reference and acceptance machine is an M5 Pro with
48 GB unified memory. The owner selects an MP4 clip folder and game apps;
Clipvault builds a resumable local index, remains active in the menu bar, queues
new stable clips during play, and indexes them after every selected game exits
plus a 60-second cooldown.

## Main goals

- Deliver a dependable, private, local-first clip indexer and search engine.
- Keep the engine independently runnable without a graphical interface. The
  native app and future interfaces are clients of the engine, not owners of its
  indexing, storage, model, or search behavior.
- Design platform boundaries deliberately now so macOS and MLX choices do not
  become assumptions inside the core domain. Apple Silicon remains the MVP and
  acceptance target, while future Windows, Linux, accelerator, and UI adapters
  can be added without rewriting the index or application logic.
- Favor resumable, inspectable workflows and stable contracts over coupling
  features directly to one interface or inference runtime.

## Architecture

- Swift owns onboarding, folder/game selection, menu-bar lifecycle, views, and
  child-process supervision.
- The independently packaged Python engine exclusively owns SQLite, discovery,
  jobs, media extraction, provider orchestration, synthesis, and search. It must
  remain operable and testable with no SwiftUI process present.
- Swift and Python use versioned newline-delimited JSON-RPC on stdin/stdout;
  diagnostics use stderr. This transport is an adapter over engine services,
  not the engine's internal API.
- Add a human-facing `clipvault` CLI over the same engine services for setup,
  status, scanning, indexing, job inspection, search, and model management.
  Commands must support stable machine-readable output as well as concise human
  output; the CLI must not start or depend on the graphical app.
- Platform-specific paths, game-process monitoring, file reveal/open behavior,
  packaging, and acceleration live behind adapters. Application data uses the
  operating system's conventional per-user data location; on macOS this is
  `~/Library/Application Support/Clipvault/`. Existing `ClipVault` directories
  remain readable so the product-name casing change never strands an index or
  downloaded models.
- Source media is immutable. The prototype `data/` index is not migrated.
- Models are downloaded during onboarding. Defaults are Qwen2.5-VL 7B 4-bit,
  Whisper large-v3-turbo, and BGE Small through MLX.
- MLX is the default Apple Silicon provider, not a core-engine dependency.
  Provider interfaces and stored provenance must accommodate future local or
  hosted implementations without changing UI clients or database ownership.
- Core paths, protocol payloads, and persisted records must not rely on macOS
  path separators, Swift types, or case-sensitive filesystem behavior. Add
  platform-contract tests when each adapter is introduced.
- Every interaction must retain a visible, labeled or keyboard-accessible path.
  Hover, drag-and-drop, and macOS-only gestures may enhance a flow but cannot be
  its only path. Navigation, loading, empty, error, and progress states must map
  cleanly to future Windows and Linux shells.
- Vision samples the full clip timeline every 0.5 seconds and analyzes every
  sample in bounded chronological chunks; six-frame spot sampling is not the
  accepted MVP behavior.
- Heavy providers run sequentially and may use batch-scoped subprocesses so
  process exit deterministically releases unified memory.

## Library folders

Folders are owner-defined organizational containers inside Clipvault; they do
not move, rename, duplicate, or modify source video files.

- A clip may belong to zero, one, or multiple folders through a many-to-many
  relationship stored in SQLite.
- Folder create, rename, delete, list, assign, and remove operations are exposed
  through JSON-RPC so all future desktop clients share identical behavior.
- Deleting a folder removes only its memberships. Clips, generated index data,
  and source media remain intact.
- The sidebar shows folders and membership counts. Clip cards expose a visible
  folder action rather than relying solely on drag-and-drop.
- Search remains global by default. Folder-scoped search can be added later
  without changing folder identity or clip-membership records.
- Folder names are owner-authored, trimmed, limited to 80 characters, and unique
  case-insensitively.

## Targeted test scans

The normal workflow scans the configured library, but development and model
validation also require bounded runs that never drain unrelated queued work.

- The Scan control offers both the entire configured library and an explicit
  MP4 file selection. Selecting one file and selecting a set use the same flow.
- Explicit selections are passed to the engine as portable file-path strings;
  discovery returns only the corresponding job IDs and processing runs only
  those IDs, even when other jobs are queued.
- Selecting an already-known clip exercises its resumable job again. Valid
  artifacts may be reused when fingerprints and provider versions still match.
- Targeted scans remain local, never modify source media, and are exposed over
  JSON-RPC so future Windows and Linux clients can provide native file pickers
  without changing engine behavior.

## Clip review and export

- Selecting a clip opens a focused review surface with native in-app playback,
  timed visual moments, and a transcript whose active passage follows playback.
  Moment and transcript rows are explicit seek controls, not hover-only cues.
- Whisper segment timestamps and visual-analysis ranges live in versioned
  artifacts rather than platform UI state. Existing artifacts without timing
  data are refreshed when that clip is explicitly re-indexed.
- The first export option copies the original MP4 through an engine-owned
  JSON-RPC operation after the platform shell chooses a destination. Source
  media remains immutable.
- Roadmap: add explicit export presets for original, 1080p, 720p, and compact
  file size, followed by configurable aspect-ratio crops for 16:9, 9:16, and
  1:1. Presets must report estimated output size, preserve a high-quality audio
  option, run through a portable FFmpeg adapter, and never replace the source.

## Governed dynamic taxonomy

Clipvault will support both assigning existing tags and discovering useful new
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
2. Establish the typed standalone Python package, provider interfaces,
   migrations, durable job state machine, search fusion, and JSON-RPC server.
   Preserve a UI-independent service layer and add the human-facing headless CLI
   before packaging hardens the engine/app boundary.
3. Implement and benchmark MLX providers on the reference Mac. Stop if peak
   memory exceeds 36 GB or quality gates fail.
4. Add the versioned tag registry, top-down decision-provider interface,
   proposal quarantine, deduplication policy, and taxonomy evaluation tests.
5. Build the SwiftUI app, menu-bar lifecycle, and portable folder contract
   against a fake then real worker.
6. Add stable-file watching and selected-game exit gating.
7. Bundle Python and LGPL-compatible ffmpeg, harden downloads and diagnostics,
   then run the release soak test.

## Planned post-MVP: people and voices

Add a local voice-identity subsystem after the core indexing MVP is stable.
People are durable entities with confidence and review state; they are not tags
and must not be created through the dynamic taxonomy pipeline.

1. Run speaker diarization over extracted audio and attach anonymous speaker
   segments to timestamped transcript spans.
2. Generate local speaker embeddings from sufficiently long, clean speech and
   cluster likely matches across clips. Preserve unknown speakers when evidence
   is weak, speech overlaps, or game dialogue cannot be distinguished reliably.
3. Let the owner play representative samples, name an anonymous voice, and
   merge or split mistaken clusters. Explicit owner labels are `confirmed`.
4. Compare new speaker segments with confirmed profiles and retain ranked
   suggestions such as “Max?” or “Max / Cayden,” including confidence and the
   alternative candidates. A model suggestion remains `suggested` until the
   owner confirms it; the system must never infer or display a legal identity.
5. Use confirmations and rejections as local positive and negative evidence
   for subsequent matching without silently rewriting earlier confirmed labels.
6. Add person filters and natural-language retrieval over transcript spans.
   Search defaults to confirmed matches and offers an explicit option to include
   suggested matches, which must remain visibly uncertain in results.
7. Add privacy controls to delete a voice profile and its embeddings without
   deleting source clips, transcripts, or unrelated index data.

Before implementation, benchmark candidate diarization and speaker-embedding
models on the M5 Pro reference machine. Define labeled accuracy, false-match,
minimum-speech-duration, indexing-time, and memory gates before choosing models.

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
- Peak Clipvault memory remains at or below 36 GB.
- A 100-clip run has no unbounded memory, database, or temporary-file growth.
- Clips captured during play remain queued and process once after game exit.
- The owner completes setup, indexing, search, restart, and quit without Terminal.
- Creating, assigning, removing, renaming, and deleting folders never modifies
  a source clip, and all operations work over JSON-RPC without SwiftUI.
- A one-clip or multi-clip targeted scan processes exactly the selected job IDs
  and leaves unrelated queued jobs unchanged.
- Clip review plays source media in-app, seeks from timed moments/transcript
  passages, and exports an original MP4 without modifying the source file.

## Continuity protocol

Implementation proceeds in small verified checkpoints. `docs/IMPLEMENTATION_STATUS.md`
records completed work, checks, blockers, and the exact next action. Stable
product and architectural decisions live in this plan or a dedicated tracked
decision record. Local agent instructions are not project documentation and are
not committed. Commits are local unless the owner explicitly requests a push.
