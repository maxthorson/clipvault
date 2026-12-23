//! `recorders.py`: what the names, folders and tags of recording apps say.

use std::path::Path;

use chrono::{DateTime, FixedOffset, NaiveDateTime};
use cv_core::{Json, Object};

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

/// Python's datetime: local clock time from a name, or an instant from a tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    Local(NaiveDateTime),
    Zoned(DateTime<FixedOffset>),
}

impl Found {
    /// The parts worth keeping. The name, time and tracks are stored elsewhere.
    pub fn summary(&self) -> Object {
        todo!()
    }
}

/// The name of a track that holds every sound. The pipeline leaves it out of transcripts.
pub const MIX: &str = "Mix";
pub const STEAM_HELP: &str = "In Steam, open each one and use Export Video File, then add the MP4 it saves.";

/// `data` is what ffprobe printed.
pub fn identify(path: &Path, data: &Json) -> Option<Found> {
    todo!()
}

/// What a track holds, from the names apps other than SteelSeries use. "" if unknown.
pub fn role(text: &str) -> String {
    todo!()
}

/// Whether a folder scan should pass over this file, which repeats another.
pub fn skipped(path: &Path) -> bool {
    todo!()
}

/// Whether the file only holds the sound of the clip beside it.
pub fn sound_only(path: &Path) -> bool {
    todo!()
}

/// A clip cannot come from the future. A day is left for clocks and time zones.
pub fn possible(moment: &Moment) -> bool {
    todo!()
}

pub fn steam_notice(count: usize) -> String {
    todo!()
}
