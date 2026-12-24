//! `speech.py`: turns what the speech model hears on each track into one clip's transcript.
//!
//! Losing something a person said is worse than keeping a little noise, so text is only
//! left out when it has no words, or when the model itself doubted that anyone spoke.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use cv_core::{Json, Object, Result, Transcript, pytext};
use serde_json::json;

use crate::recorders;

pub const LANGUAGE: &str = "en";
pub const VERSION: &str = "speech-v2:en";
/// Transcripts from before versions. They stand unless `usable` finds a known fault.
pub const EARLIER: &str = "";

const SEPARATE: [&str; 4] = ["Game", "Mic", "Chat", "Desktop"];
/// What Whisper writes for silence and hum. People say these too, so the phrase alone
/// decides nothing. Above 0.6 Whisper itself calls a part silent, unless it was sure of the
/// words. The second limit covers those it was not sure of. Neither is calibrated on clips.
const INVENTED: [&str; 8] = [
    "thank you",
    "thank you so much",
    "thank you very much",
    "thanks for watching",
    "thank you for watching",
    "please subscribe",
    "bye",
    "you",
];
const NO_SPEECH: f64 = 0.6;
const UNSURE: f64 = -0.5;

/// Some words and when they were said, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Why a track gave less sound than its file promised.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    /// The file says nothing is wrong. The track holds no sound.
    Silent,
    /// Nothing could be read.
    Unread,
    /// Only the first part could be read.
    Partial,
}

/// The tracks with nothing to hear, or less than the file promised.
pub type Troubles = BTreeMap<usize, Trouble>;

/// What one track says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub text: String,
    pub segments: Vec<Segment>,
}

pub fn has_words(text: &str) -> bool {
    text.chars().any(|c| pytext::is_alnum(c.encode_utf8(&mut [0; 4])))
}

/// A stored text, whatever its type.
fn said(value: Option<&Json>) -> String {
    value.filter(|value| pytext::truthy(value)).map_or_else(String::new, pytext::str)
}

fn number(value: Option<&Json>) -> Option<f64> {
    let value = match value? {
        Json::Bool(value) => f64::from(u8::from(*value)),
        Json::String(text) => pytext::strip(text).parse().ok()?,
        value => value.as_f64()?,
    };
    value.is_finite().then_some(value)
}

fn invented(segment: &Object, text: &str) -> bool {
    let silent = number(segment.get("no_speech_prob")).is_some_and(|silent| silent > NO_SPEECH);
    let unsure = number(segment.get("avg_logprob")).is_some_and(|sure| sure < UNSURE);
    silent && unsure && INVENTED.contains(&words(text).join(" ").as_str())
}

/// Segments with text and usable times, and how many parts were noise.
pub fn clean(transcript: &Transcript, duration: f64) -> (Heard, usize) {
    let (mut kept, mut noise, mut last) = (vec![], 0, 0.0);
    for value in transcript.segments.iter().filter_map(Json::as_object) {
        let text = value.get("text").map_or_else(String::new, pytext::str);
        let text = pytext::strip(&text);
        if text.is_empty() {
            continue;
        }
        if !has_words(text) || invented(value, text) {
            noise += 1;
            continue;
        }
        // Words without a usable time are still words. They follow the previous ones.
        let start = match value.get("start") {
            None => 0.0,
            start => number(start).map_or(last, |start| start.max(0.0)),
        };
        last = number(value.get("end")).unwrap_or(start).max(start);
        kept.push(Segment { start, end: last, text: text.into() });
    }
    let mut said = pytext::strip(&transcript.text).to_string();
    if noise > 0 || !has_words(&said) {
        said = joined(&kept);
    } else if kept.is_empty() {
        kept.push(Segment { start: 0.0, end: duration.max(0.0), text: said.clone() });
    }
    (Heard { text: said, segments: kept }, noise)
}

fn joined(segments: &[Segment]) -> String {
    segments.iter().map(|segment| segment.text.as_str()).collect::<Vec<_>>().join(" ")
}

fn words(text: &str) -> Vec<String> {
    re!(search, r"\w+").all(&pytext::casefold(text)).into_iter().map(String::from).collect()
}

/// Whether another track already has these words at this time, give or take a second.
///
/// Time alone is not enough: people talk over each other.
fn repeats(segment: &Segment, heard: &[Segment]) -> bool {
    let near: HashSet<String> = heard
        .iter()
        .filter(|other| other.start - 1.0 < segment.end && segment.start < other.end + 1.0)
        .flat_map(|other| words(&other.text))
        .collect();
    let words = words(&segment.text);
    words.iter().filter(|word| near.contains(*word)).count() * 2 >= words.len()
}

/// The names of a clip's tracks, from the stored JSON.
pub fn track_names(value: Option<&str>) -> Vec<String> {
    let names = cv_core::pyjson::loads(value.filter(|value| !value.is_empty()).unwrap_or("[]"));
    names.map_or_else(|_| vec![], |names| texts(Some(&names)))
}

/// The texts of a list. Anything else counts as a name nobody uses.
pub fn texts(value: Option<&Json>) -> Vec<String> {
    let names = value.and_then(Json::as_array);
    names.into_iter().flatten().map(|name| name.as_str().unwrap_or_default().into()).collect()
}

fn is_separate(name: &String) -> bool {
    SEPARATE.contains(&name.as_str())
}

/// Tracks that repeat the separate ones beside them.
pub fn mixes(names: &[String]) -> Vec<usize> {
    let separate = names.iter().any(is_separate);
    (0..names.len()).filter(|&index| separate && names[index] == recorders::MIX).collect()
}

/// Transcribes every track that can add speech. The answer keeps the tracks' order, and
/// says how many parts were noise.
///
/// A mix is heard last. If the separate tracks hold this player and the others, it is only
/// needed when they are all silent. Otherwise it adds what they miss, such as a voice chat
/// that is only in the mix.
pub fn listen<P: AsRef<Path>>(
    paths: &[P],
    names: &[String],
    duration: f64,
    trouble: &Troubles,
    transcribe: impl Fn(&Path, &str) -> Result<Transcript>,
    check: impl Fn() -> Result<()>,
) -> Result<(Vec<Heard>, usize)> {
    let (mut found, mut noise) = (vec![Heard::default(); paths.len()], 0);
    let repeating = mixes(names);
    let named = |wanted: &str| names.iter().any(|name| name == wanted);
    let both_sides = named("Mic") && (named("Chat") || named("Desktop"));
    let mut order: Vec<usize> = (0..paths.len()).collect();
    order.sort_by_key(|index| repeating.contains(index));
    for index in order {
        check()?;
        let heard: Vec<Segment> = found.iter().flat_map(|track| track.segments.clone()).collect();
        let mix = repeating.contains(&index);
        // A track that could be read in part still has words in that part.
        let silent = trouble.get(&index).is_some_and(|kind| *kind != Trouble::Partial);
        if silent || mix && both_sides && !heard.is_empty() {
            continue;
        }
        let (mut track, dropped) = clean(&transcribe(paths[index].as_ref(), LANGUAGE)?, duration);
        noise += dropped;
        if mix && !heard.is_empty() {
            track.segments.retain(|segment| !repeats(segment, &heard));
            track.text = joined(&track.segments);
        }
        found[index] = track;
    }
    Ok((found, noise))
}

/// Whether a saved transcript still stands. Most earlier ones do, and each costs minutes to redo.
pub fn usable(payload: &Object, version: &str, tracks: usize, names: &[String]) -> bool {
    if !payload.contains_key("segments")
        || payload.get("tracks") != Some(&json!(tracks))
        || payload.get("unread").is_some_and(pytext::truthy)
    {
        return false;
    }
    let language = payload.get("language").is_none_or(|language| language == LANGUAGE);
    version == VERSION || version == EARLIER && language && !unheard(payload, names)
}

/// Earlier versions never listened to a mix, even when the other tracks were silent.
pub fn unheard(payload: &Object, names: &[String]) -> bool {
    !mixes(names).is_empty() && !has_words(&said(payload.get("text")))
}

/// The words of a stored transcript, or nothing if it holds none.
pub fn text(payload: &Object) -> String {
    Some(said(payload.get("text"))).filter(|text| has_words(text)).unwrap_or_default()
}

/// The stored segments that hold words.
pub fn segments(payload: &Object) -> Vec<Json> {
    let stored = payload.get("segments").and_then(Json::as_array).into_iter().flatten();
    stored.filter(|part| has_words(&said(part.get("text")))).cloned().collect()
}

/// Why a clip has the transcript it has, so an empty one can be explained.
pub fn status(artifact: Option<&Object>, fingerprint: &str, state: &str) -> &'static str {
    let current = artifact.filter(|found| found.get("input_fingerprint").is_some_and(|input| input == fingerprint));
    let Some(payload) = current.and_then(|found| found.get("payload")).and_then(Json::as_object) else {
        return if state.starts_with("failed") { "failed" } else { "pending" };
    };
    if payload.get("unread").is_some_and(pytext::truthy) {
        "partial"
    } else if payload.get("tracks") == Some(&json!(0)) {
        "no_audio"
    } else if text(payload).is_empty() {
        "no_speech"
    } else {
        "ready"
    }
}
