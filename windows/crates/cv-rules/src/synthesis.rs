//! `synthesis.py`: joins the evidence of a clip into what the library stores.

use std::collections::HashSet;

use cv_core::pytext::{self, Counter, casefold, strip};
use cv_core::{ClipEvidence, Object};
use serde_json::json;

use crate::data::object;
use crate::re::{group, re};

pub const VISION_PROMPT_VERSION: &str = "game-hud-v7";
pub const VISION_PROMPT: &str = r#"Read the game interface in these ordered frames, not the game world.
Return only compact JSON with exactly these keys in this order:
{"game":"","onscreen_text":[],"locations":[],"notable":[],"scene":"","action":"","characters":[],"tags":[]}
Transcribe exact HUD announcements and results in onscreen_text. In locations include
only a printed map title, never a callout. Use this game's own HUD conventions to
distinguish the recording player's awards from global announcements. In notable,
label a personal award only as "kill|EXACT TEXT", "death|EXACT TEXT", "ace|EXACT TEXT",
"clutch|EXACT TEXT" or "goal|EXACT TEXT" with the exact first-person banner. Never
label a replay, spectator view, chat or feed. When unsure leave notable empty. Don't describe movement,
people, objects, or scenery. Do not infer kills from action, an assist or a death screen.
Do not count kills from a scoreboard or attribute another player's actions to the viewer.
Ignore chat, usernames, performance stats and repeated text. Keep unused fields empty.
Use at most six phrases of at most six words. Omit anything unclear."#;

/// The game a file name starts with, or "Unknown".
pub fn game_from_filename(filename: &str) -> String {
    let stem = stem(filename);
    let value = if let Some((before, _)) = stem.split_once("__") {
        before
    } else {
        let dated = re!(start, r"^(.+?)[ _-]+20\d\d[-.]\d\d[-.]\d\d[ T_-]").find(stem);
        let name = dated.as_ref().map_or("", |found| group(found, 1));
        let lower = name.to_lowercase();
        if matches!(lower.as_str(), "" | "clip" | "video" | "recording" | "screen recording" | "replay" | "desktop") {
            return "Unknown".into();
        }
        name
    };
    let value = value.replace('_', " ");
    let value = strip(&value);
    match value.to_lowercase().as_str() {
        "cs2" | "counter-strike 2" | "counter strike 2" => "Counter-Strike 2".into(),
        "gta v" => "GTA V".into(),
        "" => "Unknown".into(),
        _ if pytext::is_digit(value) => "Unknown".into(),
        _ => pytext::title(value),
    }
}

/// `Path(filename).stem`
pub(crate) fn stem(filename: &str) -> &str {
    let mut parts = filename.split('/').filter(|part| !matches!(*part, "" | "."));
    let name = parts.next_back().unwrap_or("");
    match name.rsplit_once('.') {
        Some((before, _)) if !before.trim_start_matches('.').is_empty() => before,
        _ => name,
    }
}

pub fn synthesize(
    filename: &str,
    evidence: &ClipEvidence,
    transcript: &str,
    duration: f64,
    thumbnail: &str,
    governed_tags: Option<&[String]>,
) -> Object {
    let mut game = game_from_filename(filename);
    if game == "Unknown" && !evidence.game.is_empty() {
        game = evidence.game.clone();
    }
    let mut tags: Vec<String> = vec![];
    match governed_tags {
        Some(governed) => tags.extend_from_slice(governed),
        None => {
            if game != "Unknown" {
                tags.push(game.to_lowercase());
            }
            tags.extend_from_slice(&evidence.tags);
            let said = transcript.to_lowercase();
            let reactions = ["no way", "let's go", "gg", "lol", "omg"].into_iter();
            tags.extend(reactions.filter(|reaction| said.contains(reaction)).map(String::from));
        }
    }
    let tags = tags
        .iter()
        .filter(|tag| !strip(tag).is_empty())
        .map(|tag| re!(search, r"\s+").replace(&strip(tag).to_lowercase(), "-"));
    let mut parts = vec![format!("{game} clip.")];
    if !evidence.scene.is_empty() {
        parts.push(evidence.scene.clone());
    }
    if !evidence.action.is_empty() {
        parts.push(format!("Action: {}.", evidence.action));
    }
    if !evidence.notable.is_empty() {
        parts.push(format!("Notable: {}.", evidence.notable.join("; ")));
    }
    if !transcript.is_empty() {
        parts.push(format!("Spoken: {}", transcript.chars().take(500).collect::<String>()));
    }
    if !evidence.onscreen_text.is_empty() {
        parts.push(format!("On-screen text: {}", evidence.onscreen_text.join(" | ")));
    }
    object(json!({
        "game": game,
        "duration": duration,
        "transcript": transcript,
        "summary": strip(&parts.join(" ")),
        "tags": pytext::unique(tags).join(", "),
        "onscreen_text": evidence.onscreen_text.join(" | "),
        "characters": evidence.characters.join(", "),
        "locations": evidence.locations.join(", "),
        "notable": evidence.notable.join(" | "),
        "thumbnail_path": thumbnail,
    }))
}

/// Combines the parts of a clip in order.
pub fn merge_clip_evidence(parts: &[ClipEvidence]) -> ClipEvidence {
    let named = |value: &str| !matches!(value, "" | "unknown" | "none" | "n/a");
    let games: Counter<&str> = parts.iter().map(|p| strip(&p.game)).filter(|game| named(&casefold(game))).collect();
    let unique = |pick: &dyn Fn(&ClipEvidence) -> Vec<String>| {
        let mut seen = HashSet::new();
        let values = parts.iter().flat_map(pick).map(|value| strip(&value).to_string());
        values.filter(|value| named(&casefold(value)) && seen.insert(casefold(value))).collect::<Vec<_>>()
    };
    ClipEvidence {
        game: games.most_common().first().map_or("Unknown", |(game, _)| **game).to_string(),
        scene: unique(&|p| vec![p.scene.clone()]).join(" | "),
        action: unique(&|p| vec![p.action.clone()]).join(" | "),
        characters: unique(&|p| p.characters.clone()),
        locations: unique(&|p| p.locations.clone()),
        onscreen_text: unique(&|p| p.onscreen_text.clone()),
        notable: unique(&|p| p.notable.clone()),
        tags: unique(&|p| p.tags.clone()),
        raw: parts.iter().map(|p| p.raw.as_str()).filter(|raw| !raw.is_empty()).collect::<Vec<_>>().join("\n"),
    }
}
