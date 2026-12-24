//! `recorders.py`: what the names, folders and tags of recording apps say.
//!
//! Each recorder is one row in RECORDERS. A row only holds layouts described in
//! docs/RECORDERS.md, and every answer names the evidence behind it. A file that
//! matches nothing returns None and is read the way it always was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use cv_core::{Json, Object, pytext};
use cv_rules::{games, synthesis::game_from_filename};
use regex::{Captures, Regex, RegexBuilder};
use unicode_general_category::{GeneralCategory, get_general_category};

pub use crate::moment::Moment;
use crate::paths;

/// What a clip's own file says about where it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub recorder: String,
    pub evidence: String,
    pub game: String,
    pub game_evidence: String,
    /// The recorder named the running game.
    pub detected: bool,
    /// Spaces were put back into a joined name.
    pub guessed: bool,
    pub marks: String,
    pub event: String,
    /// A separate sound file beside the clip.
    pub microphone: String,
    pub recorded: Option<Moment>,
    pub recorded_evidence: String,
}

impl Found {
    /// The parts worth keeping. The name, time and tracks are stored elsewhere.
    pub fn summary(&self) -> Object {
        let kept: [(&str, Json); 8] = [
            ("evidence", self.evidence.as_str().into()),
            ("game", self.game.as_str().into()),
            ("game_evidence", self.game_evidence.as_str().into()),
            ("detected", self.detected.into()),
            ("guessed", self.guessed.into()),
            ("marks", self.marks.as_str().into()),
            ("event", self.event.as_str().into()),
            ("microphone", self.microphone.as_str().into()),
        ];
        let kept = kept.into_iter().filter(|(key, value)| *key == "game" || pytext::truthy(value));
        kept.map(|(key, value)| (key.to_string(), value)).collect()
    }
}

/// The name of a track that holds every sound. The pipeline leaves it out of transcripts.
pub const MIX: &str = "Mix";
pub const STEAM_HELP: &str = "In Steam, open each one and use Export Video File, then add the MP4 it saves.";
const OBS: &str = "OBS Studio";

// Which end of the clip its file name times.
const SAVED: &str = "end";
const STARTED: &str = "start";

struct Name {
    pattern: Regex,
    marks: &'static str,
    /// Several apps write this name, so a known folder decides.
    common: bool,
    /// Other files are named like this, so the game needs support.
    weak: bool,
}

struct Recorder {
    name: &'static str,
    names: Vec<Name>,
    /// The app's own folder. Folders below it may name the game.
    folder: Option<Regex>,
    /// The name alone is too common to identify the app.
    needs_folder: bool,
    /// So is the folder alone.
    needs_name: bool,
    /// The app names the running game, not a window or a scene.
    detects_game: bool,
    /// Game names are written without spaces.
    joined: bool,
}

/// `re.I`
fn pattern(text: &str) -> Regex {
    RegexBuilder::new(text).case_insensitive(true).build().expect("a valid pattern")
}

/// `re.fullmatch(..., re.I)`
fn whole(text: &str) -> Regex {
    pattern(&format!(r"\A(?:{text})\z"))
}

fn name(text: impl AsRef<str>) -> Name {
    Name { pattern: whole(text.as_ref()), marks: "", common: false, weak: false }
}

fn marked(text: impl AsRef<str>, marks: &'static str) -> Name {
    Name { marks, ..name(text) }
}

fn common(text: impl AsRef<str>, marks: &'static str) -> Name {
    Name { marks, common: true, ..name(text) }
}

fn recorder(name: &'static str, folder: &str, names: Vec<Name>) -> Recorder {
    let folder = (!folder.is_empty()).then(|| pattern(&format!("/{folder}")));
    Recorder { name, names, folder, needs_folder: false, needs_name: false, detects_game: true, joined: false }
}

static RECORDERS: LazyLock<Vec<Recorder>> = LazyLock::new(|| {
    let dashed = r"(?P<y>20\d\d)-(?P<m>\d\d)-(?P<d>\d\d)";
    let dotted = r"(?P<y>20\d\d)\.(?P<m>\d\d)\.(?P<d>\d\d)";
    let packed = concat!(
        r"(?P<y>20\d\d)(?P<m>0[1-9]|1[0-2])(?P<d>0[1-9]|[12]\d|3[01])",
        r"(?P<H>[01]\d|2[0-3])(?P<M>[0-5]\d)(?P<S>[0-5]\d)"
    );
    let clock = r"(?P<H>\d\d)-(?P<M>\d\d)-(?P<S>\d\d)";
    let nvidia = format!(r"(?P<game>.+?) {dotted} - (?P<H>\d\d)[.](?P<M>\d\d)[.](?P<S>\d\d)\.\d{{1,3}}");
    let amd = format!(r"{dotted}-(?P<H>\d\d)\.(?P<M>\d\d)(?:\.(?P<S>\d\d))?(?:_\d+)?");
    let overwolf_clock = r"[ _](?P<H>\d{1,2})-(?P<M>\d{1,2})-(?P<S>\d{1,2})-\d{1,3}(?:_\d+)?";
    let overwolf = format!(
        r"(?P<game>.+?)[ _](?P<m>0?[1-9]|1[0-2])-(?P<d>0?[1-9]|[12]\d|3[01])-(?P<y>20\d\d){overwolf_clock}"
    );
    let uuid = r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}";
    vec![
        Recorder {
            joined: true,
            ..recorder(
                "Medal",
                r"medal/(?:clips/)?",
                vec![
                    marked(
                        format!(r"(?:uncapped_|\d{{10}}-)?medaltv(?P<game>.*?){packed}(?:\d{{3}})?(?:[-_].*)?"),
                        SAVED,
                    ),
                    marked(format!(r"medaltv(?P<game>.*?){dashed}[ _]{clock}(?:[-_].*)?"), SAVED),
                ],
            )
        },
        recorder(
            "NVIDIA App / ShadowPlay",
            r"nvidia/",
            vec![
                marked(format!(r"{nvidia}(?:\.(?P<event>[^.]+))?\.DVR"), SAVED),
                marked(format!(r"{nvidia}\.(?P<event>[^.]+)"), SAVED),
                marked(&nvidia, STARTED),
            ],
        ),
        recorder(
            "AMD Adrenalin",
            r"radeon relive/",
            vec![
                name(format!(r"(?:(?P<game>.+?)_)?(?:replay|record)_{amd}")),
                Name { weak: true, ..name(format!(r"(?:(?P<game>.+)_)?{amd}")) },
            ],
        ),
        recorder(
            "Steam",
            "",
            vec![
                name(format!(
                    r"(?P<game>.+?) - {dashed} (?P<H>\d{{1,2}})-(?P<M>\d\d)-(?P<S>\d\d) (?P<half>[AP]M)"
                )),
                name(r"clip_(?P<ms>\d(?:,\d{3}){4})"),
                name(r"(?:clip|bg|fg)_\d+_(?P<y>20\d\d)(?P<m>\d\d)(?P<d>\d\d)_(?P<H>\d\d)(?P<M>\d\d)(?P<S>\d\d)"),
            ],
        ),
        Recorder { needs_folder: true, ..recorder("Outplayed", r"outplayed/", vec![name(&overwolf)]) },
        Recorder { needs_folder: true, ..recorder("Insights Capture", r"insights capture/", vec![name(&overwolf)]) },
        // Downloads from social sites end in the same kind of number.
        Recorder {
            needs_folder: true,
            ..recorder(
                "Discord Clips",
                r"discord clips/",
                vec![name(r"(?P<game>.+)_(?P<id>\d{18,19})"), name(format!(r"(?P<game>.+)_{uuid}"))],
            )
        },
        Recorder {
            detects_game: false,
            ..recorder("SteelSeries Moments", "", vec![name(format!(r"(?P<game>.+?)__{dashed}__?{clock}(?:__.*)?"))])
        },
        recorder("Bandicam", "", vec![name(format!(r"bandicam {dashed} {clock}-\d{{3}}"))]),
        recorder(
            OBS,
            "",
            vec![common(format!(r"Replay {dashed} {clock}"), SAVED), common(format!(r"{dashed} {clock}"), STARTED)],
        ),
        // The usual name is a window title and a date, which many apps write.
        Recorder {
            needs_folder: true,
            needs_name: true,
            detects_game: false,
            ..recorder("Xbox Game Bar", r"captures/", vec![name(format!(r"(?P<game>.+?) {dashed} {clock}"))])
        },
        // The PC's own date format. Which number is the day depends on its region.
        Recorder {
            detects_game: false,
            ..recorder(
                "Xbox Game Bar",
                "",
                vec![name(concat!(
                    r"(?P<game>.+?) (?P<a>\d{1,2})_(?P<b>\d{1,2})_(?P<c>\d{4}|\d\d) ",
                    r"(?P<H>\d{1,2})_(?P<M>\d\d)_(?P<S>\d\d)(?: (?P<half>[AP]M))?"
                ))],
            )
        },
        recorder("PlayStation 5", r"create/video clips/", vec![]),
        // Readable names that do not say which app wrote them.
        Recorder {
            detects_game: false,
            ..recorder(
                "",
                "",
                vec![
                    common(format!(r"(?P<game>.+)_{packed}"), ""),
                    common(format!(r"Replay_{dashed}_{clock}"), SAVED),
                    common(format!(r"(?P<game>\(\d+, ?\d+\) .+?) {dashed} {clock}"), ""),
                    common(
                        format!(r"(?P<game>.+?)[ _](?P<a>\d{{1,2}})-(?P<b>\d{{1,2}})-(?P<c>20\d\d){overwolf_clock}"),
                        "",
                    ),
                    common(format!(r"(?P<game>.+)_(?:\d{{18,19}}|{uuid})"), ""),
                ],
            )
        },
    ]
});

/// Folders inside a recorder's library that hold no clips of their own.
static WORKING_FOLDERS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"/outplayed/(?:.+/)?(?:temp-capture|tmp)/|/medal/(?:thumbnails|editor)/"));
static SOUND_ONLY: LazyLock<Regex> = LazyLock::new(|| whole(r"(medaltv.+)_(?:game|mic|desktop|voice)"));
static DATE_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    let month = r"(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*";
    whole(&format!(r"[\d .,-]+|(?:\d{{1,2}} )?{month}(?: \d{{1,2}})?,? \d{{4}}|\d{{4}} {month}"))
});
static SESSION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"[ _]\d{1,2}-\d{1,2}-20\d\d[ _]\d{1,2}-\d{1,2}-\d{1,2}(?:-\d+)?$"));
const REMUXED: [&str; 3] = [".mkv", ".flv", ".ts"];
const NOT_GAMES: &[&str] = &[
    "archive",
    "backup",
    "base profile",
    "best",
    "best plays",
    "brave",
    "capture",
    "captures",
    "chrome",
    "clip",
    "clips",
    "desktop",
    "discord",
    "download",
    "downloads",
    "edge",
    "edit",
    "edited",
    "edits",
    "explorer",
    "export",
    "exported",
    "exports",
    "favorites",
    "favourites",
    "file explorer",
    "firefox",
    "folder",
    "funny",
    "google chrome",
    "highlight",
    "highlights",
    "media",
    "microsoft edge",
    "microsoft teams",
    "misc",
    "miscellaneous",
    "movies",
    "mozilla firefox",
    "my clips",
    "my videos",
    "new",
    "new folder",
    "obs",
    "obs studio",
    "old",
    "opera",
    "opera gx",
    "other",
    "others",
    "recording",
    "recordings",
    "replay",
    "replays",
    "safari",
    "screen recording",
    "screen recordings",
    "screenshots",
    "shared clips",
    "skype",
    "slack",
    "spotify",
    "teams",
    "temp",
    "tmp",
    "unknown",
    "untitled folder",
    "video",
    "videos",
    "vivaldi",
    "vlc media player",
    "windows explorer",
    "zoom",
    "zoom meetings",
    "zoom workplace",
];

/// Drops invisible marks, odd spaces and the suffix a second copy gets.
fn plain(stem: &str) -> String {
    static COPY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?: \(\d+\)| - Copy| copy(?: \d+)?)+$").expect("a valid pattern"));
    let text: String = stem
        .chars()
        .filter_map(|c| match get_general_category(c) {
            GeneralCategory::SpaceSeparator => Some(' '),
            GeneralCategory::Format => None,
            _ => Some(c),
        })
        .collect();
    pytext::strip(&COPY.replace(&text, "")).to_string()
}

/// The folders above a clip as text, leaving out the drive and the home folder's name.
fn above(path: &Path) -> String {
    let mut parts = paths::parts(path);
    parts.pop();
    if parts.len() > 2 && pytext::casefold(&parts[1]) == "users" {
        parts.drain(..3);
    }
    parts.retain(|part| part != "/");
    format!("/{}/", parts.join("/"))
}

/// The names of the two folders right above a clip.
pub fn nearest_folders(path: &Path) -> String {
    let above = above(path);
    let parts: Vec<&str> = above.split('/').filter(|part| !part.is_empty()).collect();
    parts[parts.len().saturating_sub(2)..].join(" ")
}

fn squash(name: &str) -> String {
    games::key(name).replace(' ', "")
}

/// Every title Clipvault knows, by its name without spaces.
static KNOWN: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let families = games::FAMILIES.iter().flat_map(|(_, names)| *names);
    let aliases = games::aliases().map(|(key, _)| key).chain(games::aliases().map(|(_, title)| title));
    let names = families.chain(aliases).chain(games::LAYOUT_TITLES).filter(|name| !name.is_empty());
    names.map(|name| (squash(name), games::canonical(name))).collect()
});

/// Returns a joined name with its spaces, and whether they were guessed.
fn separate(name: &str) -> (String, bool) {
    static OF: LazyLock<fancy_regex::Regex> =
        LazyLock::new(|| fancy_regex::Regex::new(r"(?<=[a-z])(?<!o)of(the)?(?=[A-Z])").expect("a valid pattern"));
    static EDGE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy_regex::Regex::new(r"(?<=[a-z])(?=[A-Z0-9])|(?<=\d)(?=[A-Z][a-z])").expect("a valid pattern")
    });
    if let Some(known) = KNOWN.get(&squash(name)).filter(|title| !title.is_empty()) {
        return (known.clone(), false);
    }
    let name = OF.replace_all(name, |found: &fancy_regex::Captures<'_, str>| {
        if found.get(1).is_some() { " of the" } else { " of" }
    });
    (EDGE.replace_all(&name, " ").into_owned(), true)
}

/// A game name as written, or nothing for a placeholder.
fn game(text: &str) -> String {
    static SIZE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\(\d+, ?\d+\)"));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r" ?(?:\(\d+\)|\d+)$"));
    static SCREEN: LazyLock<Regex> = LazyLock::new(|| whole(r"screen \d+|[0-9a-f]{32,64}"));
    let name = pytext::squeeze(&SIZE.replace(text, "").replace('_', " "));
    let plain = NUMBER.replace(&name, ""); // "New folder (2)"
    let placeholder = |name: &str| NOT_GAMES.contains(&games::key(name).as_str());
    if placeholder(&name) || placeholder(&plain) || DATE_FOLDER.is_match(&name) || SCREEN.is_match(&name) {
        return String::new();
    }
    name
}

/// The game among the folders inside a recorder's own folder, and whether it is a known title.
///
/// The apps make one folder per game. People add their own around and inside them.
fn folder_game(below: &str) -> (String, bool) {
    let mut names: Vec<String> =
        below.split('/').map(|part| game(&SESSION.replace(part, ""))).filter(|name| !name.is_empty()).collect();
    match names.iter().rposition(|name| KNOWN.contains_key(&squash(name))) {
        Some(index) => (names.swap_remove(index), true),
        None if names.is_empty() => (String::new(), false),
        None => (names.swap_remove(0), false),
    }
}

/// The time the recorder stamped, only used to choose between readings.
///
/// The file's modified time is not used. Copying or saving again changes it.
fn witness(tags: &Object) -> Option<NaiveDateTime> {
    match Moment::parse(tags.get("creation_time")?.as_str()?)? {
        Moment::Local(at) => Some(at),
        zoned => Some(zoned.local().naive_local()),
    }
}

/// A clip cannot come from the future. A day is left for clocks and time zones.
pub fn possible(moment: &Moment) -> bool {
    moment.local() < Utc::now() + Duration::days(1)
}

fn instant(milliseconds: i64) -> Option<Moment> {
    Local.timestamp_millis_opt(milliseconds).single().map(|at| Moment::Zoned(at.fixed_offset()))
}

fn recorded(part: &Captures, tags: &Object) -> Option<Moment> {
    let text = |key: &str| part.name(key).map(|found| found.as_str());
    let number = |key: &str| text(key).and_then(pytext::int);
    if let Some(id) = number("id") {
        // Discord IDs count milliseconds from the start of 2015.
        let made = instant((id >> 22) + 1_420_070_400_000)?;
        return (made.local().year() >= 2023).then_some(made);
    }
    if let Some(milliseconds) = text("ms") {
        return instant(pytext::int(&milliseconds.replace(',', ""))?);
    }
    let mut hour = number("H")?;
    if let Some(half) = text("half") {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + if half.eq_ignore_ascii_case("PM") { 12 } else { 0 };
    }
    let dates = match (number("a"), number("b"), number("c")) {
        (Some(a), Some(b), Some(c)) if c > 99 => vec![(c, a, b), (c, b, a)],
        (Some(a), Some(b), Some(c)) => vec![(2000 + a, b, c), (2000 + c, a, b), (2000 + c, b, a)],
        _ => vec![(number("y")?, number("m")?, number("d")?)],
    };
    let (minute, second) = (number("M")?, number("S").unwrap_or(0));
    let readings = dates.into_iter().filter_map(|(year, month, day)| {
        NaiveDate::from_ymd_opt(year as i32, month as u32, day as u32)?.and_hms_opt(
            hour as u32,
            minute as u32,
            second as u32,
        )
    });
    let mut readings = pytext::unique(readings);
    if readings.len() > 1 {
        let near = witness(tags);
        readings.retain(|at| near.is_some_and(|near| (*at - near).abs() < Duration::hours(36)));
    }
    match readings[..] {
        [only] => Some(Moment::Local(only)),
        _ => None,
    }
}

/// OBS signs the audio tracks of its MP4 and MOV files.
fn signed(data: &Json) -> bool {
    let streams = data["streams"].as_array().map(Vec::as_slice).unwrap_or_default();
    streams.iter().any(|stream| pytext::str(&stream["tags"]["handler_name"]).starts_with("OBS Audio Handler"))
}

/// The tags of the file itself, with lower case names.
pub(crate) fn tags(data: &Json) -> Object {
    let tags = data["format"]["tags"].as_object();
    tags.into_iter().flatten().map(|(key, value)| (pytext::casefold(key), value.clone())).collect()
}

/// `data` is what ffprobe printed.
///
/// A name comes before a folder, because clips are moved more often than renamed.
pub fn identify(path: &Path, data: &Json) -> Option<Found> {
    let tags = tags(data);
    let (stem, _) = paths::split(path);
    let above = above(path);
    let signed = signed(data);
    // The recorder whose folder this is, and where the folders inside it begin.
    let mut home = RECORDERS.iter().enumerate().find_map(|(index, row)| {
        row.folder.as_ref().filter(|_| !signed)?.find(&above).map(|found| (index, found.end()))
    });
    let at_home = |home: Option<(usize, usize)>, index: usize| home.is_some_and(|(owner, _)| owner == index);

    let plain = plain(&stem);
    let named = RECORDERS
        .iter()
        .enumerate()
        .filter(|(index, row)| if signed { row.name == OBS } else { !row.needs_folder || at_home(home, *index) })
        .find_map(|(index, row)| row.names.iter().find_map(|form| Some((index, form, form.pattern.captures(&plain)?))));
    let row = named.as_ref().map(|(index, ..)| *index);
    if home.is_some_and(|(index, _)| RECORDERS[index].needs_name && row != Some(index)) {
        home = None; // Many folders are called Captures.
    }
    let (owner, evidence) = match home {
        _ if signed => (RECORDERS.iter().position(|row| row.name == OBS)?, "file tags"),
        Some((index, _)) if named.as_ref().is_none_or(|(_, form, _)| form.common) => (index, "folder"),
        _ => (row?, if at_home(home, row?) { "file name and folder" } else { "file name" }),
    };
    let recorder = &RECORDERS[owner];

    let mut found = Found { recorder: recorder.name.into(), evidence: evidence.into(), ..Found::default() };
    if let Some((index, form, part)) = &named {
        let text = |key: &str| part.name(key).map_or("", |found| found.as_str());
        if *index == owner {
            found.marks = form.marks.into();
        }
        found.event = text("event").into();
        found.recorded = recorded(part, &tags).filter(possible);
        let by_id = form.pattern.capture_names().flatten().any(|name| name == "id");
        found.recorded_evidence = if by_id { "clip ID" } else { "filename" }.into();
        found.game = game(text("game"));
        if !found.game.is_empty() && recorder.joined {
            (found.game, found.guessed) = separate(&found.game);
        }
    } else {
        let written = game_from_filename(&paths::name(path));
        if written != "Unknown" {
            found.game = written;
        }
    }
    if !found.game.is_empty() {
        found.game_evidence = "filename".into();
        found.detected = named
            .as_ref()
            .is_some_and(|(_, form, _)| recorder.detects_game && (at_home(home, owner) || !form.weak));
    }
    let (kept, known) = match home {
        Some((index, end)) if index == owner => folder_game(&above[end..]),
        _ => (String::new(), false),
    };
    if !kept.is_empty() && (found.game.is_empty() || squash(&kept) == squash(&found.game)) {
        // A folder can be anyone's. Alone, only a title Clipvault knows is enough.
        found.detected = recorder.detects_game && (known || !found.game.is_empty());
        if found.game_evidence.is_empty() {
            found.game_evidence = "folder".into();
        }
        (found.game, found.guessed) = (kept, false);
    }
    if recorder.name == "AMD Adrenalin" && path.with_extension("m4a").is_file() {
        found.microphone = format!("{stem}.m4a");
    }
    Some(found)
}

/// What a track holds, from the names apps other than SteelSeries use. "" if unknown.
pub fn role(text: &str) -> String {
    static ALL: LazyLock<Regex> = LazyLock::new(|| whole(r"all audio|(?:full |audio )?mix|mixed(?: audio)?"));
    static DESKTOP: LazyLock<Regex> = LazyLock::new(|| whole(r"(?:desktop|system|pc)(?: (?:audio|sounds?))?"));
    let text = pytext::casefold(text);
    match pytext::strip(&text) {
        text if ALL.is_match(text) => MIX,
        text if DESKTOP.is_match(text) => "Desktop",
        _ => "",
    }
    .into()
}

/// Whether a folder scan should pass over this file, which repeats another.
pub fn skipped(path: &Path) -> bool {
    if paths::name(path).starts_with("._") {
        return true; // Finder's notes on a file kept on a Windows drive.
    }
    let above = above(path);
    let (stem, suffix) = paths::split(path);
    WORKING_FOLDERS.is_match(&above)
        || (pytext::casefold(&above).contains("/radeon relive/") && pytext::casefold(&stem) == "out")
        // OBS can leave the recording beside the MP4 it made from it.
        || (REMUXED.contains(&suffix.to_lowercase().as_str()) && remuxed(path))
        || sound_only(path)
}

/// Whether a finished MP4 or MOV copy sits beside this recording. It is about the same size.
fn remuxed(path: &Path) -> bool {
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |data| data.len());
    size(&path.with_extension("mp4")).max(size(&path.with_extension("mov"))) as f64 > size(path) as f64 / 2.0
}

/// Whether the file only holds the sound of the clip beside it. Medal can save one for each sound.
pub fn sound_only(path: &Path) -> bool {
    let (stem, suffix) = paths::split(path);
    let clip = SOUND_ONLY.captures(&stem).map(|found| path.with_file_name(format!("{}{suffix}", &found[1])));
    clip.is_some_and(|clip| clip.is_file())
}

pub fn steam_notice(count: usize) -> String {
    let kind =
        if count == 1 { "1 Steam recording was".into() } else { format!("{count} Steam recordings were") };
    format!("{kind} not added. {STEAM_HELP}")
}

/// Where recording apps keep clips on Windows unless told otherwise: (app, folder) for each
/// folder that exists and holds a video. `videos` is the person's Videos folder, wherever it
/// was moved to, and `drives` are the roots of the fixed drives.
///
/// OBS writes into Videos itself, which holds everything else too, so it is left out.
/// The app offers these unticked. Nothing is scanned until the person picks one.
pub fn default_folders(videos: &Path, drives: &[PathBuf]) -> Vec<(&'static str, PathBuf)> {
    let known: [(&str, &[&str]); 7] = [
        ("SteelSeries Moments", &["SteelSeries Moments"]),
        ("NVIDIA App / ShadowPlay", &["NVIDIA"]),
        ("AMD Adrenalin", &["Radeon ReLive"]),
        ("Xbox Game Bar", &["Captures"]),
        ("Outplayed", &["Overwolf", "Outplayed"]),
        ("Insights Capture", &["Insights Capture"]),
        ("Discord Clips", &["Discord Clips"]),
    ];
    let below = |root: &Path, names: &[&str]| names.iter().fold(root.to_path_buf(), |path, name| path.join(name));
    let mut found: Vec<_> = known.iter().map(|(app, names)| (*app, below(videos, names))).collect();
    found.extend(drives.iter().map(|drive| ("Medal", below(drive, &["Medal", "Clips"]))));
    found.retain(|(_, folder)| crate::discovery::holds_video(folder));
    found
}

/// `default_folders` for this PC.
#[cfg(windows)]
pub fn installed_folders() -> Vec<(&'static str, PathBuf)> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    use windows::core::HSTRING;
    const FIXED: u32 = 3; // DRIVE_FIXED

    // SAFETY: the path is a string Windows allocated for this call, and it is freed once.
    let videos = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok().and_then(|text| {
            let path = text.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(text.0.cast()));
            path
        })
    };
    // SAFETY: both calls only read their argument.
    let present = unsafe { GetLogicalDrives() };
    let drives: Vec<PathBuf> = (0..26u8)
        .filter(|index| present >> index & 1 == 1)
        .map(|index| format!("{}:\\", char::from(b'A' + index)))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root)) } == FIXED)
        .map(PathBuf::from)
        .collect();
    videos.map(|videos| default_folders(&videos, &drives)).unwrap_or_default()
}
