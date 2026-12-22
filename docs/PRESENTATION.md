# Clipvault on the owner Mac

Open `build/Highlights/Clipvault-Context.app` beside its existing Library directory.
Quit the older Clipvault app first. The builds share data. Use the new build for
indexing so it saves content titles and personal events. Build offline with
`bash tools/build_presentation.sh --context`. This preserves the selected folder.
Starting a folder scan may process the backlog. Use Import clips for selected files.

The original filename appears in the title tooltip and stays intact on export.
All available audio channels play by default. The player can mute them separately.
Export copies the original streams, including private chat and microphone audio.

Clips from Medal, NVIDIA, OBS, Steam, Game Bar, AMD, Outplayed, Discord and others
work too. See [recorder support](RECORDERS.md) for folders, formats and limits.

## Details and search

Open a clip and select Details beside Transcript. Click a location or recorder
bookmark to jump to that time. Copy details copies the visible property groups,
which can include filenames, recorder notes and game coordinates. Original
files and export names are unchanged.

- Try `my kills Mid Vent` or `Icebox A Belt`. A location combined with a
  moment requires that location around the event time. A location alone
  jumps to its first repeated appearance.
- Try `Pillars`, `7786-0958-2481`, `Marvel Rivals Throne Room`, or
  `Forza 1080p`. Other technical filters include `60 fps`, `HDR`,
  `H.264`, and `3 audio tracks`. Frame rates round to the nearest integer.
- Use `possible Pearl` to include unresolved map candidates.

## Search and playback

- Try `my kills`, `2 kills`, `I died on Sunset`, `spike planted`, or `Forza drift`.
  Use timeline markers to jump to individual events. Counts cover detected
  moments in this recording. A double kill award requires its own banner.
- Search `clutches` and `aces` for announcements. Use `my clutch` and `my ace`
  for awards with supporting personal evidence. The timeline distinguishes
  “You” and “Match”. A missing result means there was no supported detection.
- Search a title, a game, a map, `Lotus October 22`, or `2026-10-22 21:07`.
  A recorder timestamp takes priority over filename and container dates.
  Replays can have different recording and match dates.
- Put speech in quotes. Try `chat:"nice try"` or `voice:"nice try"` to limit
  the search to one channel.

## Folders, activity and logs

- Favorite a clip to add it to Favorites, which always comes first. Your own
  folders can have an icon and a color.
- Generate folders makes one for each game with at least three finished clips,
  and for Wins, Aces and clutches, and Multikills when two or more clips match.
  They fill themselves as clips are indexed. You can rename or delete them, and
  generating again adds only what is missing. Clips cannot be filed in them by hand.
- Wins needs a won match or a first place. A round win does not count.
- The number beside a folder counts finished clips. A clip you favorite while it
  is still waiting appears there once it is indexed.
- Activity shows each step of a clip, how long it took, what was found and what
  to do if something went wrong. Clips indexed earlier have no times.
- Logs explain problems with models, files and drives, and what to do next. They
  name files but leave out speech, on-screen text and folder locations.

## How titles and moments work

The game identifier scores the parts of the picture that hold still, which is
mostly the HUD, and checks capture information. Ambiguous or generic
captures can use the local vision model across frame groups. When the game
is unclear the engine can abstain. It selects prompts and HUD readers based on
the game, with shared English announcements for unfamiliar games.

The engine reads high-resolution samples twice a second using local Tesseract.
The OCR reader looks for repeated banners or a second reader confirming a flash.
A model-proposed local award needs compatible visible text. Speech and free-form
captions never create event labels. Valorant uses local portrait highlighting and
a medal for kills, plus a separate victim marker for deaths. Fortnite has an
elimination award detector. Ordinary feed changes never count as personal kills.
A local map classifier and geometric minimap matching supplement printed
map names. See GAME_CONTEXT.md for evidence and limits. Race results can
include a confirmed course or target time. The title uses the strongest supported
moment or game and available location or capture time.

Other layouts, scaling, unsupported languages, spectator views, short events and
ambiguous awards can lead to missed or incorrect detections. Tesseract is found
on PATH or in the standard Homebrew directories. Reimport a selected clip to
refresh old analysis after installing it.
