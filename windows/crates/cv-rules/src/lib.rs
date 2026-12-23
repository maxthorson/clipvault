//! Decides what the evidence means: events, games, maps, titles, tags and folders.
//! No files, clock or processes. Modules carry the names of the Python files they port.

// Remove once nothing here is a stub.
#![allow(unused_variables)]

pub mod details;
pub mod games;
pub mod hud;
pub mod organize;
pub mod places;
pub mod player_events;
pub mod screen;
pub mod synthesis;
pub mod taxonomy;
pub mod titles;

/// The data files both engines ship. Use these constants, so there is one copy.
pub mod data {
    pub const PLACES: &str = include_str!("../../../../src/clipvault/places.json");
    pub const MAP_CONTEXT: &str = include_str!("../../../../src/clipvault/map_context.json");
    pub const GAME_PROFILES: &str = include_str!("../../../../src/clipvault/game_profiles_v1.json");
}
