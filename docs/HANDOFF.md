# Clipvault engineering handoff

Checkpoint on December 18, 2026, updated since. [Where work stands](CLOUD_SESSION.md)
lists the open jobs. Start with the current branch, `git status -sb`
and `git log -5 --oneline`. This guide and the linked files should be enough
to resume without the original chat. The repository contains the source,
reference features and tests. Each installation supplies its own clips, models
and index.

## The product test

A player should be able to find an old moment without remembering a filename.
For example, `my kills Mid Vent` should lead to the relevant point in a clip.
A search for `Forza 1080p` should work even when there is no map. Quoted
speech such as `chat:"nice try"` should be traceable to its audio channel.
A clip card needs a meaningful title and the details view should show useful
facts without filling unknown fields with guesses.

The owner prioritizes accurate retrieval, the distinction between their action
and someone else's, and reliable local indexing over longer generated prose.
Keep the product free and local, with no telemetry or cloud clip processing.
The owner directs the visual design. The reference machine is an Apple Silicon
Mac with 48 GB unified memory. The active target is macOS 15+. The headless
boundary supports future ports. A Windows version in Rust is in
progress on the `windows-rust` branch.

## Start from a clean clone

Follow [developer setup](../README.md#developer-setup) from the project root.
Use Xcode with Swift 6, FFmpeg and ffprobe, Tesseract with English data, and
uv with Python 3.12. If necessary set `DEVELOPER_DIR` to the installed Xcode
developer directory. The packaging scripts default to Xcode-beta. For stable
Xcode use `export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`.

The following smoke test uses a disposable library, synthetic video, three
distinct tones and fake inference. It requires no clips or model weights.
Run it after dependency setup.

```sh
(
  set -eu
  scratch=$(mktemp -d)
  export CLIPVAULT_DATA_DIR="$scratch/library" CLIPVAULT_FAKE_PROVIDERS=1
  mkdir "$scratch/clips"
  ffmpeg -loglevel error -f lavfi -i testsrc2=size=320x180:rate=10 \
    -f lavfi -i sine=frequency=300 -f lavfi -i sine=frequency=400 \
    -f lavfi -i sine=frequency=500 -t 4 -map 0:v -map 1:a -map 2:a -map 3:a \
    -metadata:s:a:0 handler_name=Game -metadata:s:a:1 handler_name=Chat \
    -metadata:s:a:2 handler_name=Mic -c:v mpeg4 -c:a aac \
    "$scratch/clips/Forza Horizon 5 2026-10-22 21-07-00.mp4"
  .venv/bin/python -m clipvault.cli --json index --folder "$scratch/clips"
  .venv/bin/python -m clipvault.cli --json search Forza
)
```

Expect one completed job, a searchable filename-derived game and time, and
Game, Chat and Mic tracks. This checks media handling and retrieval. It cannot
measure visual identification, real speech or event accuracy.

For production inference, leave fake mode off. Use Settings or
`.venv/bin/clipvault models status` to inspect readiness, then explicitly
download wanted models. Keep the same data directory for download and use.
The packaged runtime uses `requirements-macos.lock`. For the optional taxonomy
council in development, add `--extra decisions` to the full uv sync command
and install its two model sets. Repeating uv sync without the other extras
can remove them. The packaged configuration omits those optional dependencies.

## Follow one clip through the code

| Area | Entry points and behavior |
| --- | --- |
| Native client | `AppModel.swift` launches and monitors the worker via `BackendClient.swift`. `Models.swift` decodes responses. `ClipVaultApp.swift`, `DesignSystem.swift` and `ClipDetailView.swift` implement library, controls, player and details. |
| Headless entry | `clipvault` runs `cli.py` for status, configure, scan, index, jobs, search and models. `clipvault-engine` or `python -m clipvault` starts `server.py` on JSONL protocol v1. Reserve worker stdout for protocol messages. |
| Intake | `discovery.py`, `monitoring.py` and `storage.py` handle file stability, fingerprints, jobs, recovery and source availability. Selected games block background processing through a 60-second post-exit cooldown. |
| Evidence | `pipeline.py` coordinates versioned, resumable stages. `media.py` and `recording.py` probe streams, read recorder metadata and extract samples. Inspect the full timeline at 0.5-second intervals. Preserve segment checkpoints and cancellation. |
| Models | `providers/mlx.py` runs Qwen3.5 9B 4-bit, Whisper large-v3-turbo and BGE Small locally. `model_downloads.py` handles readiness. `taxonomy.py` and `decision_providers.py` handle controlled tags and the optional BGE/Laya/GLiClass council. |
| Context | `games.py` combines recorder, filename, vision and on-screen text. `hud.py`, `player_events.py`, `places.py` and `minimap.py` check timed evidence. `synthesis.py` assembles searchable text. |
| Retrieval | `storage.py` owns SQLite schema 5 including optional highlights, folders, run timings and logs. `search.py` and `filters.py` combine text, vectors, structured filters and timed matches. `details.py` groups properties for display. |
| Organizing | `organize.py` holds the rules for automatic folders. `activity.py` records stage timings, explains failures and builds the activity view. `logbook.py` writes the log. |

### Keep the window answering

The spinning cursor means the main thread is waiting. These rules keep it free:

- `BackendClient` reads, parses and builds records on its own queue. Pass `decode` for
  any reply longer than a few rows. The main thread only assigns the result.
- `AppModel` uses `@Observable`, so a view redraws only for what it reads. Assign through
  `update(_:to:)` when a value often stays the same, and keep text that changes every
  second in a small view of its own.
- Engine events come in bursts for hours. Send refreshes they cause through a
  `Coalescer`, which always runs once more at the end. Refresh at once for a press.
- Reach clip files through `DriveAccess`, because a sleeping drive can take seconds to
  answer. Load pictures through `ThumbnailStore`.
- Scroll pictures and grids in `SteadyScrollView`. In a plain `ScrollView`, a bar that is
  set to always show narrows the page, which makes a 16:9 picture shorter. If the page then
  fits, the bar goes, the page grows and needs the bar again, and the window never recovers.
- Work out what a card or page shows once, in `ClipRecord.init` or `LibraryDigest`.
- In the engine, a slow request goes in `SLOW_METHODS`, or in `MODEL_METHODS` if it uses
  the models. Any other method holds up every request behind it.
- Import a model library only while holding `LOADING` from `providers/base.py`. A search and
  a scan run on different threads, and importing `transformers` on both at once fails.

If it still happens, run `sample Clipvault 10 -file ~/Desktop/clipvault-sample.txt` in
Terminal while the cursor spins. The top of `com.apple.main-thread` names the cause. The
file contains local paths, so keep it out of the repository.

## Folders, activity and logs

- Favorites is a built-in folder. A favorite belongs to the clip, so it survives
  reindexing and moved files. Schema 5 turns an existing "Favorites" folder into it.
- Automatic folders store a rule, never a clip list. Membership is computed from
  stored facts, so new clips appear by themselves. `organize.match_won` alone
  decides what a win is. In games played in rounds, a bare "Victory" counts as a
  round result. A match result there needs to say so, for example "Match won",
  or carry `result: "match"`. A folder's count covers finished clips only,
  because those are the ones it shows.
- Each schema step runs in one transaction and checks the version again inside
  it, so a crash or a second engine cannot leave it half done. Steps are split at
  semicolons, so do not put one inside a string or a trigger.
- `activity.Run` times stages with one small write per stage. A failure to write
  timings or logs never fails a clip. Clips indexed before schema 5 show their
  stages from saved artifacts, without times. They are not analyzed again.
- Log entries hold a file name at most. Never pass speech, on-screen text, model
  answers, player names or paths to `Logbook.add` or a provider's `on_event`.
  Exception text is redacted against the clip's stored evidence. Text from a stage
  that failed before saving can only be caught by its quotation marks.
- The activity view shows a map only from a catalog, an island code or the recorder.
  A heading read in any other game is free text, so its rows and titles leave it out.
- `activity.PROBLEMS` maps each failure to a sentence and an action. Add new
  failures there. Say what the person can do and leave exception names in detail.
- A build from before schema 5 refuses a migrated library. Back up before upgrading.

## Evidence and regression cases

- Keep timestamp provenance. Recorder time takes precedence over a matching
  filename and then container creation time. Recording and match time can differ.
  Preserve original names on export.
- `recorders.py` recognizes other capture apps from tags, names and folders. Read
  [recorder support](RECORDERS.md) before changing a pattern. SteelSeries tags
  always win and those results must stay identical. The player opens clips through
  `PlaybackSource.swift`, which asks the engine (`getPlayback`) for a lossless local
  copy when macOS cannot open the original. Export never uses that copy.
- `titles.py` writes the display title from events and stored facts. It says what
  the player did, where and how it ended, then falls back to a place, mode, day or
  capture time. An Ace or Clutch without a proven owner stays neutral. "Round"
  needs live round evidence, since one banner also closes a match. Speech is never
  used. A trial of spoken lines as titles picked misheard and private remarks too
  often. Titles must fit one 248 point card line, about 36 characters, so the map is
  dropped first, since the card shows it. A match result outranks a round result
  and a Victory Royale leads.
- `hud.describe` publishes a killer only from a closed list of agents, heroes,
  mobs and falls. Any other name read on screen may be a person, so it stays in
  the stored samples and out of titles, search and responses.
- Preserve every available original audio stream. Game, Chat and Mic labels
  depend on the recording. Mixed audio cannot recover separately recorded
  channels. Test independent mute, transcript timing, quoted channel searches,
  and export with all streams. Clipboard details and original exports can be private.
- Validate `my kills`, `my deaths`, `my ace`, `my clutch` and ordinary match
  awards separately. A feed change, someone's speech or a free-form caption
  alone cannot establish a personal event. Valorant uses a local row marker,
  onset, persistence and a medal for kills. [Game context](GAME_CONTEXT.md)
  lists what counts in each game. Check spectator views, events already
  visible at cut-in and teammate awards. Fortnite has separate elimination cues.
  Unfamiliar games have a narrower set of supported announcements.
- The mark is drawn in code by `VaultMark.swift`. After changing it run
  `bash tools/build_app_icon.sh` to redraw `native/Resources/Clipvault.icns`.
- `Playback.swift` owns the open clip's player. Send every control through it.
  It keeps one seek in flight and shows the requested time meanwhile.
  `PlaybackTests` run it against a real movie. The system controls appear only
  in full screen.
- Valorant round results come from a dedicated banner crop. If OCR misses it,
  the vision reading counts only with the banner's subtitle or the same outcome
  in the next frame group. These are match events, never personal ones. After a
  HUD version bump, reindex with the source drive connected. Score a library
  backup with `python tools/score_events.py path/to/clipvault.sqlite3`, which
  reads development clips only. Reviews omit some visible kills and deaths.
- The Marvel Rivals result banner is large, slanted and partly yellow, so it has
  a crop of its own (`player_events.rivals_result`). It becomes an event only if
  the vision model read the same result in that group of frames. The settings come
  from one real VICTORY banner. DEFEAT was tested on drawn frames only.
- The vision model invents likely phrases, such as "First blood" on a quiet
  screen. Its text never becomes an event, title, tag or search text by itself.
  An event that OCR did not classify also needs a line of on-screen text close to
  the notice at that moment (`hud._traced`), and none is made without Tesseract.
- A crop that Tesseract can't read counts as blank. The clip keeps its other
  text and events. If most crops fail, the clip is read again at the next start.
- `ocr.py` runs Tesseract for the HUD reader. Crops of several frames share one
  process and an identical crop is read once. This changes the speed, never the
  text. After changing it, compare the raw samples of a replay, not only events.
- A timed place is visible text or other HUD evidence. It may refer to a replay,
  spectator or objective. Search proximity does not establish the player's
  exact position. Do not force an ambiguous map. Test racing, sandbox and sports
  examples alongside shooters. Only show relevant populated properties.
- The vision model is pinned by revision in `providers/mlx.py`, with its reasoning
  switched off so the 320 tokens go to the answer. Put a replaced model in
  `RETIRED_MODELS`, which keeps its name on old clips and explains the new
  download. Search needs only the search model.
- Finished clips are read again when the rules change, so old and new clips turn out
  the same. `pipeline.rules()` joins every rule version and the two model names, and a
  finished clip stores it under the stage `rules`. `Storage.outdated_jobs` lists the
  others. The next scan or background run takes them after all new clips, starting with
  those that have no game or no events. A clip keeps its earlier result until the new
  one is complete, also after a failure or a stop. Steps whose own version did not
  change are reused. A new vision model or prompt repeats the slow part for the whole
  library, about 100 seconds per clip on the owner's Mac.
- [Game context](GAME_CONTEXT.md) documents the sources and rebuild procedures.
  The 16-map Valorant callout classifier uses simulated observations. Minimap
  matching uses geometric checks on numeric descriptors.
  Changing evidence rules or reference data requires reviewing checkpoint
  versions and testing reimport of an older clip.

## Local state and packaging

The normal engine uses `~/Library/Application Support/Clipvault` with a legacy
`ClipVault` fallback. Override
with `CLIPVAULT_DATA_DIR` or the CLI's global `--data-dir` before a subcommand.
`clipvault-engine` ignores command-line arguments. A test of it must set
`CLIPVAULT_DATA_DIR` and `CLIPVAULT_FAKE_PROVIDERS=1`, or it opens the real library.

Test models make up every transcript and description. `CLIPVAULT_FAKE_PROVIDERS=1` works
only in a library that was started with it (`testModels` in its settings), never in the
app's own folder or one with real results. Otherwise the engine ignores it, uses the real
models and says so in Logs. `testModels` in the `handshake` and `getSystemStatus` replies
tells which models are in use. When an engine with real models opens a library, it removes
every result from a test model and queues those clips. They are missing from the library
view until they are analyzed again. Files, folders and favorites stay. See `fake_mode.py`.

`speech.py` decides what goes into a transcript. A saved one carries `speech.VERSION`.
When you change how speech is heard, raise it only if old transcripts are wrong, because
each clip takes minutes, and keep `speech.usable` accepting the good ones. `getClip` returns
`transcript_status`: `ready`, `no_speech`, `no_audio`, `partial`, `pending` or `failed`.

Storage initialization can recover interrupted jobs. Keep one engine per
library. For passive inspection use read-only SQLite against `clipvault.sqlite3`.
Use a consistent SQLite backup before migration experiments.

For a full owner build on Apple Silicon, run the following from the repo root.
The first two steps require access to dependencies. Check build paths first
because the scripts replace generated outputs.

```sh
bash tools/build_ffmpeg_macos.sh
bash tools/build_macos_app.sh
bash tools/build_presentation.sh --context
```

The last step refreshes the offline demo. It takes the bundled runtime from
`build/macos/Clipvault.app`, or from the current demo if that is missing, and
deletes the version it replaces.
On the owner Mac, quit older builds first. The current demo is
`build/Highlights/Clipvault.app`. Its adjacent `Library` stores the
index and references the owner's model cache. A new clone has neither.
Use **Import clips** to test one file. A folder scan can start the entire
backlog. Reimport selected clips to refresh older metadata. Do not assume
a schema migration regenerated evidence. The demo is locally signed. A clean
install and notarization remain open. See [presentation notes](PRESENTATION.md).

## Validation and suggested next work

The handoff checkout passed 103 Python tests and 9 Swift tests using the
owner Mac's development environment. The synthetic three-stream smoke test
also completed. Previous real-library checks covered navigation and retrieval.
One development review found map labels on 33 of 37 Valorant clips. That is
coverage, not a correctness score. The earlier 100-clip benchmark and its
search scores in [implementation status](IMPLEMENTATION_STATUS.md) predate
the latest context work. Avoid extrapolating those numbers to new games.

1. Establish a small labeled cross-game regression set with timestamps and
   local versus match attribution. Measure precision, recall, missed moments
   and seek error separately. Include negative cases and difficult HUD layouts.
   Respect [evaluation splits](../evaluation/README.md) and consumed holdouts.
2. Improve the highest-impact misses, especially personal awards and short
   events. Add fixture tests, keep unsupported results empty and check that
   irrelevant map fields never appear on racing clips.
3. Verify bounded reimport, interruption and restart against a copied library.
   Check old and new clips together, then measure long-run speed and memory.
   Keep private review media and transcripts local.
4. Validate clean-machine packaging, OCR availability and data attribution
   before distributing binaries. Speaker clustering with owner confirmation
   is a post-MVP proposal. Channel search already exists.

Use [the development plan](DEVELOPMENT_PLAN.md) for scope, [the MVP plan](MVP_FINISH_PLAN.md)
for acceptance gates and [performance notes](PERFORMANCE_PLAN.md) for historical
experiments. If a dated plan disagrees with the current app, verify behavior in
code and tests before changing it.
