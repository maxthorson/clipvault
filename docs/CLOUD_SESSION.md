# Where work stands

Checkpoint: December 24, 2026. Update this page when a job finishes or a
decision changes. It is written so that a new session, in the cloud or on another
computer, can continue without the earlier chat.

## Branches

| Branch | Holds | State |
| --- | --- | --- |
| `main` | The redesigned Mac app and the Python engine | Current app, with Qwen3.5-9B as the vision model and the fixes of job 3. 748 Python and 51 Swift tests passed on the Mac |
| `main-i45f8c` | Fixes for the spinning cursor, unidentified games, missing transcripts, missing pictures and missed kills | Merged into `main` on December 24 (job 3). Nothing left to do on it |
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

## Job 1: the Qwen3.5-9B switch (library indexed on December 25)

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
- With the rules of `main-i45f8c` (run on the Mac on December 24): the Korean clip went from 2 to 5 of 5 kills. The
  other two did not change (4 of 5, and 1 of 4 in the pistol round). The two clips that were right stayed right.
- The sixth clip got worse. Its file name does not name the game, the model said Valorant for three parts and
  Counter-Strike for two, and the new rules want more agreement than that. The game is now Unknown, so its 4 kills and the
  round win are gone. The old rules knew it from the picture layout, which the new ones no longer use.
- `tools/score_events.py` has not run with the new rules. It needs the reviewed clips on the LEXAR drive.
- Agent names, "pistol", "spike planted" and "defuse" found none of these clips, although a spike was planted.

### Indexing the owner's library (Mac only)

- The first full run with the new model stopped after 86 of 615 clips on December 24, when the Mac ran out of battery and
  the drive was gone. The library was intact.
- **The second run, with the rules of job 3, finished on December 25.** 622 of 623 clips are complete with the current
  rules, and the integrity check passed. None of the 622 has game Unknown. Every game in a file name matches the stored
  one. Of the 284 clips complete before, four desktop captures changed game, from Overwatch to Valorant (3) or Brawlhalla
  (1). Nobody has checked which is right.
- One new clip on the network drive is damaged: `ffmpeg` cannot decode it, also in the extra run for failed clips.
  The logs are `build/Highlights/reindex-rules-2026-12-24.log` and `reindex-again-2026-12-24.log`.
- `build/Highlights/reindex-rules.py <library> <clips folder>` runs it, with the environment below. It waits while the
  folder is away or the app is open, and skips clips that already have the current rules. Clips keep their entry when they are found on another drive, because the content is compared.
- The four clips stored in `build/Highlights/Clips` now point to the network drive too. Adding those files again points
  them back. This has not been done yet.
- The app was rebuilt from `main` after job 3 and is now named `Clipvault.app` (before: `Clipvault-Context.app`), and the model is in the library's model cache. The library as it was before this
  run, with its integrity check passed, is in `build/Highlights/Backups/2026-12-24-before-qwen35/`.
- `reindex.py` is the older script and does not know the new rules. For either one, use `CLIPVAULT_DATA_DIR=<library>`, `HF_HUB_OFFLINE=1` and `caffeinate -i`, and leave fake providers off.
- Its `current()` now also checks the vision model, so clips done with the old model are not skipped. The script is
  not in git. The version before this change is `Backups/reindex-before-qwen35.py`. Back up the library before starting.
- Afterwards, run the clips left in `probing`, `analyzing_vision` or `failed_retryable` separately.
- Never run two engines on one library.

## Job 2: the Windows version (`windows-rust`)

Read `windows/README.md`, `windows/PLAN.md` and `windows/native/PROGRAMS.md` on that branch.
The whole workspace builds for Windows. The Windows engine, the app's window and the app's tests have run under Wine, a stand-in for Windows on Linux.
The installed app has also run on the owner's Windows 11 laptop. See "Results on the Windows laptop" below.

| Part | State |
| --- | --- |
| `cv-core` | Done. 3,973 public and 34,081 private comparisons with Python, none different |
| `cv-vision` | Ported. 455 public comparisons, none different. Private comparison so far covers map detection only (360 frames) |
| `cv-rules` | Ported. 4,852 public comparisons, none different. The whole-library replay (plan, 5.6) has not run |
| `cv-library` | Ported. 580 public comparisons, none different. Private comparisons have not run |
| `cv-engine` | Ported. 300 answer-parsing comparisons and one whole session with fake models (110 questions, 91 events, all database rows), none different. The Windows program gives the same answers under Wine, apart from what another Tesseract version reads in noise. The three real models ran with it on the Windows laptop. See "Model files" below |
| `cv-app` | All pages are written, and compared with the Swift source. One test uses the app with its engine from an empty library to an export, with fake models. Nobody has seen it beside the Mac app yet |
| `cv-player` | Written, tested with generated clips and used by the clip page. On the Windows laptop the graphics card decoded H.264 and HEVC |
| `native/` | `ffmpeg.sh win` and `programs.sh` (Tesseract, llama.cpp, whisper.cpp) build every Windows program on Ubuntu 24.04. All start under Wine. All but `whisper-cli` were checked by hand on Windows, and it ran there as part of indexing. The `linux` target is new and untested |
| `installer/` | `package.sh` makes the whole installer, 41 MB, from the real programs. A 64-bit copy installed under Wine, the installed app opened its window and its engine made a library, and it uninstalled. The real installer installed silently on the Windows laptop. Its pages and uninstalling have not been tried there |

Next: the rest of "First checks on the Windows laptop", then real gameplay, side by side with the Mac app. Under Wine, 1 of about
a dozen starts of the installed app showed no window within 14 seconds. The cause is unknown and it did not come back.

**Model files:** `cv-engine/src/downloads.rs` asks Hugging Face for fixed commits and checks every file's size and
hash. They were compared with what the site says on December 24, 2026. All three downloaded and ran on the Windows laptop that day.

### Results on the Windows laptop

December 24, 2026. Windows 11, RTX 4070 Laptop with 8 GB, 32 GB of memory. The installed release, a temporary library, the
real models, and three made-up clips of 12 seconds at 1080p with two sound tracks each. These show that the parts work
together. They say nothing about how well it reads real gameplay.

- The installer took 5 seconds and Defender did not object. The 8.4 GB of models came in under 4 minutes.
- The window shows in 0.6 to 0.7 seconds. The app uses about 300 MB, and 400 to 500 MB while a clip plays.
- **Indexing takes about 35 seconds per clip.** With the same card held to 20 W by the laptop's power mode it took 2.5 minutes.
  The peak was 7.4 GB of graphics memory.
- Playback with sound, jumping from the transcript, and export worked. Exports are identical to the originals. A clip kept
  playing on time while others were indexed.
- Closing the app during indexing left no program running, and the next scan did the rest.
- Fixed: a quick tap on the timeline was lost when the press and release came within one frame.
- Open: the video model repeated itself until its answer was cut off for one part of one clip, in both runs. Whisper wrote
  "." or "Thank you." for tracks that only held a hum.

Port the changes of job 1 to `hud.py`, `places.py`, `pipeline.py`, `server.py`, `model_downloads.py`
and the answer parsing in `providers/mlx.py` too.

Test commands are in `windows/README.md`. `cv-player` also needs FFmpeg:

```sh
windows/native/ffmpeg.sh linux        # or mac, or win
. windows/native/env.sh linux         # sets FFMPEG_DIR
export LD_LIBRARY_PATH=$FFMPEG_DIR/lib
cd windows && cargo test --workspace --no-fail-fast
```

## Job 3: check the three fixes on the Mac

`main-i45f8c` held them, and they are now in `main`. Checked on the MacBook on December 24 with the real models, on copies of both libraries. The
owner's own libraries were backed up to `build/Highlights/Backups/2026-12-24-before-job3/` and not opened.

| Step | Result |
| --- | --- |
| Test suites | 747 Python and 51 Swift tests passed, with `PlaybackTests` and `PlaybackSourceTests`. 748 Python tests with the fix below |
| Counts, `--context` library | 619 clips, 287 with transcripts. Test models 0, empty 0, unknown game among finished clips 0 |
| Counts, ordinary app's library | 615 clips, 3 with transcripts. Test models **1**, empty 0 |
| Removing test results | On a copy of the ordinary library: Logs said 1 clip, it was queued again, and a new count found 0 |
| The real app | Built from the branch and opened on a copy. It sat idle and its main thread was free |
| Answers during analysis | 619 clips, 288 rounds of requests: typically 1 to 14 ms, 101 ms at most. Searches took 11 ms, and 1 to 4 s when the first one loaded the model |
| Playback, export, quitting | Playback files were ready within 0.13 s, six exports were identical to the originals, and the engine quit within 1 s |

**Fixed: a search made as a scan started made the clip fail** with "part of the engine is not installed". Two threads
imported `transformers` for the first time together. It happened in 8 of 8 tries, and in none with the lock in
`providers/base.py` (`LOADING`).

Still open:

1. **Use the window by hand while clips are analyzed**: scroll, switch pages, search, play, export and quit. The engine was
   timed, but nobody has clicked through the app. If the cursor spins, see "Keep the window answering" in the handoff.
2. `tools/score_events.py` on the reviewed clips on the LEXAR drive. The drive is connected again.
3. Ask the owner before scanning the whole library. A scan reads every finished clip again after the new ones, for about
   100 seconds per clip. To try a few clips only, use a separate library.
4. 8 of the 289 clips whose game was looked up in the `--context` library were identified by picture layout alone. These
   can become Unknown. Check them after a scan.

Known limits: the cutoffs for unclear speech are not calibrated on real clips. No real clip had an empty transcript to
listen to. Transcription is English only. A game can't be corrected by hand.

## What each computer can do

| | Cloud session (Linux) | The owner's MacBook | The owner's Windows laptop |
| --- | --- | --- | --- |
| Python tests | Yes, with fake models | Yes | Not tried |
| Swift app and tests | No | Yes, with Xcode | No |
| Real models | No | Yes: MLX, and the Windows model files through llama.cpp | Yes, through the installed app |
| The owner's clips and library | **No, and never upload them** | Yes | Only what the owner puts there |
| Build the Windows `.exe` | Yes, with mingw-w64 | Yes | Yes, with MSYS2 |
| Run the Windows `.exe` | Only under Wine | No | **Yes, the only real check** |

In a cloud session, start with `bash tools/setup_cloud.sh`. It works there. Ubuntu's FFmpeg 6.1.1 is too old for
five tests in `tests/test_recorders.py`, which pass with 9.1. `windows/native/ffmpeg.sh` also needs `ffmpeg.org` and
`code.videolan.org`, which the default cloud network blocks. If tools for the owner's computers are available, use them for the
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
