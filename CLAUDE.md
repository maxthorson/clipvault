# Clipvault contributor guide

Read [where work stands](docs/CLOUD_SESSION.md) first. It lists the open jobs, their
branches, the owner's decisions and which computer can test what. Then read
[the engineering handoff](docs/HANDOFF.md) for how the app works. Check newer commits
and the working tree before acting. The owner wants to find a remembered moment in a large private
library, jump to it and play it with the original audio.

## Where to work

- The active app is SwiftUI in `native/Sources/ClipVaultApp/`. The headless
  Python engine lives in `src/clipvault/` and owns storage, jobs, inference and
  retrieval. Keep the versioned JSONL contract compatible in both directions.
- The Windows app and engine are being written in Rust in `windows/` on the
  `windows-rust` branch. Keep them there until the owner asks for a merge. The
  Swift app and the Python engine are their specification.
- The legacy Windows/Tk prototype lives on the `windows-prototype` branch, not
  on main. Start the current app with the commands in [README](README.md).
- Use [the walkthrough](docs/PRESENTATION.md) for user behavior, [game context](docs/GAME_CONTEXT.md)
  for evidence rules and [the development plan](docs/DEVELOPMENT_PLAN.md) for
  longer-term intent. Dated benchmarks describe specific builds.

## Product and data rules

- Keep analysis local. Preserve original files, names and streams. Use temporary
  data directories for tests. Avoid opening a second engine against a running
  library, bulk scans, resets or model downloads during routine validation.
- Identify the game before interpreting the HUD. Keep personal events separate
  from match events. Unknown is valid. Require supporting evidence for titles,
  tags, places and timestamps. Avoid shooter assumptions in other genres.
- Keep audio roles distinct from speaker identity. A missing stream stays missing.
  Export can include private voice and chat even if muted in the player.
- The engine opens the owner's real library unless `CLIPVAULT_DATA_DIR` is set, and
  it ignores command-line arguments. Set that to a temporary folder, with
  `CLIPVAULT_FAKE_PROVIDERS=1`, before anything that can start it.
- Keep recordings, transcripts, personal paths, databases, model caches,
  generated builds and evaluation media out of this public repository.
- Respect owner-directed UI and original artwork. Keep inference out of the UI.

## Before handing back a change

Run the applicable Python and Swift suites from the repository root. For
cross-layer changes also exercise one isolated import, search and playback.
Document which providers and data were used. Treat fake-provider tests as
plumbing checks. Update the handoff when a product decision or operating
procedure changes. Report limitations and leave unrelated edits intact.
