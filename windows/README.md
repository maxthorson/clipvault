# ClipVault for Windows

The Windows engine and app, written in Rust. It has run on one Windows 11 laptop so far. [Where work stands](../docs/CLOUD_SESSION.md) lists what is done, and
[the plan](PLAN.md) explains the choices. The Mac app and its Python engine in `src/clipvault` stay
the reference: the same library must give the same answers in both.

## Layout

| Folder | Holds | May use |
| --- | --- | --- |
| `crates/cv-core` | Types, errors, provider traits, Python's JSON and text behaviour | nothing |
| `crates/cv-rules` | What the evidence means: events, games, maps, titles, tags | cv-core |
| `crates/cv-vision` | Pictures, map recognition, Tesseract, reading the HUD | cv-core, cv-rules |
| `crates/cv-library` | Database, files, search, folders, activity, log | cv-core, cv-rules |
| `crates/cv-engine` | Models, ffmpeg, pipeline, downloads, server, command line | all of them |
| `parity` | Comparisons with the Python engine | |
| `crates/cv-player` | Plays a clip: decoding, sound, clock, drawing | nothing |
| `crates/cv-app` | The window. Talks to the engine as a separate program | |
| `native` | FFmpeg build script, and [recipes](native/PROGRAMS.md) for Tesseract, llama.cpp and whisper.cpp | |
| `installer` | NSIS script and icon | |

Modules carry the names of the
Python files they port. Every dependency is listed in `[workspace.dependencies]`.

## Build

rustup installs the toolchain that `rust-toolchain.toml` names. On a Mac, building for Windows
needs `brew install mingw-w64` as well.

```
cd windows
cargo build                                      # for this machine
cargo build --target x86_64-pc-windows-gnu       # for Windows
./build-release.sh                               # release programs for Windows
```

Before building `cv-app` for Windows, run `. native/env.sh win` in bash. Without it, clang's headers clash with mingw's
and `ffmpeg-sys-next` fails at `__tile1024i_str`. If it still fails after that, delete its folders in
`target/x86_64-pc-windows-gnu/release/build`: Cargo keeps the bad result.

Always publish what `build-release.sh` makes. A plain `cargo build --release` writes your home
folder into the program.

The engine keeps its library in `CLIPVAULT_DATA_DIR`, or in `%LOCALAPPDATA%\Clipvault` without it.
On other systems the variable is required, so a test build can't open the Mac app's library.
Tests always use temporary folders.

## Test and compare

```
cargo test                          # everything, with the public answers from Python
cargo test -p parity --test cv-rules -- --nocapture
CLIPVAULT_PARITY_SHOW=1 cargo test -p parity --test cv-rules -- --nocapture
```

The last one prints both answers where they differ. The answers are in `parity/<package>/golden`,
one case on each line. To add cases, edit two files in the package's own folder:

- `cases.py` asks Python. `public()` yields `(file name, kind, input, output)`.
- `cases.rs` asks Rust, with one arm for each kind.

Then record the answers again with the project's Python environment, from the repository root:

```
.venv/bin/python windows/parity/generate.py cv-rules
```

Public cases go into git. Use invented names and text, and draw pictures instead of taking them
from recordings. Key order counts, and so does the difference between `1` and `1.0`.

`private(library)` yields cases from real data. They stay outside git, and a failure prints only
the case number and sizes. The holdout clips are left out.

```
export CLIPVAULT_PARITY_DIR=<folder outside git>
export CLIPVAULT_PARITY_LIBRARY=<backup of clipvault.sqlite3>
export CLIPVAULT_PARITY_SELECTION=<control_selection.csv>
export CLIPVAULT_PARITY_FRAMES=<folder of clips' frames>     # optional
.venv/bin/python windows/parity/generate.py --private cv-rules
cargo test --release -p parity --test cv-rules -- --nocapture
```

`cv-app` and `cv-player` need FFmpeg's libraries: set `FFMPEG_DIR` to a folder with `include` and
`lib` from FFmpeg 9.0. Their tests also make small clips, so they need `ffmpeg` on `PATH`. On Linux
add `$FFMPEG_DIR/lib` to `LD_LIBRARY_PATH`. The tests use no speaker, and only these two use the engine. The pictures they save
are in `target/tmp`.

```
cargo build -p cv-engine
CLIPVAULT_ENGINE=$PWD/target/debug/clipvault-engine cargo test -p cv-app --test engine -- --ignored
```

This goes from an empty library to an export, with fake models. `--test speed` measures how long things take. Its
first lines say how to run it. Use a release build and a copy of a library.

`cv-engine` is also compared as a running program. This starts both engines with the fake models,
asks them the same 127 questions and compares the answers, events, database rows and files:

```
.venv/bin/python windows/parity/cv-engine/session.py windows/target/debug/clipvault-engine
```

It takes about 35 seconds, also opens the library a second time as a newer version would, and needs Tesseract and FFmpeg 8 or newer on `PATH`. It says nothing
about the real models.
Some runs report differences only in the order of `listClips` near the end, or of a few events. Clips are
sorted by a time in whole seconds, so one that finishes at the turn of a second changes places. Run it again: a real difference stays.

On Linux the Windows engine can go through the same comparison under Wine: pass a script that starts
`clipvault-engine.exe` with `WINEPATH` naming the Windows FFmpeg and Tesseract folder, and with `LC_ALL=C.UTF-8`, or
names with accents are misread. Text that Tesseract reads in FFmpeg's test pictures differs between its versions.
Wine is not Windows: it says nothing about graphics cards, sound or the real desktop.

## Where Rust and Python differ

- **JSON:** write with `cv_core::pyjson`, never with serde. The library stores Python's spacing and
  escapes, and fingerprints depend on them. NaN reads as null, half a surrogate pair as U+FFFD, and
  integers beyond 64 bits as floats.
- **Patterns:** Rust's `\w` also takes combining marks. Use `pytext::WORD` where that matters, and `SPACE`
  for `\s`. `$` in Python also matches before a final newline. Use `fancy-regex` for look-around.
- **Text:** use `pytext` for `casefold`, `title`, `capitalize`, `upper`, `split`, `strip` and `splitlines`.
  Python indexes text by character and Rust by byte.
- **Numbers:** `round()` and `f"{x:.1f}"` round halves to even. `pytext::round` and `general` match Python.
- **Order:** `max()` returns the first of equals and Rust's `max_by_key` the last. Use `pytext::first_max`.
  `Counter` and `Object` keep the order in which keys were added.
- **Errors:** `EngineError::code` is the name of the Python class. The app reads it.
- **Panics:** the server must catch them for each request and job. Don't set `panic = "abort"`.

`pillow.rs` ports parts of Pillow (MIT-CMU) and `sift.rs` parts of OpenCV (Apache-2.0). A rotated or slanted
picture can differ by 1 of 255 in a few places, and about 1 in 100 SIFT descriptors slightly.
