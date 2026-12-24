# Clips from other recorders

Clipvault reads clips from any app that saves MP4, MOV, M4V, MKV, WebM, FLV or TS.
For the apps below it also works out the recorder, game, capture time and audio
tracks from the file's tags, name and folder. The patterns are one table in
`src/clipvault/recorders.py`. Every answer keeps the evidence behind it, shown
under **Capture** in a clip's details.

No real clip from these apps has been checked, apart from SteelSeries. The
patterns come from vendor pages, public source code and user reports. The tests
use invented files made locally with FFmpeg. "Unverified" below lists what to
check first when a real clip is available.

## Getting clips onto the Mac

1. On the PC, find the app's clip folder (listed below).
2. Copy the whole folder to a USB drive or over a shared folder. Keep the file
   and folder names, because the game and time are often only written there.
   Chat apps and video sites rename and re-encode clips.
3. In Clipvault, choose that folder, or use **Import clips** for single files.

Clipvault leaves the originals where they are and never changes them.

## The apps

| App | Usual folder | What Clipvault reads | Unverified |
| --- | --- | --- | --- |
| SteelSeries Moments | `Videos\SteelSeries Moments` | Everything it did before, from the embedded tags. Without tags, the game and time in the name | |
| Medal | `Medal\Clips\<Game>` | Game, time, named tracks, including trimmed copies. Skips the Editor and Thumbnails folders, and sound-only files beside their clip | Track names. Spaces in unfamiliar game names are guessed if the folder does not supply them |
| NVIDIA App, ShadowPlay | `Videos\NVIDIA\<Game>` | Game, time, highlight name | Two tracks are probably game then microphone. They stay "Track 1" and "Track 2" |
| OBS Studio | `Videos`, or `Movies` on a Mac | Time, named tracks, files signed by OBS. It does not write the game | Other apps can use the same date-only names |
| Steam | Any folder you export to | Game and time from an exported MP4 | Export names on PCs with a 24-hour clock |
| Xbox Game Bar | `Videos\Captures` | Time. The window title is a hint that the picture must support | Names in the PC's regional date format |
| AMD Adrenalin | `Videos\Radeon ReLive\<Game>` | Game, time to the minute. Mentions a separate microphone file | Names that include seconds |
| Outplayed | `Videos\Overwolf\Outplayed\<Game>` | Game and time. Skips unfinished captures | Track order, so tracks stay "Track 1", "Track 2" and so on |
| Discord Clips | `Videos\Discord Clips` | Game, and the time in older numeric names. Newer names have no time, so the file's own date is used. Needs the folder, since videos saved from social sites are named the same way | Track count and codec |
| Insights Capture | `Videos\Insights Capture` | Game and time in the older Overwolf name | Names from its newer standalone app |

PlayStation 5 exports and Bandicam names are recognized too. A file that matches
nothing is read as it always was.

### What counts as a game name

"Desktop", "Replay", "Base Profile", "unknown", screen numbers and long codes are
never games. NVIDIA, Medal, AMD, Steam, Outplayed, Discord and PlayStation name the
game that was running, so that name stands unless the picture clearly disagrees. A
Game Bar window title could be a web page, so it needs support from the picture.
Browsers, meeting apps and folders such as "Highlights", "New folder" or "2026-04"
are never games. A folder that is the only evidence must be a title Clipvault knows.
Otherwise it is a hint that the picture must support.

### Times

Replay clips are usually named when they are saved, so the name marks the end.
Recordings are named when they start. Details says which one applies when it is
known. A date such as 3/4 is only used if the time inside the file settles which
number is the month. The file's modified date does not count, because copying changes
it. A time more than a day ahead is ignored.

### Audio tracks

A track gets a role only from its own name. Some apps
save a ready-made mix beside the separate tracks. It starts muted in the player so the
sound is not doubled. It is transcribed last, and only for speech the separate tracks do
not have. It is skipped when there are tracks for both the player and the others and
someone was heard on them.

AMD saves the microphone as an `.m4a` beside the clip. Clipvault shows its name but
does not transcribe or play it.

## Formats

| Format | Indexing | Playback |
| --- | --- | --- |
| H.264, HEVC and ProRes in MP4 or MOV, 8 or 10-bit | Yes | Direct |
| HEVC tagged `hev1`, reported for Steam | Yes | Local copy |
| MKV, WebM, FLV, TS | Yes | Local copy |
| AV1 | Needs an M3 or newer with the bundled FFmpeg | Needs an M3 or newer |
| HDR (PQ and HLG) | Frames are converted to standard color | Direct |
| AVI | No | No |

macOS cannot open some of these files. The engine then copies the same picture and
sound, without re-encoding, into an MP4 in the library's `playback` folder. This
needs free space the size of the clip and is kept for reuse. The oldest copies go
once the folder passes 10 GB. Export always uses the original file.

Bright HDR highlights can clip in the still frames, since there is no tone mapping.
Variable frame rates are sampled by time. An MKV cut off by a crash still has its
length measured.

The bundled FFmpeg reads AV1 through the Mac's video hardware. Builds made before
this change lack that. Run `bash tools/build_ffmpeg_macos.sh` before packaging.

### Steam recordings that were not exported

Steam keeps clips as many small `.m4s` pieces with a `session.mpd` list. A scan
counts them and says how many were left out. In Steam, open each clip, use **Export
Video File** and add the MP4. Clipvault does not join the pieces itself: users
report that FFmpeg can read only the first part of some lists, which would lose
footage without saying so.

### Recordings still being saved

MKV, WebM, FLV and TS files can be read before they are finished. A folder scan waits
until one has been still for 30 seconds and says how many it left for later. If a file
changes after it was indexed, the next scan analyzes it again. It keeps its folders.
An MKV beside an MP4 of the same name is skipped only when the MP4 is about as large.

## Clips indexed before this support

Existing results stay valid and nothing is processed again by itself. To refresh an
older clip from another recorder, import it again:

- The file's details are read once more, usually in under a second.
- If the recorder names the running game, the game check runs again on that clip.
  The full visual analysis repeats only if the game changes.
- Transcripts are kept. SteelSeries clips with their embedded tags are not read again.

## Adding a recorder

Add one row to `RECORDERS` with its name pattern and folder, then one invented name
to `test_names_and_folders` in `tests/test_recorders.py`. Mark a name `common` when
other apps write it too, and set `detects_game=False` when it holds a window title.
Set `needs_folder=True` when files from elsewhere are named the same way.
