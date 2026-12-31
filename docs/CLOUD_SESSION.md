# Where work stands

Checkpoint: December 24, 2026. Update this page when a job finishes or a
decision changes. It is written so that a new session, in the cloud or on another
computer, can continue without the earlier chat.

## Branches

| Branch | Holds | State |
| --- | --- | --- |
| `main` | The redesigned Mac app and the Python engine | Current app, with Qwen3.5-9B as the vision model. 541 Python and 40 Swift tests passed on the Mac |
| `main-i45f8c` | Fixes for the spinning cursor, unidentified games, missing transcripts, missing pictures and missed kills. The rules no longer lean on the first library | Tested on Linux only. **Check on the Mac before merging** (job 3) |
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
- Since then (`main-i45f8c`) rows are found at any height and size, which drawn frames confirm. Whether that
  explains these three clips is not known. **Run them again on the Mac**, then `tools/score_events.py`.
- Agent names, "pistol", "spike planted" and "defuse" found none of these clips, although a spike was planted.

### Indexing the owner's library (Mac only)

- The run was stopped on purpose after 110 of 616 clips, so that all clips get the new model. The library passed
  its integrity check. Backups are in `build/Highlights/Backups/`.
- `build/Highlights/reindex.py <library> <backup.sqlite3> full` runs it. The LEXAR drive must be connected.
  Use `CLIPVAULT_DATA_DIR=<library>`, `HF_HUB_OFFLINE=1` and `caffeinate -i`, and leave fake providers off.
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
| `cv-vision` | Ported. 461 public comparisons, none different. Private comparison so far covers map detection only (360 frames) |
| `cv-rules` | Ported. 8,205 public comparisons, none different. The whole-library replay (plan, 5.6) has not run |
| `cv-library` | Ported. 1,117 public comparisons, none different. Private comparisons have not run |
| `cv-engine` | Ported. 300 answer-parsing comparisons and one whole session with fake models (154 questions, about 200 events, all database rows, and a second start with older rules, a lost picture and a black one), none different. Before the port of the missing kills and pictures, the Windows program gave the same answers under Wine, apart from what another Tesseract version reads in noise. The three real models ran with it on the Windows laptop. See "Model files" below |
| `cv-app` | All pages are written. A sleeping drive no longer stops the window while a clip opens. Pages were compared with the Swift source. One test uses the app with its engine from an empty library to an export, with fake models. Nobody has seen it beside the Mac app yet |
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
- **Indexing takes about 35 seconds per clip.** With the same card drawing only 20 W it took 2.5 minutes.
  The peak was 7.4 GB of graphics memory.
- Playback with sound, jumping from the transcript, and export worked. Exports are identical to the originals. A clip kept
  playing on time while others were indexed.
- Closing the app during indexing left no program running, and the next scan did the rest.
- Fixed: a quick tap on the timeline was lost when the press and release came within one frame.
- The video model repeated itself until its answer was cut off for one part of one clip, in both runs. See the next
  section. Whisper wrote "." or "Thank you." for tracks that only held a hum. `whisper.patch` was made for that later.

### Real gameplay on the Windows laptop

December 24, 2026. A separate library with 34 of the owner's clips. None is a holdout clip. The library and the clips stay on the
laptop. The first six were done with the release above and checked first. Then a build with all of that day's changes was installed, and
**all 34 finished with it, none failed.**

- **The game was right in 33 of 34.** The other clip's name does not tell its game. It stayed unknown.
- **6 of 663 answers were still cut off**, 4 of them in one Forza clip full of tire temperatures. 133 came back in the form that the
  second question gives, so most of those were probably rescued by it.
- A clip of one minute took 1 to 5 minutes, mostly 2 to 3, with the card at about 55 W.
- **Missed: a Marvel Rivals victory.** The banner is large and slanted. The video model read it, but no event was made. Probably the
  on-screen reader did not see it, and the rules want its trace. Confirmed on December 31: it stored only noise there. The banner now
  has a crop of its own in both versions (`rivals_result`). A trial of the same steps read it in all 4 frames that show it.
  The settings come from that one banner. The clip has not been indexed again with the new code.
- VALORANT: the deaths, lost and won rounds in the review labels were found in all six clips, up to 5 seconds from the label. Two clips were checked on
  frames, and there the app's times were right.
- Triple and quad kills in one clip, and some eliminations in another, come from the recorder's own marks. Agreement with
  those marks proves nothing. The single kills in the Marvel Rivals and newer Fortnite clips were not checked on frames.

From the first six, with the older release:

- The game was right in all six: Among Us, Assetto Corsa, Astroneer twice, DayZ and Fortnite.
- Fortnite: all 4 kills and 3 deaths are real, with the right times, map and island code. They were checked against the frames, the
  score on screen and the recorder's own markers. Nothing was made up.
- Among Us: map, rooms and three separate sound tracks were right. It missed a body report and the vote after it.
- The other four claim no events. The review labels name no kill, death, win or loss in them.
- **Speed depends on how much power the card gets.** Overnight it drew 18 to 20 W, often at 210 MHz, and a clip of one minute took
  7 to 11 minutes. That afternoon the same laptop and build drew about 55 W of its 60 W limit, and one part took 4.7 seconds instead of 20 to 75:
  about 2 minutes for a clip. Why it was held back overnight is not known. "SAMSUNG MODE" is only the name of the power plan,
  and was active both times. Check the card's power before judging the app's speed.
- **Answers were cut off often**, for at least 6 parts in a row in one clip. The model counted on from a number or repeated a banner until
  its 320 tokens were gone, so scene, action and tags were lost.
- Fixed in the code: such a part is asked once more, with lists limited to six phrases. A script on the laptop asked the real
  model that way about 6 cut-off parts, and all 6 came back whole. 6 good parts stayed sensible. It changes the vision model's
  version, so clips are looked at again.

**The app icon** was missing from `ClipVault.exe`, so Explorer, the taskbar and shortcuts had none. `cv-app/build.rs` now adds it, the installer
puts an icon on the desktop once, and `package.sh` stops if the program has no icon. The owner wants the icon up in every build. This was
built and its tests pass on Linux. It has not been installed on Windows yet.

Next: install the build with the icon, find out why the victory was missed, then the rest of "First checks on the Windows laptop".

### How the app behaves as a Windows program

December 31, 2026, after a comparison of the code with the Mac app. The owner chose the third one.

- **One copy at a time.** Starting Clipvault again brings the open window to the front (`platform::OnlyCopy`, one per library).
  The engine also locks `engine.lock` in the library and waits up to 30 seconds for the one before it. The Python engine knows no such lock.
- **The clip page no longer shakes.** It got narrower with a scroll bar, so the video got less high and the bar was not needed, and so on.
  With the default width this happened in windows about 1,370 high. `Scroll` now always leaves room for the bar.
- **Closing the window hides it.** Indexing goes on, a playing clip pauses, and the icon near the clock opens the window or quits.
  Without that icon, closing still quits. The installer and uninstaller now ask the person to quit from there.
- **The video model can be chosen in Settings.** Switching asks first, because the next scan reads finished clips again.
- **A running game still pauses indexing** after the engine crashes and starts again.

Tested on Linux with an invented engine and with the real engine on test models, against Ubuntu's FFmpeg 6.1 and not the 9.0 that
ships. The app was type-checked for Windows, not linked or started there. Try on the laptop, with a temporary library: a second start, a
second start right after quitting, closing and opening again from the icon and by starting the app, and switching the model.

### The three fixes of job 3 in Rust

They are ported: listening to every track and saying why a transcript is empty, finding games that a clip's name does
not tell, and answering while exports, scans and searches run. Every recorded answer matches Python, and so does a
session with clips whose sound is late, silent or in an unknown format, and whose game only the picture or folder tells.
All of that used test models. They name no game, so those clips stay unknown there. Not checked yet:

- The real models with these changes. The results on the laptop above are from the installer before them.
- `native/whisper.patch`, which makes `whisper-cli` report how sure it is. The rebuilt program starts under Wine, but the small test
  model there writes no words. With the real model, a transcript's segments should have `no_speech_prob` and `avg_logprob`.
  Without them, invented lines in silence are harder to tell apart.

### Missing kills, pictures and the rules' independence from the first library, in Rust

Ported on December 24, 2026, with everything in `main-i45f8c`: kill feed rows at any height and size, Counter-Strike's feed,
the wordings of more games, the recorder's marks, a clear picture for every clip, and finished clips read again when the
rules change. The per-game tag profiles and the layout model learned from the first library are gone here too. Every recorded
answer matches Python. This was checked with drawn frames, made-up text and test models, not with real gameplay.

On the owner's laptop a clip takes 2 to 3 minutes at full power, so reading a large library again takes long there.
New clips always go first, and finished ones stay in the library meanwhile.

Open in both versions: two identical files share one library entry, and every folder scan moves that entry to the other
copy. The fix belongs in `discover_clip`: keep the known path while its file is still there unchanged. Change Python and Rust together.

Test commands are in `windows/README.md`. `cv-player` also needs FFmpeg:

```sh
windows/native/ffmpeg.sh linux        # or mac, or win
. windows/native/env.sh linux         # sets FFMPEG_DIR
export LD_LIBRARY_PATH=$FFMPEG_DIR/lib
cd windows && cargo test --workspace --no-fail-fast
```

## Job 3: check the three fixes on the Mac

`main-i45f8c` holds them. The Python suite passes on Linux except five recorder tests, which need a newer FFmpeg.
The Swift code was compiled and tested there against stand-ins for Apple's frameworks. The real app has not been
built, and `PlaybackTests` and `PlaybackSourceTests` have not run. The real models have not run with these changes.

What to expect: "transcript for audio-0" is what the test models write. How it got into the owner's library is
not confirmed. The new engine removes those results when it opens a library and queues the clips. They are missing
from the library view until they are analyzed again, which takes minutes each.

1. Run the Python suite and `swift test --package-path native -c release`.
2. Quit Clipvault. Find the library the owner uses. An app made with `--context` uses `build/Highlights/Library`,
   and the ordinary app uses `~/Library/Application Support/Clipvault`. Back up that folder.
3. In a **copy** of the database, count the clips whose transcript contains "transcript for audio", the empty
   transcripts and the clips with an unknown game. Report only the counts.
4. Build with `bash tools/build_presentation.sh --context`. Connect the clips drive and open the app without
   `CLIPVAULT_FAKE_PROVIDERS`. Logs should say how many clips came from test models.
5. Ask the owner before scanning the whole library. A scan reads every finished clip again after the new ones,
   because the rules and the video model changed. That runs in the background for about 100 seconds per clip.
   To try a few clips only, use a separate library.
6. While clips are being analyzed: scroll the library, switch pages, search, open and play a clip, export one, and
   quit. If the cursor still spins, see "Keep the window answering" in the handoff.
7. Count again as in step 3, and listen to a few clips that still have no transcript.

Known limits: the cutoffs for unclear speech are not calibrated on real clips. Transcription is English only.
A game can't be corrected by hand. The Rust version has the same fixes. See job 2.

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
