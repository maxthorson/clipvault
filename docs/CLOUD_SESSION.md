# Where work stands

Checkpoint: December 24, 2026. Update this page when a job finishes or a
decision changes. It is written so that a new session, in the cloud or on another
computer, can continue without the earlier chat.

## Branches

| Branch | Holds | State |
| --- | --- | --- |
| `main` | The redesigned Mac app and the Python engine | Current app, with Qwen3.5-9B as the vision model. 541 Python and 40 Swift tests passed on the Mac |
| `work/qwen35` | The switch to Qwen3.5-9B on the Mac | Checked, corrected and merged into `main` (job 1). Nothing left to do on it |
| `windows-rust` | The Windows app and engine in Rust, in `windows/` | Unfinished (job 2). The owner wants it to stay a separate branch |
| `windows-prototype` | The old Tk prototype | Leave alone |

## What the owner asked for

- Windows gets a carbon copy of the Mac app in Rust: it "should look identical, and run identically
  too". Testers with mid-range PCs should get one `.exe` that is ready to use.
- **Qwen3.5-9B** is the vision model on both systems. Qwen2.5-VL 7B stays selectable on Windows for smaller cards.
- Accurate games, titles, tags and events. Unknown is better than wrong.
- A distinctive look with real, styled buttons. No sparkle icons, no generic AI look, no cross-fading of the
  grid. The scan button fills with progress. Player controls sit below the video and always respond at once.
- Keep `README.md` as it is. It still names Qwen2.5-VL and only lists MP4, MOV and M4V. Tell the owner, don't edit.
- Only mute per track and one master volume. No speed or frame-step control, because the Mac app has none.

## Job 1: the Qwen3.5-9B switch (indexing still needs the Mac)

A benchmark on the owner's clips favored Qwen3.5-9B over Qwen2.5-VL 7B: announcements read 77 against 52 of 97,
games from pictures alone 85 against 43 of 143, own kills found 13 against 4 with 6 false for both. It is slower
(10.4 against 8.0 seconds per group of frames) and invents on-screen text more often (18 against 11 of 82).
So the branch makes an event need a trace from the on-screen reader (`hud._traced`).

The switch is on `main`. Someone with only the old model gets a notice and a download button, and search still works.

Checked on December 24 with the real models, in scratch libraries on the Mac:

- **36 clips from 20 games against the old results, no holdouts: 33 the same.** The frames of the other three showed
  two real events the old model missed (a Fortnite knockdown, a Forza drift) and one false place, "Packing Box",
  which is an object with a "Wake up" prompt. `places.PANEL` now covers such prompts. Replaying the stored text of
  both sets with the new rule changed only that clip.
- **Memory: 31 clips in a row, no growth.** 6.09 GB in use, 7.4 GB at most, close to nothing after unloading. A clip
  usually takes 90 to 110 seconds.
- **Answers cut off or invalid: 143 of 714, against 2,619 of 5,736 before.** It still invents text and places, and
  copied the words "EXACT TEXT" from the instructions 11 times. The trace rule kept these out of the events.
- **Attempts to break it, with fake models:** no model, bad JSON, a cut-off answer, a stop in the middle, and a
  library made by the older version. This led to three fixes: search keeps working while the video model is
  missing, a cut-off answer keeps its outer part, and a notice printed inside a longer line counts as seen.

Six more Valorant clips, compared by hand with their kill feeds, show misses that both models share. They come from
the on-screen readers, not from the vision model:

- Three of the six lost kills: 1 of 5, 3 of 5 and 3 of 4. The worst were a Korean HUD and a pistol round.
- The Korean ace banner is not recognized. The old model also took that clip for Overwatch.
- Agent names, "pistol", "spike planted" and "defuse" found none of these clips, although a spike was planted.

### Indexing the owner's library (Mac only)

- **The full run with the new model started on December 24** and needs about 18 hours for 615 clips. Look in
  `build/Highlights/reindex-2026-12-24.log`: `DONE` means finished, `STOP` gives the reason it ended early.
  Starting it again continues where it was. Do not open the app on this library while it runs.
- The app was rebuilt from `main` and the model is in the library's model cache. The library as it was before this
  run, with its integrity check passed, is in `build/Highlights/Backups/2026-12-24-before-qwen35/`.
- `build/Highlights/reindex.py <library> <backup.sqlite3> full` runs it. The LEXAR drive must be connected.
  Use `CLIPVAULT_DATA_DIR=<library>`, `HF_HUB_OFFLINE=1` and `caffeinate -i`, and leave fake providers off.
- Its `current()` now also checks the vision model, so clips done with the old model are not skipped. The script is
  not in git. The version before this change is `Backups/reindex-before-qwen35.py`. Back up the library before starting.
- Afterwards, run the clips left in `probing`, `analyzing_vision` or `failed_retryable` separately.
- Never run two engines on one library.

## Job 2: the Windows version (`windows-rust`)

Read `windows/README.md`, `windows/PLAN.md` and `windows/native/PROGRAMS.md` on that branch.
The whole workspace builds for Windows. **Nothing has ever run on Windows.**

| Part | State |
| --- | --- |
| `cv-core` | Done. 3,973 public and 34,081 private comparisons with Python, none different |
| `cv-vision` | Ported. 455 public comparisons, none different. Private comparison so far covers map detection only (360 frames) |
| `cv-rules` | Ported. 39 of 4,852 public comparisons fail: about 20 in `describe` give different JSON, and the others hit missing cases in `parity/cv-rules/cases.rs`. The whole-library replay (plan, 5.6) has not run |
| `cv-library` | Storage, folders, recorders, discovery, monitoring and logbook are ported. `activity.rs`, `search.rs` and `filters.rs` are stubs. No comparison cases yet |
| `cv-engine` | Stubs: media, providers, downloads, pipeline, server, command line |
| `cv-app` | Window, library, folders, search, activity, logs, settings, first run, scan and import are written. The clip page is a stand-in. Not yet reviewed side by side with the Mac app |
| `cv-player` | Written and tested on the Mac with generated clips. Not connected to the app yet |
| `native/` | `ffmpeg.sh` works for Mac and Windows. Its `linux` target is new and untested. Tesseract, llama.cpp and whisper.cpp have recipes, not scripts |
| `installer/` | A working NSIS script from an early trial. It must learn the engine and model programs |

Order that makes sense: fix the 39 cases, finish `cv-library`, build the clip page on `cv-player`, write
`cv-engine`, connect the app to it, review every screen against the Swift source, then make the installer.
Job 1 is on `main`, so port its changes to `hud.py`, `places.py`, `pipeline.py`, `server.py`, `model_downloads.py`
and the answer parsing in `providers/mlx.py` too.

Test commands are in `windows/README.md`. `cv-player` also needs FFmpeg:

```sh
windows/native/ffmpeg.sh linux        # or mac, or win
. windows/native/env.sh linux         # sets FFMPEG_DIR
export LD_LIBRARY_PATH=$FFMPEG_DIR/lib
cd windows && cargo test --workspace --no-fail-fast
```

## What each computer can do

| | Cloud session (Linux) | The owner's MacBook | The owner's Windows laptop |
| --- | --- | --- | --- |
| Python tests | Yes, with fake models | Yes | Not tried |
| Swift app and tests | No | Yes, with Xcode | No |
| Real models | No | Yes: MLX, and the Windows model files through llama.cpp | Yes, once the engine exists |
| The owner's clips and library | **No, and never upload them** | Yes | Only what the owner puts there |
| Build the Windows `.exe` | Yes, with mingw-w64 | Yes | Yes, with MSYS2 |
| Run the Windows `.exe` | No | No | **Yes, the only place** |

In a cloud session, start with `bash tools/setup_cloud.sh`. It has only been checked for syntax, so expect to fix
a package name or a blocked download site. If tools for the owner's computers are available, use them for the
rows above. If not, open Claude Code on that computer, in its own clone of this repository, and share work
through branches.

Set `CLIPVAULT_DATA_DIR` to a temporary folder and `CLIPVAULT_FAKE_PROVIDERS=1` before anything that can start the
engine. Without them it opens the real library.

### First checks on the Windows laptop

The window opens on Windows 10 and 11, in light and dark, at 100%, 125% and 150% scale. Title bar, snapping, tray
icon, file dialogs and "show in File Explorer" work. No console window flashes. Video plays with hardware
decoding, stays in sync, and survives a change of sound device. Then the installer, the SmartScreen warning, model
speed and memory on its graphics card, and the default recorder folders.

## Only on the MacBook

These are in `~/Projects/clipvault/build/`, which git ignores. They hold private clips, frames and speech.
**Never commit or upload them.**

- `model-tests/windows/`: the approved Windows model files, checksums verified. Used for comparing llama.cpp and
  whisper.cpp with MLX on the Mac, which has not been done. No other model file is approved for download.
- `handoff-2026-12-23/`: benchmark tools and answers, private comparison data (`win-core/private` and
  `win-core/frames`, for the variables in `windows/README.md`), Mac screenshots to compare with, earlier trials,
  and built FFmpeg libraries (`win-native`, for `CLIPVAULT_NATIVE`).
- `Highlights/`: the library, its backups, the indexing script and the current demo app.

The holdout clips (ordinals 5-10, 32, 38, 48, 50, 55, 57, 60 and 99) must not be looked at.

## Waiting for the owner

- Signing the Windows installer. Unsigned, SmartScreen warns every tester.
- Automatic builds on GitHub need `gh auth refresh -s workflow` on the Mac.
- PCs with 6 GB of graphics memory or less, and testers with an 8 GB NVIDIA card and an AMD card.
- Known misses: some Marvel Rivals deaths are stamped about 3 seconds late, and 5 of 141 hand-counted events
  on 60 clips are not found.
