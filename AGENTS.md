# ClipVault Project Context

This file is the source of truth for agents and contributors working in this
repository. Read it before planning or changing the project. Keep it current
when a change alters product behavior, architecture, data contracts, setup,
constraints, or an accepted product decision. Do not treat possible ideas in
the "Known gaps" section as committed roadmap items.

Last code review: 2026-09-21, against `main` at `3a829c4` plus the calibration
work documented in `docs/COUNCIL_CALIBRATION.md`.

The accepted MVP direction is documented in `docs/DEVELOPMENT_PLAN.md`. The
existing code is a prototype baseline; where it conflicts with the accepted
MVP direction below, the development plan takes precedence for new work.

## Accepted MVP direction

- Target platform: Apple Silicon macOS, with an M5 Pro and 48 GB unified memory
  as the reference development and acceptance machine.
- Product shell: native SwiftUI application that remains available in the menu
  bar after its window closes.
- Engine: bundled arm64 Python 3.12+ worker. Swift and Python communicate over a
  versioned newline-delimited JSON-RPC protocol; Python alone owns SQLite.
- Default inference: local MLX-based vision, transcription, and embedding
  providers. Ollama is not part of the target MVP runtime.
- Model acquisition: weights are downloaded only through an explicit manager
  into Application Support. Provider construction is local-only and cannot
  initiate network access; the manager owns disk preflight, progress, resumable
  retries, and offline-state reporting.
- Primary workflow: choose a clips folder, build a complete resumable index,
  browse/search it, then detect new stable clips and process the queued batch
  after the configured game process exits.
- Visual coverage: sample the complete clip timeline every 0.5 seconds and pass
  all samples through the vision provider in bounded chronological chunks. Do
  not revert the target pipeline to six representative frames.
- Quality approach: build from a representative test corpus, explicit quality
  and performance gates, schema migrations, deterministic job states, and
  automated tests before expanding feature scope.
- Extensibility: model/provider interfaces must allow future local models and
  API-key-backed cloud providers, but cloud integrations are outside MVP scope.
- Privacy: source media and indexed content remain local in the MVP.
- Taxonomy: tags are versioned and hierarchical. A constrained decision provider
  assigns existing tags top-down; low-confidence evidence may create quarantined
  LLM proposals, but generative output never activates a tag directly.
- Taxonomy implementation: `controlled-visual-v1` remains the active keyword
  baseline. The application runs `controlled-visual-council-v2` in shadow mode:
  BGE retrieves at most 32 candidates per family, Laya-MLX is the primary typed
  classifier, and GLiClass is the challenger. A shadow tag is assigned only when
  both classifiers agree above the tag threshold and the weighted confidence
  passes; BGE supplies supporting evidence but is not a third vote. Accepted
  votes and disagreements are stored for audit, but shadow results do not alter
  searchable clip tags or fail an otherwise healthy indexing job. The default
  novelty provider is disabled; any future proposal is normalized, deduplicated,
  capped, and forced into `proposed` state.
- Council calibration: controls 1–4 show that neither the general nor specialized
  Laya checkpoint is ready for promotion. Keep the general `aac6fef/laya-mlx`
  checkpoint configured, retain raw scores for audit, and do not tune against or
  process reserved validation ordinals 5–10 until a new configuration is frozen.
- MVP scope: owner Mac only, macOS 15+, MP4 inputs, English transcription,
  selected-game application monitoring, and a fresh MLX index.

## Product summary

ClipVault is a local-first desktop application that turns a folder of gaming
video clips into a browsable and searchable library. It analyzes sampled video
frames, transcribes every audio stream, derives structured metadata and tags,
and stores semantic embeddings. The user can then browse by game or search by
keywords and natural-language descriptions.

The intended MVP privacy and deployment model is local processing:

- Source clips remain in the user's chosen folder.
- Analysis data, thumbnails, settings, and embeddings live in local SQLite and
  generated files under `data/`.
- Vision, speech, and embedding inference run locally through MLX providers.
- Clearing the index must never delete source video files.

## Current user experience

Run the app with `python main.py`. On first launch, onboarding checks the local
environment and asks for a clips directory. The main desktop UI has:

- Browse: paginated clip cards (48 per page), thumbnails, game badges,
  timestamps, metadata, tags, and game filter pills.
- Search: FTS5 keyword search for short queries, plus semantic similarity for
  queries of three or more words.
- Settings: clips directory, Whisper model, and Ollama vision model.
- Indexing progress: phase, per-clip progress, log output, and cancellation.
- Debug mode: run one chosen MP4 through the full pipeline, inspect verbose
  output, and optionally add it to the library.
- System status: Ollama, ffmpeg, and CUDA GPU availability.
- Clip actions: a click reveals the file in its folder; a double click opens
  the video with the operating system's default application.
- Clear and re-index: deletes only generated index data and thumbnails.

## Core indexing pipeline

The entry point is `indexer.run_indexing`, which runs in a background thread
and reports to the UI through callbacks.

1. Preflight verifies ffmpeg and a local vision model. The current prototype
   uses Ollama; the target MVP provider uses MLX.
2. Discovery recursively finds `.mp4` files while skipping known thumbnail and
   recycle folders. A fast fingerprint (file size plus the first and last 64
   KiB, MD5) prevents reprocessing completed files.
3. Vision pass extracts six frames at 10%, 22%, 38%, 55%, 72%, and 90% of the
   clip. The current prototype sends each frame to LLaVA through Ollama. A
   thumbnail is also created.
4. Vision results are sanitized to remove unsupported guesses and stored with
   `index_status='vision_done'`. This checkpoint lets an interrupted run resume.
5. The vision model is explicitly unloaded before audio work to avoid unified
   memory contention with Whisper.
6. Audio pass detects and extracts every audio stream (important for game,
   microphone, and voice-chat tracks), transcribes each with Whisper, removes
   exact duplicate transcripts, and joins them with ` | `.
7. Synthesis combines filename metadata, frame evidence, visible text, and the
   transcript into tags, a searchable summary, characters, locations, actions,
   and notable events.
8. Embedding pass produces a normalized 384-dimensional
   `all-MiniLM-L6-v2` vector on CPU.
9. Completion updates the SQLite row, marks it `complete`, and refreshes the
   FTS5 record.

Important invariants:

- Run the vision model and Whisper sequentially, not concurrently, unless the
  memory model is deliberately redesigned and tested.
- Treat a recognized filename game as authoritative. Vision may choose a game
  only when filename parsing returns `Unknown`, using agreement across frames.
- Do not promote inferred gameplay events to confirmed tags without visible
  supporting text. `game_knowledge.py` contains explicit sanitization rules.
- Persist the vision checkpoint before starting transcription so long indexing
  jobs remain resumable.
- Keep UI mutations on the Tk main thread via `self.after(...)`.

## Search behavior

- `search.keyword_search` queries the SQLite FTS5 index, first as an exact
  phrase and then as an OR query over terms.
- Queries with fewer than three words use keyword search only.
- Queries with three or more words also receive semantic search.
- Semantic search embeds the query and compares it with all stored vectors by
  cosine similarity. The current inclusion threshold is `0.25`.
- Combined results place FTS hits first, append new semantic hits, deduplicate
  by clip ID, and enforce the requested limit.

When changing ranking, thresholds, tokenization, or summary generation, treat
the search index and stored embeddings as derived data and plan for re-indexing
or migration.

## Data model and generated state

`database.py` owns all persistence. Runtime state is generated beneath `data/`
and is ignored by Git:

- `data/clips.db`: SQLite database in WAL mode.
- `data/thumbnails/`: generated JPEG thumbnails named by file hash.
- `data/temp/`: extracted frames and WAV files used during analysis.

The `clips` table contains identity and source path, parsed date/time, game,
duration, transcript, raw frame analyses, synthesized metadata, thumbnail path,
JSON-serialized embedding, status, and indexing timestamp. Searchable text is
mirrored into `clips_fts`. The `settings` table is a string key/value store.

Index states currently used are:

- `pending`: schema default; no production insertion path currently creates
  rows in this state.
- `vision_done`: frame analysis is saved and audio work can resume.
- `complete`: transcript/embedding finalization ran and the clip is available
  to Browse and Search.

The database is local generated state, not a checked-in fixture. Schema changes
must preserve existing user libraries or provide an explicit migration path.

## Game knowledge and evidence policy

`game_knowledge.py` has two separate responsibilities:

- Filename parsing: 623 aliases covering 465 canonical game names, plus date
  and time extraction. The preferred filename form is
  `GAMENAME__YYYY-MM-DD__HH-MM-SS.mp4`.
- Analysis guidance and cleanup: specialized prompt context currently exists
  for Valorant, Marvel Rivals, Minecraft, and Unknown, while all other games use
  the generic evidence-only prompt behavior.

The vision prompt deliberately asks for literal, visible evidence and exact JSON
fields. Post-processing rejects generic tags, uncertainty language, unsupported
event claims, and several known LLaVA hallucination patterns. Preserve this
precision-first policy when expanding game knowledge.

## Module map

- `main.py`: CustomTkinter application, onboarding, browse/search/settings
  views, cards, progress/debug windows, and background-thread orchestration.
- `indexer.py`: ffmpeg/ffprobe helpers, scanning, resumable vision/audio/embed
  pipeline, multi-track audio handling, and one-clip debug pipeline.
- `ai_analyzer.py`: dependency checks, Ollama/LLaVA requests and parsing,
  Whisper lifecycle/transcription, sentence-transformer lifecycle/embeddings,
  and explicit model unloading.
- `game_knowledge.py`: filename-to-game catalog, prompt construction, evidence
  sanitization, and final metadata/summary synthesis.
- `database.py`: directories, SQLite schema, settings, hashes, checkpoints,
  FTS5 synchronization, queries, stats, and index clearing.
- `search.py`: keyword, semantic, and combined retrieval policies.
- `src/clipvault/model_downloads.py`: pinned MVP model catalog, local readiness
  checks, disk-space planning, explicit Hugging Face downloads, retries, and
  progress events.
- `src/clipvault/taxonomy.py`: versioned controlled tag definitions, local
  top-down decision providers, council agreement policy, game-context priors,
  conflict resolution, and governed novelty-proposal validation.
- `src/clipvault/decision_providers.py`: local Laya-MLX and GLiClass adapters,
  grounded evidence serialization, and BGE candidate retrieval.
- `requirements.txt`: Python runtime packages.
- `README.md`: short public introduction and setup notes; it is not a complete
  architecture or planning reference.

## Runtime requirements and commands

The current prototype requires:

- Python (the repository does not currently pin a supported version)
- ffmpeg and ffprobe on `PATH`
- Ollama running at `http://localhost:11434` with a vision model such as `llava`
- Local model downloads for Whisper and `all-MiniLM-L6-v2` on first use

The target MVP instead requires native arm64 Python, MLX/MLX model packages,
the optional `decisions` dependency group (Laya-MLX, GLiClass, Transformers,
and PyTorch/MPS), ffmpeg/ffprobe, and locally cached weights. Model downloads
are an explicit user action and are stored under the ClipVault Application
Support directory; normal provider initialization is network-free. The model
manager includes Laya-MLX and GLiClass alongside vision, transcription, and
embedding models.

Python packages are listed in `requirements.txt`:

- customtkinter, Pillow, openai-whisper, requests,
  sentence-transformers, and numpy
- torch is installed transitively but is also queried directly for CUDA status

Common commands:

```bash
python -m pip install -r requirements.txt
ollama pull llava
python main.py
python -m py_compile main.py indexer.py ai_analyzer.py database.py search.py game_knowledge.py
```

There is currently no automated test suite, formatter/linter configuration,
package metadata, installer, or CI workflow. Do not claim a behavior is tested
unless you add or run a relevant check.

## Engineering conventions

- Keep the app local-first and avoid external APIs or telemetry unless the user
  explicitly approves a product-direction change.
- Preserve source videos. Generated state may be rebuilt; user media may not.
- Keep SQL inside `database.py`, search policy inside `search.py`, AI/model
  lifecycle inside `ai_analyzer.py`, media pipeline logic inside `indexer.py`,
  game rules inside `game_knowledge.py`, and UI orchestration inside `main.py`.
- Maintain compatibility with resumable two-pass indexing and existing rows.
- Use parameterized SQL for values. If dynamic SQL is unavoidable, constrain
  it to trusted program-generated fragments.
- Clean up extracted temporary media on successful, failed, and cancelled work.
- Avoid blocking the Tk event loop; expensive I/O and model calls belong in a
  worker thread.
- Update this file in the same change when an accepted decision invalidates it.

## Known gaps and risks (not a committed roadmap)

These are observations from the current code and should inform future planning:

- No tests cover filename parsing, hallucination filtering, summary synthesis,
  database transitions, search ranking, or cancellation/resume behavior.
- Setup documentation is incomplete, Python/platform compatibility is not
  pinned, and dependency/model downloads are large.
- Indexing recognizes only MP4 files.
- The default Whisper path uses `fp16=True`, which may behave poorly on CPU-only
  machines despite the UI allowing them to proceed.
- A failed or cancelled frame/audio extraction can leave temporary files, and
  the broad exception handler exposes limited recovery detail.
- Source files that move, change path, or are deleted have no reconciliation
  workflow; the fast fingerprint is not a full-content hash.
- There is no per-clip delete/retry/edit-metadata workflow and no database
  migration/version mechanism.
- Semantic search loads every embedding from SQLite and scores it in memory.
- FTS results always precede semantic-only results; there is no unified score,
  explanation, or ranking evaluation set.
- Most game aliases do not have specialized vision context. Alias matching is
  substring/order based and can produce collisions.
- The UI and subprocess launch behavior are desktop/platform dependent and have
  not been documented as a supported-platform matrix.

## Planning record

Future plans must distinguish four things:

1. Current behavior: verified in code and documented above.
2. Accepted decisions: explicitly approved by the project owner. Add them below
   with a date, rationale, and impact before implementation begins.
3. Proposed work: ideas under discussion. Keep proposals in issues or a dated
   planning document and do not rewrite current behavior as if they exist.
4. Derived tasks: implementation steps tied to one accepted decision, including
   migration, tests, documentation, and re-indexing implications.

Accepted decisions (2026-09-20): Apple Silicon/MLX MVP on the M5 Pro reference
machine; native SwiftUI shell with bundled Python engine; local-first initial
and incremental indexing; defer queued new clips until selected game apps end;
fresh index; MP4 and English only; preserve provider seams for future
API-key-backed services without implementing those services in the MVP;
versioned hierarchical tags with constrained top-down classification and
quarantined LLM novelty proposals; optional hosted Jev integration after MVP,
with no dependency on Jev for local indexing. See
`docs/DEVELOPMENT_PLAN.md` for scope, gates, and execution order.

Accepted decision (2026-09-21): implement the local decision layer as a
precision-first council. Laya-MLX and GLiClass must independently support a tag;
BGE narrows and supports the candidate set but does not receive an equal vote.
Disagreement or low confidence abstains and remains eligible for the governed
review/novelty path. Keep the keyword provider active and the council in shadow
mode until control-corpus calibration meets the agreed recall and precision gate.

When proposing a plan, state the user problem, success criteria, affected
modules/data, compatibility or migration impact, verification approach, and
which known gap it addresses. If code and this file disagree, verify the code,
surface the discrepancy, and update this file as part of the approved change.
