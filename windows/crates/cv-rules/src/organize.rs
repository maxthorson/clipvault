//! `organize.py`: which automatic folders a clip belongs to. Creating them is in `cv_library::organize`.

use std::collections::BTreeSet;

use cv_core::{Json, Object};

/// Colors a folder may have. The empty one is the default.
pub const COLORS: &[&str] = &["", "mint", "blue", "violet", "coral", "amber", "pink", "sky", "lime", "slate"];
pub const GAME_COLORS: &[&str] = &["mint", "violet", "amber", "sky", "coral", "lime", "blue", "pink", "slate"];
/// (rule, name, icon, color)
pub const MOMENTS: &[(&str, &str, &str, &str)] = &[
    ("moment:wins", "Wins", "trophy", "amber"),
    ("moment:aces", "Aces and clutches", "medal", "violet"),
    ("moment:multikills", "Multikills", "bolt", "coral"),
];
/// Clips that a new game folder or moment folder needs.
pub const GAME_MINIMUM: usize = 3;
pub const MOMENT_MINIMUM: usize = 2;

/// Rules such as `game:valorant` and `moment:wins` that a clip meets.
pub fn rules(game: &str, events: &[Json]) -> BTreeSet<String> {
    todo!()
}

/// The SF Symbol name of a game's folder. The Windows app maps it to its own icon.
pub fn game_icon(game: &str) -> &'static str {
    todo!()
}

pub fn match_won(event: &Object, game: &str) -> bool {
    todo!()
}
