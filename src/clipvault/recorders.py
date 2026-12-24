"""Recognize the app that recorded a clip from its tags, file name and folder.

Each recorder is one row in RECORDERS. A row only holds layouts described in
docs/RECORDERS.md, and every answer names the evidence behind it. A file that
matches nothing returns None and is read the way it always was.
"""
from __future__ import annotations

import re
import unicodedata
from dataclasses import asdict, dataclass
from datetime import datetime, timedelta, timezone
from pathlib import Path

from clipvault import games
from clipvault.synthesis import game_from_filename

SAVED, STARTED = "end", "start"  # Which end of the clip its file name times.
MIX = "Mix"
OBS = "OBS Studio"

_MONTH, _DAY = r"(?P<m>0?[1-9]|1[0-2])", r"(?P<d>0?[1-9]|[12]\d|3[01])"
_DASHED = r"(?P<y>20\d\d)-(?P<m>\d\d)-(?P<d>\d\d)"
_DOTTED = r"(?P<y>20\d\d)\.(?P<m>\d\d)\.(?P<d>\d\d)"
_PACKED = (r"(?P<y>20\d\d)(?P<m>0[1-9]|1[0-2])(?P<d>0[1-9]|[12]\d|3[01])"
           r"(?P<H>[01]\d|2[0-3])(?P<M>[0-5]\d)(?P<S>[0-5]\d)")


def _clock(separator, hour=r"\d\d"):
    return rf"(?P<H>{hour}){separator}(?P<M>\d\d){separator}(?P<S>\d\d)"


@dataclass(frozen=True)
class Name:
    pattern: str
    marks: str = ""
    common: bool = False     # Several apps write this name, so a known folder decides.
    weak: bool = False       # Other files are named like this, so the game needs support.


@dataclass(frozen=True)
class Recorder:
    name: str
    names: tuple[Name, ...] = ()
    folder: str = ""         # Pattern for the app's own folder. Folders below it may name the game.
    needs_folder: bool = False   # The name alone is too common to identify the app.
    needs_name: bool = False     # So is the folder alone.
    detects_game: bool = True    # The app names the running game, not a window or a scene.
    joined: bool = False         # Game names are written without spaces.


_AMD_TIME = rf"{_DOTTED}-(?P<H>\d\d)\.(?P<M>\d\d)(?:\.(?P<S>\d\d))?(?:_\d+)?"
_OVERWOLF_CLOCK = r"[ _](?P<H>\d{1,2})-(?P<M>\d{1,2})-(?P<S>\d{1,2})-\d{1,3}(?:_\d+)?"
_OVERWOLF = Name(rf"(?P<game>.+?)[ _]{_MONTH}-{_DAY}-(?P<y>20\d\d){_OVERWOLF_CLOCK}")
_UUID = r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}"

RECORDERS = (
    Recorder("Medal", (
        Name(rf"(?:uncapped_|\d{{10}}-)?medaltv(?P<game>.*?){_PACKED}(?:\d{{3}})?(?:[-_].*)?", SAVED),
        Name(rf"medaltv(?P<game>.*?){_DASHED}[ _]{_clock('-')}(?:[-_].*)?", SAVED),
    ), r"medal/(?:clips/)?", joined=True),
    Recorder("NVIDIA App / ShadowPlay", (
        Name(rf"(?P<game>.+?) {_DOTTED} - {_clock('[.]')}\.\d{{1,3}}(?:\.(?P<event>[^.]+))?\.DVR", SAVED),
        Name(rf"(?P<game>.+?) {_DOTTED} - {_clock('[.]')}\.\d{{1,3}}\.(?P<event>[^.]+)", SAVED),
        Name(rf"(?P<game>.+?) {_DOTTED} - {_clock('[.]')}\.\d{{1,3}}", STARTED),
    ), r"nvidia/"),
    Recorder("AMD Adrenalin", (
        Name(rf"(?:(?P<game>.+?)_)?(?:replay|record)_{_AMD_TIME}"),
        Name(rf"(?:(?P<game>.+)_)?{_AMD_TIME}", weak=True),
    ), r"radeon relive/"),
    Recorder("Steam", (
        Name(rf"(?P<game>.+?) - {_DASHED} {_clock('-', r'\d{1,2}')} (?P<half>[AP]M)"),
        Name(r"clip_(?P<ms>\d(?:,\d{3}){4})"),
        Name(r"(?:clip|bg|fg)_\d+_(?P<y>20\d\d)(?P<m>\d\d)(?P<d>\d\d)_(?P<H>\d\d)(?P<M>\d\d)(?P<S>\d\d)"),
    )),
    Recorder("Outplayed", (_OVERWOLF,), r"outplayed/", needs_folder=True),
    Recorder("Insights Capture", (_OVERWOLF,), r"insights capture/", needs_folder=True),
    # Downloads from social sites end in the same kind of number.
    Recorder("Discord Clips", (
        Name(r"(?P<game>.+)_(?P<id>\d{18,19})"),
        Name(rf"(?P<game>.+)_{_UUID}"),
    ), r"discord clips/", needs_folder=True),
    Recorder("SteelSeries Moments", (
        Name(rf"(?P<game>.+?)__{_DASHED}__?{_clock('-')}(?:__.*)?"),
    ), detects_game=False),
    Recorder("Bandicam", (Name(rf"bandicam {_DASHED} {_clock('-')}-\d{{3}}"),)),
    Recorder(OBS, (
        Name(rf"Replay {_DASHED} {_clock('-')}", SAVED, common=True),
        Name(rf"{_DASHED} {_clock('-')}", STARTED, common=True),
    )),
    # The usual name is a window title and a date, which many apps write.
    Recorder("Xbox Game Bar", (
        Name(rf"(?P<game>.+?) {_DASHED} {_clock('-')}"),
    ), r"captures/", needs_folder=True, needs_name=True, detects_game=False),
    # The PC's own date format. Which number is the day depends on its region.
    Recorder("Xbox Game Bar", (
        Name(r"(?P<game>.+?) (?P<a>\d{1,2})_(?P<b>\d{1,2})_(?P<c>\d{4}|\d\d) "
             r"(?P<H>\d{1,2})_(?P<M>\d\d)_(?P<S>\d\d)(?: (?P<half>[AP]M))?"),
    ), detects_game=False),
    Recorder("PlayStation 5", folder=r"create/video clips/"),
    # Readable names that do not say which app wrote them.
    Recorder("", (
        Name(rf"(?P<game>.+)_{_PACKED}", common=True),
        Name(rf"Replay_{_DASHED}_{_clock('-')}", SAVED, common=True),
        Name(rf"(?P<game>\(\d+, ?\d+\) .+?) {_DASHED} {_clock('-')}", common=True),
        Name(rf"(?P<game>.+?)[ _](?P<a>\d{{1,2}})-(?P<b>\d{{1,2}})-(?P<c>20\d\d){_OVERWOLF_CLOCK}", common=True),
        Name(rf"(?P<game>.+)_(?:\d{{18,19}}|{_UUID})", common=True),
    ), detects_game=False),
)

# Folders inside a recorder's library that hold no clips of their own.
_WORKING_FOLDERS = re.compile(
    r"/outplayed/(?:.+/)?(?:temp-capture|tmp)/|/medal/(?:thumbnails|editor)/", re.I)
_SOUND_ONLY = re.compile(r"(medaltv.+)_(?:game|mic|desktop|voice)", re.I)
_REMUXED = {".mkv", ".flv", ".ts"}
_NOT_GAMES = set("""desktop|replay|replays|unknown|base profile|other|others|clip|clips|my clips|shared clips
    |edit|edits|edited|capture|captures|highlight|highlights|recording|recordings|video|videos|my videos|movies
    |export|exports|exported|misc|miscellaneous|download|downloads|new folder|untitled folder|folder|archive|backup
    |old|new|best|best plays|favorites|favourites|funny|media|screenshots|screen recording|screen recordings|temp|tmp
    |google chrome|chrome|microsoft edge|edge|mozilla firefox|firefox|opera|opera gx|brave|safari|vivaldi
    |zoom|zoom meetings|zoom workplace|microsoft teams|teams|skype|slack|discord|spotify|obs studio|obs|vlc media player
    |file explorer|windows explorer|explorer""".replace("\n    ", "").split("|"))
_MONTH_NAME = r"(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*"
_DATE_FOLDER = re.compile(rf"[\d .,-]+|(?:\d{{1,2}} )?{_MONTH_NAME}(?: \d{{1,2}})?,? \d{{4}}|\d{{4}} {_MONTH_NAME}", re.I)
_SESSION = re.compile(r"[ _]\d{1,2}-\d{1,2}-20\d\d[ _]\d{1,2}-\d{1,2}-\d{1,2}(?:-\d+)?$")


@dataclass
class Found:
    """What a clip's own file says about where it came from."""
    recorder: str
    evidence: str
    game: str = ""
    game_evidence: str = ""
    detected: bool = False   # The recorder named the running game.
    guessed: bool = False    # Spaces were put back into a joined name.
    marks: str = ""
    event: str = ""
    microphone: str = ""     # A separate sound file beside the clip.
    recorded: datetime | None = None
    recorded_evidence: str = ""

    def summary(self) -> dict:
        """The parts worth keeping. The name, time and tracks are stored elsewhere."""
        kept = asdict(self)
        for key in ("recorder", "recorded", "recorded_evidence"):
            del kept[key]
        return {key: value for key, value in kept.items() if value or key == "game"}


def _plain(stem):
    """Drop invisible marks, odd spaces and the suffix a second copy gets."""
    text = "".join(" " if unicodedata.category(c) == "Zs" else c
                   for c in stem if unicodedata.category(c) != "Cf")
    return re.sub(r"(?: \(\d+\)| - Copy| copy(?: \d+)?)+$", "", text).strip()


def _above(path):
    """The folders above a clip as text, leaving out the home folder's name."""
    parts = path.parts[:-1]
    if len(parts) > 2 and parts[1].casefold() == "users":
        parts = parts[3:]
    return "/" + "/".join(part.strip("/") for part in parts if part != "/") + "/"


def nearest_folders(path, count=2):
    """The names of the folders right above a clip."""
    return " ".join([part for part in _above(path).split("/") if part][-count:])


def _squash(name):
    return games.key(name).replace(" ", "")


def _known_titles():
    model = games._layouts()
    labels = [str(label) for label in model["labels"]] if model else []
    names = [n for group in games.FAMILIES.values() for n in group]
    return {_squash(n): games.canonical(n) for n in [*names, *games.ALIASES, *games.ALIASES.values(), *labels] if n}


def _separate(name):
    """Return a joined name with its spaces, and whether they were guessed."""
    if known := _known_titles().get(_squash(name)):
        return known, False
    name = re.sub(r"(?<=[a-z])(?<!o)of(the)?(?=[A-Z])", lambda m: " of the" if m[1] else " of", name)
    return re.sub(r"(?<=[a-z])(?=[A-Z0-9])|(?<=\d)(?=[A-Z][a-z])", " ", name), True


def _game(text):
    """A game name as written, or nothing for a placeholder."""
    name = " ".join(re.sub(r"^\(\d+, ?\d+\)", "", text or "").replace("_", " ").split())
    plain = re.sub(r" ?(?:\(\d+\)|\d+)$", "", name)  # "New folder (2)"
    if (games.key(name) in _NOT_GAMES or games.key(plain) in _NOT_GAMES
            or _DATE_FOLDER.fullmatch(name) or re.fullmatch(r"screen \d+|[0-9a-f]{32,64}", name, re.I)):
        return ""
    return name


def _folder_game(below):
    """The game among the folders inside a recorder's own folder, and whether it is a known title.

    The apps make one folder per game. People add their own around and inside them.
    """
    names = [name for part in below.split("/") if (name := _game(_SESSION.sub("", part)))]
    known = _known_titles() if names else {}
    title = next((name for name in reversed(names) if _squash(name) in known), "")
    return (title, True) if title else (names[0] if names else "", False)


def _witness(tags):
    """The time the recorder stamped, only used to choose between readings.

    The file's modified time is not used. Copying or saving again changes it.
    """
    try:
        made = datetime.fromisoformat(tags.get("creation_time", ""))
        return made.astimezone().replace(tzinfo=None) if made.tzinfo else made
    except (TypeError, ValueError, OverflowError):
        return None


def possible(moment):
    """A clip cannot come from the future. A day is left for clocks and time zones."""
    try:
        return moment.astimezone() < datetime.now(timezone.utc) + timedelta(days=1)
    except (ValueError, OverflowError, OSError):
        return False


def _utc(milliseconds):
    return datetime.fromtimestamp(milliseconds / 1000, timezone.utc).astimezone()


def _recorded(part, tags):
    if part.get("id"):  # Discord IDs count milliseconds from the start of 2015.
        made = _utc((int(part["id"]) >> 22) + 1_420_070_400_000)
        return made if made.year >= 2023 else None
    if part.get("ms"):
        return _utc(int(part["ms"].replace(",", "")))
    if not part.get("H"):
        return None
    hour = int(part["H"])
    if part.get("half"):
        if not 1 <= hour <= 12:
            return None
        hour = hour % 12 + (12 if part["half"].upper() == "PM" else 0)
    if part.get("a"):
        a, b, c = (int(part[k]) for k in "abc")
        dates = [(c, a, b), (c, b, a)] if c > 99 else [(2000+a, b, c), (2000+c, a, b), (2000+c, b, a)]
    else:
        dates = [tuple(int(part[k]) for k in "ymd")]
    readings = set()
    for date in dates:
        try:
            readings.add(datetime(*date, hour, int(part["M"]), int(part.get("S") or 0)))
        except ValueError:
            continue
    if len(readings) > 1:
        near = _witness(tags)
        readings = {r for r in readings if near and abs(r - near) < timedelta(days=1.5)}
    return readings.pop() if len(readings) == 1 else None


def _by_name(stem, rows):
    for row in rows:
        for form in row.names:
            if match := re.fullmatch(form.pattern, stem, re.I):
                return row, form, match
    return None, None, None


def _by_folder(above):
    for row in RECORDERS:
        if row.folder and (match := re.search("/" + row.folder, above, re.I)):
            return row, match
    return None, None


def _signed(data):
    """OBS signs the audio tracks of its MP4 and MOV files."""
    return any(str(stream.get("tags", {}).get("handler_name", "")).startswith("OBS Audio Handler")
               for stream in data.get("streams", []))


def identify(path: Path, data: dict) -> Found | None:
    """Combine what the tags, the name and the folder say.

    A name comes before a folder, because clips are moved more often than renamed.
    """
    tags = {k.casefold(): v for k, v in data.get("format", {}).get("tags", {}).items()}
    home, folder = _by_folder(_above(path))
    signed = _signed(data)
    if signed:
        home = folder = None
    row, form, match = _by_name(_plain(path.stem), [
        r for r in RECORDERS if (r.name == OBS if signed else not r.needs_folder or r is home)])
    if home and home.needs_name and row is not home:
        home = folder = None  # Many folders are called Captures.
    if signed:
        owner, evidence = next(r for r in RECORDERS if r.name == OBS), "file tags"
    elif home and (not match or form.common):
        owner, evidence = home, "folder"
    else:
        owner, evidence = row, "file name and folder" if row and row is home else "file name"
    if owner is None:
        return None

    found = Found(owner.name, evidence)
    parts = match.groupdict() if match else {}
    if match:
        found.marks = form.marks if owner is row else ""
        found.event = parts.get("event") or ""
        made = _recorded(parts, tags)
        found.recorded = made if made and possible(made) else None
        found.recorded_evidence = "clip ID" if "id" in parts else "filename"
        found.game = _game(parts.get("game"))
        if found.game and owner.joined:
            found.game, found.guessed = _separate(found.game)
    elif (written := game_from_filename(path.name)) != "Unknown":
        found.game = written
    if found.game:
        found.game_evidence = "filename"
        found.detected = bool(match and owner.detects_game and (owner is home or not form.weak))
    kept, known = _folder_game(_above(path)[folder.end():]) if home and owner is home else ("", False)
    if kept and (not found.game or _squash(kept) == _squash(found.game)):
        # A folder can be anyone's. Alone, only a title Clipvault knows is enough.
        found.detected = owner.detects_game and (known or bool(found.game))
        found.game_evidence = found.game_evidence or "folder"
        found.game, found.guessed = kept, False
    if owner.name == "AMD Adrenalin" and path.with_suffix(".m4a").is_file():
        found.microphone = path.with_suffix(".m4a").name
    return found


def role(text: str) -> str:
    """Names used for tracks by apps other than SteelSeries."""
    text = text.casefold().strip()
    if re.fullmatch(r"all audio|(?:full |audio )?mix|mixed(?: audio)?", text):
        return MIX
    if re.fullmatch(r"(?:desktop|system|pc)(?: (?:audio|sounds?))?", text):
        return "Desktop"
    return ""


def skipped(path: Path) -> bool:
    """Whether a folder scan should pass over this file, which repeats another."""
    if path.name.startswith("._"):  # Finder's notes on a file kept on a Windows drive.
        return True
    above = _above(path)
    if _WORKING_FOLDERS.search(above):
        return True
    if "/radeon relive/" in above.casefold() and path.stem.casefold() == "out":
        return True
    if path.suffix.casefold() in _REMUXED and _remuxed(path):
        return True  # OBS can leave the recording beside the MP4 it made from it.
    return sound_only(path)


def _remuxed(path):
    """Whether a finished MP4 or MOV copy sits beside this recording. It is about the same size."""
    def size(file):
        try:
            return file.stat().st_size
        except OSError:
            return 0
    return max(size(path.with_suffix(suffix)) for suffix in (".mp4", ".mov")) > size(path) / 2


def sound_only(path: Path) -> bool:
    """Medal can save each sound as its own file beside the clip."""
    companion = _SOUND_ONLY.fullmatch(path.stem)
    return bool(companion and path.with_name(companion[1] + path.suffix).is_file())


STEAM_HELP = "In Steam, open each one and use Export Video File, then add the MP4 it saves."


def steam_notice(count: int) -> str:
    kind = "1 Steam recording was" if count == 1 else f"{count} Steam recordings were"
    return f"{kind} not added. {STEAM_HELP}"
