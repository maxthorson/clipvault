//! What the engine sends, read into plain types: Models.swift, plus the
//! folder, job and log records from Folders.swift, Activity.swift and
//! Logs.swift. Every field has a fallback, so an older or newer engine works.
use crate::dates;
use crate::theme::Theme;
use eframe::egui::Color32;
use jiff::{Timestamp, civil::DateTime};
use serde_json::Value;
use std::path::PathBuf;

fn text<'a>(v: &'a Value, key: &str) -> &'a str { v[key].as_str().unwrap_or("") }
fn owned(v: &Value, key: &str) -> String { text(v, key).to_owned() }
fn or(v: &Value, key: &str, other: &str) -> String { v[key].as_str().unwrap_or(other).to_owned() }
fn rows<'a, T: 'a>(v: &'a Value, key: &str, read: impl Fn(&'a Value) -> Option<T> + 'a) -> Vec<T> { list(&v[key], read) }
/// Reads an array, leaving out rows that are not valid.
pub fn list<'a, T: 'a>(v: &'a Value, read: impl Fn(&'a Value) -> Option<T> + 'a) -> Vec<T> {
    v.as_array().into_iter().flatten().filter_map(read).collect()
}
fn trimmed(text: &str, separator: char) -> Vec<String> {
    text.split(separator).map(str::trim).filter(|t| !t.is_empty()).map(Into::into).collect()
}
fn contains(text: &str, part: &str) -> bool { text.to_lowercase().contains(&part.to_lowercase()) }

/// What kind of thing happened, so a timeline can be read at a glance.
/// Checked for colour blindness against both surfaces. Height, the cut in a
/// death bar and the labelled chips carry the same meaning without colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventStyle { Kill, Death, Highlight, Win, Loss, Objective, Driving, Other }

impl EventStyle {
    pub const ALL: [Self; 8] = [Self::Kill, Self::Death, Self::Highlight, Self::Win, Self::Loss, Self::Objective, Self::Driving, Self::Other];

    pub fn new(kind: &str, scope: &str) -> Self {
        let mine = scope != "match";
        match kind.to_lowercase().as_str() {
            "kill" | "knockdown" if mine => Self::Kill,
            "death" if mine => Self::Death,
            "ace" | "team ace" | "clutch" | "team wipe" | "double kill" | "triple kill" | "quad kill" | "penta kill" => Self::Highlight,
            "victory" | "round won" | "first place" | "personal best" => Self::Win,
            "defeat" | "round lost" => Self::Loss,
            "drift" | "near miss" | "timed challenge" | "finish" => Self::Driving,
            k if k.ends_with("planted") || k.ends_with("defused") || k.starts_with("objective") => Self::Objective,
            _ => Self::Other,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Kill => "Your kill", Self::Death => "Your death", Self::Highlight => "Big play", Self::Win => "Win",
            Self::Loss => "Loss", Self::Objective => "Objective", Self::Driving => "Driving", Self::Other => "Other",
        }
    }
    /// Relative to the strip. The taller bar wins when two share a slot.
    pub fn height(self) -> f32 {
        match self {
            Self::Highlight => 1.0, Self::Kill => 0.92, Self::Death => 0.84, Self::Win | Self::Loss => 0.76,
            Self::Driving => 0.68, Self::Objective => 0.6, Self::Other => 0.46,
        }
    }
    pub fn color(self, t: Theme) -> Color32 {
        use crate::theme::Accent::{Amber, Blue, Violet};
        let spare = t.pick(0x129272, 0x33C79E);
        match self {
            Self::Kill => t.accent(),
            Self::Death => t.danger(),
            // Big plays and wins step aside when the accent is close to their colour.
            Self::Highlight => if matches!(t.accent, Violet | Blue) { spare } else { t.pick(0xA955DF, 0x8F70EC) },
            Self::Win => if t.accent == Amber { spare } else { t.pick(0xB08012, 0xE5C226) },
            Self::Loss => t.pick(0x3F487E, 0x99BCF5),
            Self::Objective => t.pick(0x04869C, 0x1393B2),
            Self::Driving => t.pick(0x8F4A0C, 0xEB7C33),
            Self::Other => t.primary(0.5),
        }
    }
    /// The styles a clip uses, in a fixed order, for its legend.
    pub fn used(moments: &[Moment]) -> Vec<Self> {
        Self::ALL.into_iter().filter(|s| moments.iter().any(|m| m.shown() && m.style() == *s)).collect()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Moment { pub start: f64, pub end: f64, pub title: String, pub kind: String, pub scope: String }

impl Moment {
    pub fn read(v: &Value) -> Option<Self> {
        let (start, end, title) = (v["start"].as_f64()?, v["end"].as_f64()?, text(v, "title").trim());
        (!title.is_empty()).then(|| Self {
            start, end: end.max(start), title: title.into(), kind: or(v, "kind", "visual"), scope: owned(v, "scope"),
        })
    }
    pub fn style(&self) -> EventStyle { EventStyle::new(&self.kind, &self.scope) }
    /// Buy phases are kept by the engine but never drawn.
    pub fn shown(&self) -> bool { self.kind != "buy phase" }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Speech { pub start: f64, pub end: f64, pub text: String, pub track: i64, pub channel: String }

impl Speech {
    pub fn read(v: &Value) -> Option<Self> {
        let (start, end, words) = (v["start"].as_f64()?, v["end"].as_f64()?, text(v, "text").trim());
        let track = v["track"].as_i64().unwrap_or(0);
        (!words.is_empty()).then(|| Self {
            start, end: end.max(start), text: words.into(), track, channel: or(v, "channel", &format!("Track {}", track + 1)),
        })
    }
}

/// A named time in a clip: a place, or a marker the recorder saved.
#[derive(Clone, PartialEq, Debug)]
pub struct Bookmark { pub name: String, pub start: f64 }
impl Bookmark {
    fn read(v: &Value) -> Option<Self> {
        let start = v["start"].as_f64().filter(|s| s.is_finite() && *s >= 0.0)?;
        Some(Self { name: v["name"].as_str()?.into(), start })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Fact { pub label: String, pub value: String }

/// One titled group in the clip's Details column.
#[derive(Clone, PartialEq, Debug)]
pub struct PropertyGroup { pub title: String, pub fields: Vec<Fact> }
impl PropertyGroup {
    fn read(v: &Value) -> Option<Self> {
        v["fields"].as_array()?;
        let fields = rows(v, "fields", |f| Some(Fact { label: f["label"].as_str()?.into(), value: f["value"].as_str()?.into() }));
        Some(Self { title: v["title"].as_str()?.into(), fields })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Clip {
    pub id: i64,
    pub title: String,
    pub filename: String,
    pub game: String,
    pub summary: String,
    pub filepath: String,
    pub thumbnail: PathBuf,
    pub duration: f64,
    pub tags: Vec<String>,
    pub transcript: String,
    /// Why the clip has the transcript it has. Empty from an engine that does not say.
    pub transcript_status: String,
    pub speech: Vec<Speech>,
    pub moments: Vec<Moment>,
    pub notable: Vec<String>,
    pub updated_at: String,
    pub match_label: String,
    pub match_start: Option<f64>,
    pub recorded_at: String,
    pub map_name: String,
    pub map_inferred: bool,
    pub property_groups: Vec<PropertyGroup>,
    pub landmarks: Vec<Bookmark>,
    pub recorder_markers: Vec<Bookmark>,
    pub audio_tracks: Vec<String>,
    pub hud_available: Option<bool>,
    pub favorite: bool,
    /// What a card shows, worked out once when the clip arrives.
    pub card: Card,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Card { pub title: String, pub subtitle: String, pub moments: String, pub duration: String, pub recorded: Option<DateTime>, pub kills: usize }

impl Clip {
    /// What to show in place of an empty transcript.
    pub fn missing_transcript(&self) -> (&'static str, &'static str) {
        match self.transcript_status.as_str() {
            "pending" => ("Not transcribed yet", "Scan the library to transcribe this clip."),
            "failed" => ("Transcription failed", "Retry this clip from the Activity page."),
            "partial" => ("Some sound could not be read", "No speech was found in the rest. The Logs page says which track."),
            "no_audio" => ("No sound", "This clip was recorded without audio."),
            _ => ("No speech detected", "No timed speech was found in the indexed audio."),
        }
    }

    pub fn read(v: &Value) -> Option<Self> {
        let id = v["id"].as_i64()?;
        let filename = or(v, "filename", "Untitled clip");
        let generated = text(v, "title").trim();
        let matches: Vec<&str> = v["matched_by"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let match_start = v["match_start"].as_f64();
        let match_label = match (match_start, v["match_title"].as_str()) {
            (Some(s), Some(title)) if s.is_finite() && s >= 0.0 => format!("{title} · {}", dates::clock(s)),
            _ if matches.contains(&"metadata") => "Metadata".into(),
            _ if v["matched_speech"].as_bool() == Some(true) => "Spoken phrase".into(),
            _ if matches.contains(&"keyword") => "Keyword".into(),
            _ if matches.contains(&"semantic") => "Similar meaning".into(),
            _ => String::new(),
        };
        let mut clip = Self {
            id,
            title: if generated.is_empty() { filename.clone() } else { generated.into() },
            filename,
            game: or(v, "game", "Unknown"),
            summary: owned(v, "summary"),
            filepath: owned(v, "filepath"),
            thumbnail: PathBuf::from(text(v, "thumbnail_path")),
            duration: v["duration"].as_f64().unwrap_or(0.0),
            tags: trimmed(text(v, "tags"), ','),
            transcript: owned(v, "transcript"),
            transcript_status: owned(v, "transcript_status"),
            speech: rows(v, "transcript_segments", Speech::read),
            // Lists carry raw events. Only the detail response renames them.
            moments: rows(v, if v["moments"].is_array() { "moments" } else { "events" }, Moment::read),
            notable: trimmed(text(v, "notable"), '|'),
            updated_at: owned(v, "updated_at"),
            match_label,
            match_start,
            recorded_at: owned(v, "recorded_at"),
            map_name: owned(v, "map_name"),
            map_inferred: ["callouts", "minimap", "minimap + callouts", "objective"].contains(&text(v, "map_source")),
            property_groups: rows(v, "detail_sections", PropertyGroup::read),
            landmarks: rows(v, "areas", Bookmark::read),
            recorder_markers: rows(&v["media"], "markers", Bookmark::read),
            audio_tracks: rows(v, "audio_tracks", |t| t.as_str().map(Into::into)),
            hud_available: v["hud_available"].as_bool(),
            favorite: v["favorite"].as_bool().unwrap_or(false),
            card: Card::default(),
        };
        clip.card = Card {
            recorded: dates::recorded(&clip.recorded_at),
            kills: clip.moments.iter().filter(|m| m.kind == "kill" && m.scope == "player").count(),
            moments: clip.moment_summary(),
            duration: clip.duration_label(),
            ..Card::default()
        };
        clip.card.title = clip.display_title();
        clip.card.subtitle = clip.card_subtitle();
        Some(clip)
    }

    pub fn map_label(&self) -> String {
        if self.map_name.is_empty() { return String::new() }
        format!("{}{}", self.map_name, if self.map_inferred { " (inferred)" } else { "" })
    }
    pub fn capture_label(&self) -> String {
        if self.recorded_at.is_empty() { return "Date unknown".into() }
        self.recorded_at.chars().take(19).collect::<String>().replace('T', "  ")
    }

    /// The engine titles a clip with its capture time when it found nothing
    /// better. The card already shows the date, so keep the time of day. It
    /// tells several clips from one evening apart.
    fn display_title(&self) -> String {
        let Some((short, stamp)) = self.title.rsplit_once(" · ") else { return self.title.clone() };
        let pattern = "0000-00-00 00:00:00";
        let is_stamp = stamp.len() == pattern.len()
            && stamp.bytes().zip(pattern.bytes()).all(|(a, b)| if b == b'0' { a.is_ascii_digit() } else { a == b });
        if !is_stamp || short.is_empty() { return self.title.clone() }
        self.card.recorded.map_or(short.into(), |at| format!("{short} at {}", dates::time_of_day(at)))
    }

    /// What happened, in order, with repeats counted.
    fn moment_summary(&self) -> String {
        let mut seen: Vec<(&str, usize)> = vec![];
        for m in self.moments.iter().filter(|m| m.shown()) {
            match seen.iter_mut().find(|s| s.0 == m.title) { Some(s) => s.1 += 1, None => seen.push((&m.title, 1)) }
        }
        seen.iter().take(3).map(|(t, n)| if *n > 1 { format!("{t} ×{n}") } else { (*t).into() }).collect::<Vec<_>>().join(", ")
    }

    /// The game, map and date, leaving out whatever the title already says.
    fn card_subtitle(&self) -> String {
        let game = if self.game == "Unknown" { "" } else { &self.game };
        let mut parts: Vec<String> = [game, &self.map_name].into_iter()
            .filter(|p| !p.is_empty() && !contains(&self.card.title, p)).map(Into::into).collect();
        parts.push(self.card.recorded.map_or("Date unknown".into(), dates::short_day));
        parts.join(" · ")
    }

    pub fn preview(&self) -> String {
        let prefix = format!("{} clip. ", self.game);
        let body = self.summary.strip_prefix(&prefix).unwrap_or(&self.summary);
        let scene = body.split(" Action:").next().unwrap_or(body);
        scene.split(" | ").take(2).collect::<Vec<_>>().join(" · ")
    }

    /// The first thing said that contains the words searched for.
    pub fn matching_passage(&self, query: &str) -> Option<&Speech> {
        let normal = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        let words = normal(query);
        if words.is_empty() { return None }
        self.speech.iter().find(|s| format!(" {} ", normal(&s.text)).contains(&format!(" {words} ")))
    }

    fn duration_label(&self) -> String {
        if self.duration > 0.0 { dates::clock(self.duration.round()) } else { "—:—".into() }
    }

    /// What a screen reader says for the card.
    pub fn spoken(&self) -> String {
        [&self.card.title, &self.card.subtitle, &self.card.moments, &self.match_label].into_iter()
            .filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ")
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Folder { pub id: i64, pub name: String, pub icon: String, pub color: String, pub kind: String, pub group: String, pub clip_count: usize }

impl Folder {
    pub fn read(v: &Value) -> Option<Self> {
        let icon = text(v, "icon");
        Some(Self {
            id: v["id"].as_i64()?,
            name: or(v, "name", "Untitled folder"),
            icon: if icon.is_empty() { "folder".into() } else { icon.into() },
            color: owned(v, "color"),
            kind: or(v, "kind", "manual"),
            group: or(v, "group", "mine"),
            clip_count: v["clip_count"].as_u64().unwrap_or(0) as usize,
        })
    }
    pub fn is_favorites(&self) -> bool { self.kind == "favorites" }
    /// Clips can only be filed by hand into folders that do not fill themselves.
    pub fn accepts_clips(&self) -> bool { self.kind == "manual" }
}

/// A next step the engine suggests, turned into a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EngineAction { RetryClip, OpenClip, DownloadModels, ChooseFolder, Rescan, InstallTesseract, InstallFfmpeg, UnloadModels }

impl EngineAction {
    pub fn read(v: &Value) -> Option<Self> {
        Some(match v.as_str()? {
            "retryClip" => Self::RetryClip, "openClip" => Self::OpenClip, "downloadModels" => Self::DownloadModels,
            "chooseFolder" => Self::ChooseFolder, "rescan" => Self::Rescan, "installTesseract" => Self::InstallTesseract,
            "installFFmpeg" => Self::InstallFfmpeg, "unloadModels" => Self::UnloadModels,
            _ => return None,
        })
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::RetryClip => "Try again", Self::OpenClip => "Open clip", Self::DownloadModels => "Download models",
            Self::ChooseFolder => "Choose folder…", Self::Rescan => "Scan library",
            Self::InstallTesseract | Self::InstallFfmpeg => "Copy install command", Self::UnloadModels => "Unload models",
        }
    }
    /// Clipvault never installs system tools. It hands over the exact command.
    pub fn command(self) -> Option<&'static str> {
        match self {
            Self::InstallTesseract => Some("winget install UB-Mannheim.TesseractOCR"),
            Self::InstallFfmpeg => Some("winget install Gyan.FFmpeg"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JobGroup { Running, Attention, Queued, Done }

#[derive(Clone, PartialEq, Debug)]
pub struct Job {
    pub id: i64, pub clip_id: i64, pub filename: String, pub title: String, pub game: String, pub thumbnail: PathBuf,
    pub state: String, pub error_message: String, pub moment_count: usize, pub seconds: Option<f64>,
    pub finished_at: Option<Timestamp>, pub help: String, pub action: Option<EngineAction>,
}

impl Job {
    pub fn read(v: &Value) -> Option<Self> {
        let (filename, name) = (or(v, "filename", "Unknown clip"), text(v, "title").trim());
        Some(Self {
            id: v["id"].as_i64()?,
            clip_id: v["clip_id"].as_i64().unwrap_or(0),
            title: if name.is_empty() { filename.clone() } else { name.into() },
            filename,
            game: owned(v, "game"),
            thumbnail: PathBuf::from(text(v, "thumbnail_path")),
            state: or(v, "state", "unknown"),
            error_message: owned(v, "error_message"),
            moment_count: v["moment_count"].as_u64().unwrap_or(0) as usize,
            seconds: v["seconds"].as_f64(),
            finished_at: dates::engine(text(v, "finished_at")),
            help: owned(&v["help"], "text"),
            action: EngineAction::read(&v["help"]["action"]),
        })
    }
    pub fn processing(&self) -> bool {
        ["probing", "extracting_frames", "analyzing_vision", "extracting_audio", "transcribing", "synthesizing", "embedding"].contains(&self.state.as_str())
    }
    pub fn group(&self) -> JobGroup {
        match self.state.as_str() {
            _ if self.processing() => JobGroup::Running,
            "complete" => JobGroup::Done,
            "failed_retryable" | "failed_terminal" | "unavailable" | "cancelled" => JobGroup::Attention,
            _ => JobGroup::Queued,
        }
    }
    pub fn can_retry(&self) -> bool { self.group() == JobGroup::Attention }
    pub fn state_label(&self) -> &'static str {
        match self.state.as_str() {
            "probing" => "Reading the file", "extracting_frames" => "Picking frames to watch", "analyzing_vision" => "Watching the video",
            "extracting_audio" => "Separating the audio", "transcribing" => "Listening for speech", "synthesizing" => "Writing the title and tags",
            "embedding" => "Preparing search", "complete" => "Finished", "cancelled" => "Stopped", "unavailable" => "File not available",
            "failed_retryable" | "failed_terminal" => "Did not finish",
            _ => "Waiting",
        }
    }
    pub fn summary(&self, now: Timestamp) -> String {
        if self.group() != JobGroup::Done { return self.state_label().into() }
        let mut parts = vec![self.seconds.map_or("Finished".into(), |s| format!("Finished in {}", dates::spoken(s)))];
        parts.push(if self.moment_count == 0 { "no moments".into() } else { crate::ink::plural(self.moment_count, "moment", "moments") });
        parts.extend(self.finished_at.map(|at| dates::named(at, now)));
        parts.join(" · ")
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Stage { pub key: String, pub label: String, pub state: String, pub seconds: Option<f64>, pub note: String }
#[derive(Clone, PartialEq, Debug)]
pub struct Run { pub started_at: Option<Timestamp>, pub seconds: Option<f64>, pub outcome: String }

/// What happened to one clip, for its sheet in Activity.
#[derive(Clone, PartialEq, Debug)]
pub struct JobActivity { pub stages: Vec<Stage>, pub found: Vec<Fact>, pub models: Vec<Fact>, pub runs: Vec<Run>, pub logs: Vec<LogEntry> }

impl JobActivity {
    pub fn read(v: &Value) -> Self {
        Self {
            stages: rows(v, "stages", |r| {
                let key = r["key"].as_str()?;
                Some(Stage { key: key.into(), label: or(r, "label", key), state: owned(r, "state"), seconds: r["seconds"].as_f64(), note: owned(r, "note") })
            }),
            found: rows(v, "found", |r| Some(Fact { label: r["label"].as_str()?.into(), value: r["value"].as_str().filter(|t| !t.is_empty())?.into() })),
            models: rows(v, "models", |r| Some(Fact { label: r["role"].as_str()?.into(), value: r["name"].as_str()?.into() })),
            runs: rows(v, "runs", |r| Some(Run { started_at: dates::engine(text(r, "started_at")), seconds: r["seconds"].as_f64(), outcome: owned(r, "outcome") })),
            logs: rows(v, "logs", LogEntry::read),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct LogEntry {
    pub id: i64, pub at: Option<Timestamp>, pub level: String, pub source: String, pub message: String, pub detail: String,
    pub clip_id: Option<i64>, pub filename: String, pub action: Option<EngineAction>, pub count: u64,
}

impl LogEntry {
    pub fn read(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_i64()?,
            message: v["message"].as_str().filter(|m| !m.is_empty())?.into(),
            at: dates::engine(text(v, "at")),
            level: or(v, "level", "info"),
            source: or(v, "source", "engine"),
            detail: owned(v, "detail"),
            clip_id: v["clip_id"].as_i64(),
            filename: owned(v, "filename"),
            action: EngineAction::read(&v["action"]),
            count: v["count"].as_u64().unwrap_or(1),
        })
    }
    pub fn source_name(&self) -> &'static str {
        match self.source.as_str() { "models" => "Models", "pipeline" => "Indexing", "media" => "Video and audio", "library" => "Library", _ => "Engine" }
    }
    /// Plain text for pasting into a bug report.
    pub fn copy_text(&self) -> String {
        let at = self.at.map_or(String::new(), |a| a.strftime("%Y-%m-%dT%H:%M:%SZ").to_string());
        let repeats = if self.count > 1 { format!(" (×{})", self.count) } else { String::new() };
        let mut out = format!("{at} [{}] {}: {}{repeats}", self.level, self.source_name(), self.message);
        for line in self.detail.lines().filter(|l| !l.is_empty()) { out += &format!("\n    {line}") }
        out
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct ModelStatus { pub key: String, pub display_name: String, pub repository: String, pub state: String, pub message: String }

impl ModelStatus {
    pub const REQUIRED: [&str; 3] = ["embedding", "transcription", "vision"];
    pub fn read(v: &Value) -> Option<Self> {
        let key = v["key"].as_str()?;
        Some(Self { key: key.into(), display_name: or(v, "display_name", key), repository: owned(v, "repo_id"), state: or(v, "state", "unknown"), message: owned(v, "message") })
    }
    pub fn required(&self) -> bool { Self::REQUIRED.contains(&self.key.as_str()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(title: &str, map: &str, game: &str, recorded: &str) -> Clip {
        Clip::read(&json!({"id": 1, "filename": "clip.mp4", "game": game, "title": title, "map_name": map, "recorded_at": recorded})).unwrap()
    }
    const AT: &str = "2026-01-10T20:07:06-05:00";

    #[test]
    fn capture_time_title_keeps_the_time_of_day() {
        let clip = card("Tin Harbor · 2026-01-10 20:07:06", "", "Tin Harbor", AT);
        assert_eq!(clip.card.title, "Tin Harbor at 8:07\u{202F}PM");
        assert_eq!(clip.card.subtitle, "Jan 10, 2026");
        assert!(!card("Gameplay · 2026-01-10 20:07:06", "", "Unknown", AT).card.subtitle.contains("Unknown"));
        assert_eq!(card("Timed run · 4:20 target", "", "Harrow", AT).card.title, "Timed run · 4:20 target");
    }

    #[test]
    fn subtitle_adds_only_what_the_title_leaves_out() {
        assert_eq!(card("Traded kills, round lost", "Quarry", "Palisade", AT).card.subtitle, "Palisade · Quarry · Jan 10, 2026");
        assert_eq!(card("Died on Quarry", "Quarry", "Palisade", AT).card.subtitle, "Palisade · Jan 10, 2026");
        assert_eq!(card("Died", "", "Palisade", "").card.subtitle, "Palisade · Date unknown");
    }

    #[test]
    fn clips_read_every_field_and_fall_back() {
        let clip = Clip::read(&json!({
            "id": 7, "filename": "ranked-final.mp4", "duration": 125.4, "tags": "clutch,  victory , tactical",
            "transcript_segments": [{"start": 1.25, "end": 2.5, "text": "Hold here.", "track": 0}],
            "moments": [{"start": 8, "end": 11, "title": "Final hold", "kind": "visual"}],
            "map_name": "Snow", "map_source": "callouts", "match_start": 29.5, "match_title": "Clutch",
            "recorded_at": "2026-10-21T22:11:59-04:00", "areas": [{"name": "A Belt", "start": 0.0}],
            "media": {"markers": [{"name": "Clip saved", "start": 38.5}]},
            "detail_sections": [{"title": "Video", "fields": [{"label": "Drops", "value": "0"}]}],
        })).unwrap();
        assert_eq!(clip.card.duration, "2:05");
        assert_eq!(clip.tags, ["clutch", "victory", "tactical"]);
        assert_eq!(clip.speech[0].channel, "Track 1");
        assert_eq!(clip.map_label(), "Snow (inferred)");
        assert_eq!(clip.match_label, "Clutch · 0:29");
        assert_eq!(clip.capture_label(), "2026-10-21  22:11:59");
        assert_eq!((clip.landmarks[0].start, clip.recorder_markers[0].start), (0.0, 38.5));
        assert_eq!(clip.property_groups[0].fields[0].value, "0");
        let bare = Clip::read(&json!({"id": 8})).unwrap();
        assert_eq!((bare.filename.as_str(), bare.card.duration.as_str()), ("Untitled clip", "—:—"));
        assert!(Clip::read(&json!({"filename": "no id"})).is_none());
    }

    #[test]
    fn matching_passage_ignores_quotes_and_punctuation() {
        let clip = Clip::read(&json!({"id": 1, "matched_speech": true, "transcript_segments": [{"start": 4.25, "end": 6, "text": "Find my highlight, reel!"}]})).unwrap();
        assert_eq!(clip.match_label, "Spoken phrase");
        assert_eq!(clip.matching_passage("“Highlight reel”").unwrap().start, 4.25);
        assert!(clip.matching_passage("light reel").is_none() && clip.matching_passage("").is_none());
    }

    #[test]
    fn events_are_coloured_by_what_happened_and_to_whom() {
        for (kind, scope, style) in [
            ("kill", "player", EventStyle::Kill), ("kill", "match", EventStyle::Other), ("death", "player", EventStyle::Death),
            ("clutch", "player", EventStyle::Highlight), ("victory", "match", EventStyle::Win), ("defeat", "match", EventStyle::Loss),
            ("spike planted", "match", EventStyle::Objective), ("near miss", "player", EventStyle::Driving), ("quick match", "match", EventStyle::Other),
        ] { assert_eq!(EventStyle::new(kind, scope), style, "{kind}") }
        let moment = |kind: &str| Moment { start: 0.0, end: 1.0, title: kind.into(), kind: kind.into(), scope: "player".into() };
        assert_eq!(EventStyle::used(&[moment("defeat"), moment("buy phase"), moment("kill"), moment("kill")]), [EventStyle::Kill, EventStyle::Loss]);
    }

    #[test]
    fn two_kills_at_one_time_stay_two_moments() {
        let kill = json!({"kind": "kill", "title": "Kill", "scope": "player", "start": 34.0, "end": 36.0});
        let win = json!({"kind": "victory", "title": "Match victory", "scope": "match", "start": 40.0, "end": 42.0});
        let clip = Clip::read(&json!({"id": 1, "events": [kill, kill, win]})).unwrap();
        assert_eq!((clip.moments.len(), clip.card.kills), (3, 2));
        assert_eq!(clip.card.moments, "Kill ×2, Match victory");
    }

    #[test]
    fn folders_from_an_older_engine_are_ordinary_folders() {
        let folder = Folder::read(&json!({"id": 3, "name": "Best", "clip_count": 2})).unwrap();
        assert!(folder.accepts_clips() && folder.group == "mine" && folder.icon == "folder" && folder.clip_count == 2);
        let auto = Folder::read(&json!({"id": 4, "name": "Wins", "kind": "auto", "group": "moments", "icon": "trophy"})).unwrap();
        assert!(!auto.accepts_clips() && !auto.is_favorites());
    }

    #[test]
    fn jobs_and_logs_read_as_plain_words() {
        let now = dates::engine("2026-12-22T12:00:00Z").unwrap();
        let done = Job::read(&json!({"id": 1, "clip_id": 9, "filename": "a.mp4", "state": "complete", "seconds": 72.4, "moment_count": 1})).unwrap();
        assert_eq!(done.summary(now), "Finished in 1m 12s · 1 moment");
        assert!(!done.can_retry() && done.title == "a.mp4");
        let failed = Job::read(&json!({"id": 2, "state": "failed_retryable", "help": {"text": "Reconnect the drive, then try again.", "action": "retryClip"}})).unwrap();
        assert!(failed.can_retry() && failed.action == Some(EngineAction::RetryClip));
        assert_eq!(Job::read(&json!({"id": 3, "state": "complete"})).unwrap().summary(now), "Finished · no moments");
        let entry = LogEntry::read(&json!({"id": 5, "level": "warning", "source": "models", "message": "Slow answer.", "detail": "12 s\n300 tokens", "count": 3, "action": "somethingNew"})).unwrap();
        assert!(entry.action.is_none());
        assert!(entry.copy_text().ends_with("[warning] Models: Slow answer. (×3)\n    12 s\n    300 tokens"));
        assert!(LogEntry::read(&json!({"id": 6, "message": ""})).is_none());
    }
}
