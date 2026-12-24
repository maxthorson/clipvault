//! `recording.py`: the game, map, date, tracks and media facts of a recording.
//! It leaves out recorder settings and paths that have nothing to do with the clip.

use std::path::Path;
use std::sync::LazyLock;

use cv_core::pytext::{self, NOT_WORD};
use cv_core::{Json, Object, pyjson};
use regex::Regex;
use serde_json::json;

use crate::paths;
use crate::recorders::{self, Found, Moment};

fn role(label: &str) -> &'static str {
    static NAMES: LazyLock<[(Regex, &str); 3]> = LazyLock::new(|| {
        // `\b` as Python reads it.
        let word = |words: &str| {
            Regex::new(&format!("(?:^|{NOT_WORD})(?:{words})(?:$|{NOT_WORD})")).expect("a valid pattern")
        };
        [
            (word("mic|microphone|input|my voice"), "Mic"),
            (word("chat|discord|communications|party|teamspeak"), "Chat"),
            (word("game|gameplay|game audio"), "Game"),
        ]
    });
    let label = pytext::casefold(label);
    let label = pytext::strip(&label);
    if label == "voice" {
        return "Mic";
    }
    NAMES.iter().find(|(pattern, _)| pattern.is_match(label)).map_or("", |(_, name)| name)
}

/// The recorder's own description of a SteelSeries clip. It is cut into numbered tags.
fn steelseries(tags: &Object) -> Object {
    let mut parts: Vec<(i64, &Json)> = tags
        .iter()
        .filter_map(|(key, value)| Some((pytext::int(key.strip_prefix("steelseries_meta")?)?, value)))
        .collect();
    parts.sort_by_key(|(number, _)| *number);
    let text: Option<String> = parts.into_iter().map(|(_, value)| value.as_str()).collect();
    text.and_then(|text| pyjson::loads_object(&text).ok()).unwrap_or_default()
}

/// The time in a file name such as `Clip 2026-04-07 10-11-12`.
fn named_time(stem: &str) -> Option<Moment> {
    static TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(\d{4}[-.]\d\d[-.]\d\d)[ _T-]+(\d\d[-.:]\d\d[-.:]\d\d)").expect("a valid pattern")
    });
    let found = TIME.captures(stem)?;
    let text = format!("{}T{}", found[1].replace('.', "-"), found[2].replace(['-', '.'], ":"));
    Moment::parse(&text).filter(recorders::possible)
}

/// When the clip was recorded and what says so. Both are empty if nothing does.
fn recorded(stem: &str, meta: &Object, tags: &Object, found: Option<&Found>) -> (String, String) {
    if let Some((moment, found)) = found.and_then(|found| Some((found.recorded?, found))) {
        return (moment.iso(), found.recorded_evidence.clone());
    }
    let stamp = |value: Option<&Json>| Moment::parse(value?.as_str()?);
    if let Some(moment) = stamp(meta.get("recording_timestamp")) {
        return (moment.iso(), "recorder".into());
    }
    if let Some(moment) = named_time(stem) {
        return (moment.iso(), "filename".into());
    }
    match stamp(tags.get("creation_time")) {
        Some(moment @ Moment::Zoned(_)) => {
            (Moment::Zoned(moment.local().fixed_offset()).iso(), "container".into())
        }
        Some(moment) => (moment.iso(), "container".into()),
        None => Default::default(),
    }
}

/// `{game, map, recorded_at, date_source, tracks, media}`. `probe` is what ffprobe printed.
pub fn recording_info(path: &Path, probe: &Json) -> Object {
    let tags = recorders::tags(probe);
    let meta = steelseries(&tags);
    // SteelSeries describes its own files. Other apps are recognized by layout.
    let found = if meta.is_empty() { recorders::identify(path, probe) } else { None };
    let (recorded_at, date_source) = recorded(&paths::split(path).0, &meta, &tags, found.as_ref());

    let props = meta.get("audio_tracks_props").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut tracks: Vec<String> = Vec::new();
    for stream in streams(probe).iter().filter(|stream| stream["codec_type"] == "audio") {
        let own = &stream["tags"];
        let name = if meta.is_empty() { &own["name"] } else { &Json::Null };
        let given = props.get(tracks.len()).map_or(&Json::Null, |props| &props["name"]);
        let labels = [&own["title"], &own["handler_name"], name, given];
        let role = labels.into_iter().filter_map(Json::as_str).find_map(|label| {
            let found = match role(label) {
                "" if meta.is_empty() => recorders::role(label),
                role => role.into(),
            };
            (!found.is_empty()).then_some(found)
        });
        tracks.push(role.unwrap_or_else(|| format!("Track {}", tracks.len() + 1)));
    }

    let first = |values: [Option<&Json>; 3]| {
        let value = values.into_iter().flatten().find(|value| pytext::truthy(value));
        value.and_then(Json::as_str).map(|text| cut(pytext::strip(text), 85)).unwrap_or_default()
    };
    let media = media(path, probe, &meta, &tags, &tracks, props, found.as_ref());
    let info = json!({
        "game": first([meta.get("last_game_name"), tags.get("game"), None]),
        "map": first([meta.get("map_name"), tags.get("map_name"), tags.get("map")]),
        "recorded_at": recorded_at,
        "date_source": date_source,
        "tracks": tracks,
        "media": media,
    });
    object(info)
}

fn object(value: Json) -> Object {
    match value {
        Json::Object(value) => value,
        _ => Object::new(),
    }
}

fn streams(probe: &Json) -> &[Json] {
    probe["streams"].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn cut(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// One line of text, or nothing.
fn text(value: Option<&Json>, limit: usize) -> String {
    value.and_then(Json::as_str).map(|text| cut(&pytext::squeeze(text), limit)).unwrap_or_default()
}

/// Python's `float(text)`, which takes spaces around the number and `_` between digits.
fn float(text: &str) -> Option<f64> {
    let text = pytext::strip(text);
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let lone = text.char_indices().any(|(at, c)| {
        c == '_' && !(digit(text[..at].chars().next_back()) && digit(text[at + 1..].chars().next()))
    });
    if lone { None } else { text.replace('_', "").parse().ok() }
}

fn number(value: Option<&Json>) -> Option<f64> {
    let number = match value? {
        Json::Bool(flag) => f64::from(u8::from(*flag)),
        Json::Number(number) => number.as_f64()?,
        Json::String(text) => float(text)?,
        _ => return None,
    };
    (number.is_finite() && number.abs() < 1e16).then_some(number)
}

/// Frames per second, from `60000/1001` or `59.94`.
fn rate(value: Option<&Json>) -> Option<f64> {
    let text = pytext::str(value?);
    let text = pytext::strip(&text);
    let fps = match text.split_once('/') {
        Some((above, below)) => {
            let whole = |text: &str| text.ends_with(|c: char| c.is_ascii_digit()).then(|| float(text)).flatten();
            if below.contains(|c: char| !c.is_ascii_digit() && c != '_') || above.contains(['.', 'e', 'E', ' ']) {
                return None;
            }
            whole(above)? / whole(below)?
        }
        None => float(text)?,
    };
    (0.0 < fps && fps <= 1000.0).then(|| pytext::round(fps, 3))
}

/// These keys of a stream, first the numbers and then the texts, without the empty ones.
fn pick(stream: &Json, numbers: &[&str], texts: &[&str]) -> Object {
    let numbers = numbers.iter().filter_map(|key| Some((key.to_string(), number(stream.get(key))?.into())));
    let texts = texts.iter().filter_map(|key| {
        let text = text(stream.get(key), 160);
        (!matches!(text.as_str(), "" | "unknown" | "N/A")).then(|| (key.to_string(), text.into()))
    });
    numbers.chain(texts).collect()
}

fn media(
    path: &Path,
    probe: &Json,
    meta: &Object,
    tags: &Object,
    tracks: &[String],
    props: &[Json],
    found: Option<&Found>,
) -> Json {
    let format = &probe["format"];
    let streams = streams(probe);
    let picture = streams.iter().find(|stream| {
        stream["codec_type"] == "video" && !pytext::truthy(&stream["disposition"]["attached_pic"])
    });
    let picture = picture.unwrap_or(&Json::Null);
    let mut video = pick(
        picture,
        &["width", "height", "nb_frames", "bit_rate", "duration", "start_time", "bits_per_raw_sample"],
        &[
            "codec_name",
            "profile",
            "pix_fmt",
            "display_aspect_ratio",
            "color_space",
            "color_primaries",
            "color_transfer",
            "field_order",
        ],
    );
    let fps = rate(picture.get("avg_frame_rate")).or_else(|| rate(picture.get("r_frame_rate")));
    video.insert("fps".into(), fps.into());

    let mut audio = Vec::new();
    for (index, stream) in streams.iter().filter(|stream| stream["codec_type"] == "audio").enumerate() {
        let mut row = pick(
            stream,
            &["channels", "sample_rate", "bit_rate", "duration", "start_time"],
            &["codec_name", "profile", "channel_layout"],
        );
        row.insert("name".into(), tracks[index].as_str().into());
        let language = text(stream["tags"].get("language"), 160);
        if !language.is_empty() && language != "und" {
            row.insert("language".into(), language.into());
        }
        if let Some(Json::Object(props)) = props.get(index) {
            if let Some(muted @ Json::Bool(_)) = props.get("muted") {
                row.insert("muted".into(), muted.clone());
            }
            row.insert("volume".into(), number(props.get("volume")).into());
        }
        audio.push(row);
    }

    // Keep only these recording properties. Never keep device IDs, session identifiers,
    // local thumbnail paths, account details, share history or raw event payloads.
    let meta = Json::Object(meta.clone());
    let mut capture = pick(
        &meta,
        &[
            "clip_start_point",
            "clip_end_point",
            "full_length",
            "duplicated_frames_count",
            "audio_drop",
            "video_drop",
            "video_audio_last_ts_diff",
            "framerate",
            "resolution_width",
            "resolution_height",
        ],
        &[
            "name",
            "description",
            "last_game_name",
            "last_edit_timestamp",
            "last_user_edit_timestamp",
            "capture_mode",
            "trigger_type",
            "trigger_name",
            "autoclip_trigger",
            "crop_format",
        ],
    );
    for key in ["is_autoclipped", "is_manually_trimmed", "hdr_enabled"] {
        if let Some(flag @ Json::Bool(_)) = meta.get(key) {
            capture.insert(key.into(), flag.clone());
        }
    }
    if let Some(Json::Array(tags)) = meta.get("tags") {
        let tags = tags.iter().take(40).map(|tag| text(Some(tag), 50)).filter(|tag| !tag.is_empty());
        capture.insert("tags".into(), tags.collect());
    }

    let length = number(format.get("duration")).unwrap_or(0.0);
    let mut markers = Vec::new();
    for item in meta["gamesense_events"].as_array().into_iter().flatten().take(200) {
        let saved = item["localized_name_key"] == "moments.timelineEvents.savedClip";
        let name = if saved { "Clip saved".into() } else { text(item.get("unlocalized_display_name"), 60) };
        if let Some(time) = number(item.get("clip_timestamp"))
            && !name.is_empty()
            && (0.0..=length).contains(&time)
        {
            markers.push(json!({"name": name, "start": time}));
        }
    }

    let mut file = pick(format, &["size", "duration", "bit_rate"], &["format_long_name"]);
    let extension = pytext::upper(paths::split(path).1.trim_start_matches('.'));
    file.insert("extension".into(), extension.into());
    for key in ["encoder", "creation_time", "title"] {
        file.insert(key.into(), text(tags.get(key), 160).into());
    }

    let recorder = match found {
        Some(found) => found.recorder.as_str(),
        None if meta.as_object().is_some_and(|meta| !meta.is_empty()) => "SteelSeries Moments",
        None => "",
    };
    let mut media = json!({
        "file": file,
        "video": video,
        "audio": audio,
        "capture": capture,
        "markers": markers,
        "recorder": recorder,
    });
    if let Some(found) = found {
        media["source"] = found.summary().into();
    }
    media
}
