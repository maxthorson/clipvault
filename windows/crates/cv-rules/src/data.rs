//! The data files both engines ship, so there is one copy, and small helpers for JSON values.

use cv_core::{Json, Object, pyjson};

pub const PLACES: &str = include_str!("../../../../src/clipvault/places.json");
pub const MAP_CONTEXT: &str = include_str!("../../../../src/clipvault/map_context.json");
pub const GAME_PROFILES: &str = include_str!("../../../../src/clipvault/game_profiles_v1.json");

/// One of the files above.
pub(crate) fn parse(file: &str) -> Object {
    pyjson::loads_object(file).expect("shipped file")
}

pub(crate) fn object(value: Json) -> Object {
    match value {
        Json::Object(value) => value,
        _ => unreachable!("written as an object"),
    }
}

/// A stored text, or "" if there is none.
pub(crate) fn text<'a>(row: &'a Object, key: &str) -> &'a str {
    row.get(key).and_then(Json::as_str).unwrap_or("")
}

/// A stored list, or an empty one.
pub(crate) fn list<'a>(row: &'a Object, key: &str) -> &'a [Json] {
    row.get(key).and_then(Json::as_array).map_or(&[], Vec::as_slice)
}

/// The texts of a stored list.
pub(crate) fn texts<'a>(row: &'a Object, key: &str) -> Vec<&'a str> {
    list(row, key).iter().filter_map(Json::as_str).collect()
}

/// The objects of a stored list.
pub(crate) fn objects<'a>(row: &'a Object, key: &str) -> Vec<&'a Object> {
    list(row, key).iter().filter_map(Json::as_object).collect()
}

/// A stored number. Like Python, true counts as 1.
pub(crate) fn number(value: Option<&Json>) -> f64 {
    match value {
        Some(Json::Bool(true)) => 1.0,
        Some(value) => value.as_f64().unwrap_or(0.0),
        None => 0.0,
    }
}

/// When an event starts.
pub(crate) fn start(event: &Object) -> f64 {
    number(event.get("start"))
}
