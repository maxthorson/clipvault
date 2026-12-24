//! `details.py`: the technical facts shown with a clip.

use cv_core::pytext::{Counter, capitalize, commas_fixed, general, str, truthy, unique, upper};
use cv_core::{Json, Object};
use serde_json::json;

use crate::data::{list, number, objects, text, texts};

/// A stored number divided by `scale` with its unit. Empty when there is none.
fn measure(value: Option<&Json>, unit: &str, scale: f64) -> Json {
    match value {
        None | Some(Json::Null) => "".into(),
        value => {
            let shown = commas_fixed(number(value) / scale, 3);
            format!("{}{unit}", shown.trim_end_matches('0').trim_end_matches('.')).into()
        }
    }
}

fn size(row: &Object, prefix: &str) -> Json {
    let [w, h] = ["width", "height"].map(|side| number(row.get(&format!("{prefix}{side}"))));
    if w != 0.0 && h != 0.0 { format!("{} × {}", general(w), general(h)).into() } else { "".into() }
}

/// The values that are set.
fn join<'a>(values: impl IntoIterator<Item = &'a Json>) -> Json {
    values.into_iter().filter(|value| truthy(value)).map(str).collect::<Vec<_>>().join(" · ").into()
}

fn codec(stream: &Object) -> Json {
    join([&upper(text(stream, "codec_name")).into(), stream.get("profile").unwrap_or(&Json::Null)])
}

fn section(title: &str, items: Vec<(&str, Json)>) -> Option<Json> {
    let shown = items.into_iter().filter(|(_, value)| !value.is_null() && value != "");
    let fields: Vec<Json> = shown
        .map(|(label, value)| {
            let value = match value {
                Json::Bool(true) => "Yes".into(),
                Json::Bool(false) => "No".into(),
                value => str(&value),
            };
            json!({"label": label, "value": value})
        })
        .collect();
    (!fields.is_empty()).then(|| json!({"title": title, "fields": fields}))
}

/// `[{title, fields: [{label, value}]}]`
pub fn sections(clip: &Object) -> Vec<Json> {
    let none = Object::new();
    let part = |row: &Object, key: &str| row.get(key).and_then(Json::as_object).cloned().unwrap_or_default();
    let get = |row: &Object, key: &str| row.get(key).cloned().unwrap_or(Json::Null);
    let first = |row: &Object, a: &str, other: &Object, b: &str| match row.get(a) {
        Some(value) if truthy(value) => Some(value.clone()),
        _ => other.get(b).cloned(),
    };
    let distinct = |row: &Object, keys: [&str; 3]| join(&unique(keys.map(|key| get(row, key))));

    let media = clip.get("media").and_then(Json::as_object).unwrap_or(&none);
    let [f, v, c, origin] = ["file", "video", "capture", "source"].map(|key| part(media, key));
    let (f, v, c, origin) = (&f, &v, &c, &origin);
    let events = objects(clip, "events").into_iter().filter(|event| text(event, "scope") == "player");
    let totals: Counter<&str> = events.map(|event| text(event, "type")).collect();
    let moments: Vec<Json> =
        totals.iter().map(|(kind, n)| format!("{} × {n}", capitalize(kind)).into()).collect();
    let areas: Vec<Json> = unique(objects(clip, "areas").into_iter().map(|area| get(area, "name")));

    let of = |key: &str| get(clip, key);
    let all = |key: &str| join(list(clip, key));
    let mut output = vec![section(
        "Game",
        vec![
            ("Game", of("game")),
            ("Identified by", of("game_source")),
            ("Map", of("map_name")),
            ("Map source", of("map_source")),
            ("Possible maps", texts(clip, "map_candidates").join(" or ").into()),
            ("Setting", of("setting")),
            ("Mode", all("modes")),
            ("Island code", of("island_code")),
            ("Objective", all("objectives")),
            ("Activity", all("activities")),
            ("Round score", all("scores")),
            ("Progress shown", of("progress")),
            ("Dimension", of("dimension")),
            ("Days played", all("days")),
            ("Positions shown", all("positions")),
            ("Died at", all("death_places")),
            ("Advancements", all("advancements")),
            ("Course", of("race_name")),
            ("Car", of("car")),
            ("Race position", of("race_position")),
            ("Time target", of("target")),
            ("Your moments", join(&moments)),
            ("On screen", join(&areas)),
        ],
    )];
    output.push(section(
        "File",
        vec![
            ("Filename", of("filename")),
            ("Recorded", of("recorded_at")),
            ("Time source", of("date_source")),
            ("Duration", measure(clip.get("duration"), " s", 1.0)),
            ("Size", measure(first(f, "size", clip, "size").as_ref(), " MB", 1e6)),
            ("Container", get(f, "extension")),
            ("Total bitrate", measure(f.get("bit_rate"), " Mbps", 1e6)),
            ("Encoder", get(f, "encoder")),
            ("File title", get(f, "title")),
            ("Container time", get(f, "creation_time")),
        ],
    ));
    output.push(section(
        "Video",
        vec![
            ("Resolution", size(v, "")),
            ("Frame rate", measure(v.get("fps"), " fps", 1.0)),
            ("Codec", codec(v)),
            ("Video bitrate", measure(v.get("bit_rate"), " Mbps", 1e6)),
            ("Aspect ratio", get(v, "display_aspect_ratio")),
            ("Frame count", measure(v.get("nb_frames"), "", 1.0)),
            ("Pixel format", get(v, "pix_fmt")),
            ("Bit depth", measure(v.get("bits_per_raw_sample"), " bit", 1.0)),
            ("Color", distinct(v, ["color_space", "color_primaries", "color_transfer"])),
            ("HDR capture", get(c, "hdr_enabled")),
            ("Scan", get(v, "field_order")),
        ],
    ));
    let spoken: Vec<Option<f64>> = objects(clip, "transcript_segments")
        .into_iter()
        .map(|passage| passage.get("track").map_or(Some(0.0), Json::as_f64))
        .collect();
    for (i, a) in objects(media, "audio").into_iter().enumerate() {
        output.push(section(
            &format!("Audio {} · {}", i + 1, str(&get(a, "name"))),
            vec![
                ("Codec", codec(a)),
                (
                    "Channels",
                    join([&measure(a.get("channels"), "", 1.0), a.get("channel_layout").unwrap_or(&Json::Null)]),
                ),
                ("Sample rate", measure(a.get("sample_rate"), " kHz", 1000.0)),
                ("Bitrate", measure(a.get("bit_rate"), " kbps", 1000.0)),
                ("Length", measure(a.get("duration"), " s", 1.0)),
                ("Start", measure(a.get("start_time"), " s", 1.0)),
                ("Language", get(a, "language")),
                ("Recorder gain", measure(a.get("volume"), "%", 0.01)),
                ("Muted in recorder", get(a, "muted")),
                ("Transcript passages", spoken.iter().filter(|track| **track == Some(i as f64)).count().into()),
            ],
        ));
    }
    output.push(section(
        "Capture",
        vec![
            ("Recorder", get(media, "recorder")),
            ("Recognized by", get(origin, "evidence")),
            (
                "Name shows",
                match text(origin, "marks") {
                    "end" => "When the clip was saved".into(),
                    "start" => "When recording started".into(),
                    _ => Json::Null,
                },
            ),
            ("Highlight", get(origin, "event")),
            ("Microphone file", get(origin, "microphone")),
            ("Original title", get(c, "name")),
            ("Notes", get(c, "description")),
            ("Recorder tags", join(list(c, "tags"))),
            ("Game label", get(c, "last_game_name")),
            ("Capture mode", get(c, "capture_mode")),
            ("Auto-clipped", get(c, "is_autoclipped")),
            ("Trigger", distinct(c, ["trigger_type", "trigger_name", "autoclip_trigger"])),
            ("Source size", size(c, "resolution_")),
            ("Target rate", measure(c.get("framerate"), " fps", 1.0)),
            ("Manual trim", get(c, "is_manually_trimmed")),
            ("Crop", get(c, "crop_format")),
            ("In point", measure(c.get("clip_start_point"), " s", 1.0)),
            ("Out point", measure(c.get("clip_end_point"), " s", 1.0)),
            ("Source length", measure(c.get("full_length"), " s", 1.0)),
            ("Last edit", first(c, "last_user_edit_timestamp", c, "last_edit_timestamp").unwrap_or_default()),
        ],
    ));
    output.push(section(
        "Recorder diagnostics",
        vec![
            ("Duplicate frames", measure(c.get("duplicated_frames_count"), "", 1.0)),
            ("Video drops", measure(c.get("video_drop"), "", 1.0)),
            ("Audio drops", measure(c.get("audio_drop"), "", 1.0)),
            ("Final A/V delta", measure(c.get("video_audio_last_ts_diff"), " ms", 0.001)),
        ],
    ));
    output.into_iter().flatten().collect()
}
