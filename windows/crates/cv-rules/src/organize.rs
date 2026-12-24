//! `organize.py`: which automatic folders a clip belongs to. Creating them is in `cv_library::organize`.

use std::collections::BTreeSet;

use cv_core::pytext::{str, truthy};
use cv_core::{Json, Object};

use crate::data::{start, text};
use crate::games::{self, named};
use crate::re::re;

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

const MULTIKILLS: &[&str] = &["double kill", "triple kill", "quad kill", "penta kill"];
/// This many kills within this many seconds count as a multikill.
const STREAK: usize = 3;
const STREAK_SECONDS: f64 = 10.0;
/// Checked in order, before the broader families in `games`.
const ICONS: &[(&str, &[&str])] = &[
    ("figure.fall", &["fortnite", "pubg", "apex legends", "call of duty warzone", "warzone", "naraka bladepoint"]),
    ("person.3", &["among us", "goose goose duck", "town of salem", "project winter", "dread hunger", "deceit"]),
    (
        "cube",
        &[
            "dayz",
            "vein",
            "rust",
            "valheim",
            "ark",
            "palworld",
            "subnautica",
            "satisfactory",
            "7 days to die",
            "the forest",
            "sons of the forest",
            "grounded",
            "raft",
            "project zomboid",
            "lego fortnite",
        ],
    ),
    (
        "scope",
        &[
            "the finals",
            "team fortress",
            "splitgate",
            "xdefiant",
            "spectre divide",
            "paladins",
            "escape from tarkov",
        ],
    ),
];
/// The same banner closes a round and a match in these games.
const ROUND_GAMES: &[&str] = &["valorant", "counter strike", "rainbow six", "spectre divide", "xdefiant"];

/// Rules such as `game:valorant` and `moment:wins` that a clip meets.
pub fn rules(game: &str, events: &[Json]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let key = games::key(game);
    if !key.is_empty() && !games::IGNORED.contains(&key.as_str()) {
        found.insert(format!("game:{key}"));
    }
    let events: Vec<&Object> = events.iter().filter_map(Json::as_object).collect();
    if events.iter().any(|event| match_won(event, &key)) {
        found.insert("moment:wins".into());
    }
    let mine: Vec<&Object> = events.into_iter().filter(|event| yours(event)).collect();
    let is_any = |kinds: &[&str]| {
        mine.iter().any(|event| kinds.contains(&text(event, "type")) || kinds.contains(&text(event, "kind")))
    };
    if is_any(&["ace", "clutch"]) {
        found.insert("moment:aces".into());
    }
    let kills = mine.iter().filter(|event| text(event, "type") == "kill");
    let mut kills: Vec<f64> =
        kills.filter(|event| event.get("start").is_some_and(Json::is_number)).map(|event| start(event)).collect();
    kills.sort_by(f64::total_cmp);
    if is_any(MULTIKILLS) || kills.windows(STREAK).any(|run| run[STREAK - 1] - run[0] <= STREAK_SECONDS) {
        found.insert("moment:multikills".into());
    }
    found
}

fn yours(event: &Object) -> bool {
    match event.get("owner") {
        Some(owner) if truthy(owner) => owner == "you",
        _ => text(event, "scope") == "player",
    }
}

/// The SF Symbol name of a game's folder. The Windows app maps it to its own icon.
pub fn game_icon(game: &str) -> &'static str {
    let key = games::key(game);
    let known = ICONS.iter().find(|(_, names)| names.iter().any(|name| named(&key, name)));
    known.map(|(icon, _)| *icon).unwrap_or_else(|| match games::family(game) {
        "shooter" => "scope",
        "racing" => "car.side",
        "sandbox" => "cube",
        _ => "gamecontroller",
    })
}

/// Whether an event says the match was won, and not only one of its rounds.
///
/// A "result" or "level" field settles it. Otherwise any descriptive field may name the
/// level. A bare "victory" in a game played in rounds is ambiguous, because older facts
/// used it for rounds.
pub fn match_won(event: &Object, game: &str) -> bool {
    if text(event, "owner") == "enemy" {
        return false;
    }
    let given = |key: &str| event.get(key).filter(|value| truthy(value));
    let stated = given("result").or(event.get("level")).and_then(Json::as_str).unwrap_or("");
    if matches!(stated, "match" | "round") {
        return stated == "match" && (text(event, "type") == "victory" || text(event, "kind") == "victory");
    }
    let game = games::key(game);
    let mine = event.get("scope").is_none_or(|scope| scope == "player");
    let words = ["type", "kind", "scope", "label", "title", "result"];
    let said = words.map(|key| games::key(&given(key).map(str).unwrap_or_default())).join(" | ");
    if re!(search, r"\b(?:rounds?|lost|lose|loss|defeat)\b").matches(&said) {
        return false;
    }
    if re!(search, r"\b(?:first place|1st place)\b").matches(&said) {
        return mine;
    }
    if re!(
        search,
        r"\bvictory royale\b|\b(?:match|game) (?:won|win|victory)\b|\bwon (?:the )?(?:match|game)\b"
    )
    .matches(&said)
    {
        return true;
    }
    if !re!(search, r"\b(?:victory|won|win)\b").matches(&said) {
        return false;
    }
    said.contains("match result") || !ROUND_GAMES.iter().any(|name| named(&game, name))
}
