//! `taxonomy.py`: the fixed tag list and the keyword rules. The council is not part of this engine.

use std::collections::HashMap;
use std::sync::LazyLock;

use cv_core::pytext::{casefold, first_max, round, unique};
use cv_core::{ClipEvidence, Json, Object};
use serde_json::json;

use crate::data::{self, object};
use crate::games::key;

pub const VERSION: &str = "controlled-visual-v3";
pub const DECISION_PROVIDER: &str = "keyword-decision-v1";
pub const NOVELTY_PROVIDER: &str = "none";

/// (path, words that mean it, confidence it needs). The part before the slash is the family.
const TAGS: &[(&str, &[&str], f64)] = &[
    ("gameplay/combat", &["combat", "fighting", "shooting", "attacking"], 0.8),
    ("gameplay/exploration", &["exploration", "exploring", "explores", "discovering", "traversal", "traverses"], 0.8),
    ("gameplay/driving", &["driving", "driving vehicle", "rover movement"], 0.8),
    ("gameplay/building", &["construction", "placing blocks", "build fight", "building edits"], 0.8),
    ("gameplay/platforming", &["platforming", "obstacle course"], 0.8),
    ("gameplay/puzzle", &["puzzle", "solving"], 0.8),
    ("gameplay/card-game", &["card game", "playing cards", "deck building", "blackjack"], 0.8),
    ("gameplay/social-deduction", &["social deduction"], 0.8),
    ("gameplay/menu", &["menu", "main menu", "settings menu", "character menu", "buy menu", "shop menu", "lobby", "locker", "storefront", "selection screen"], 0.8),
    ("gameplay/loading", &["loading screen", "loading"], 0.8),
    ("gameplay/desktop", &["desktop capture", "desktop ui"], 0.8),
    ("perspective/first-person", &["first person", "first-person"], 0.8),
    ("perspective/third-person", &["third person", "third-person"], 0.8),
    ("perspective/top-down", &["top down", "top-down"], 0.8),
    ("perspective/side-view", &["side view", "side-view"], 0.8),
    ("perspective/cockpit", &["cockpit", "driver view", "dashboard", "steering wheel"], 0.8),
    ("perspective/desktop-ui", &["desktop ui", "desktop capture"], 0.8),
    ("perspective/unknown", &[], 0.8),
    ("mode/solo", &["solo", "single player", "single-player"], 0.8),
    ("mode/co-op", &["co-op", "cooperative"], 0.8),
    ("mode/team-pvp", &["team pvp", "team-pvp"], 0.8),
    ("mode/free-for-all", &["free for all", "free-for-all"], 0.8),
    ("mode/spectating", &["spectating", "spectator"], 0.8),
    ("mode/unknown", &[], 0.8),
    ("setting/indoor", &["interior", "corridor", "storage area", "engine room", "chat room"], 0.8),
    ("setting/outdoor", &["outdoor", "planet surface", "landscape", "terrain", "forest", "field", "sky"], 0.8),
    ("setting/urban", &["urban", "city street", "city"], 0.8),
    ("setting/natural", &["natural environment", "wilderness", "cave", "mountain"], 0.8),
    ("setting/space", &["space environment", "planet surface", "space exploration", "spacecraft"], 0.8),
    ("setting/race-track", &["race track", "racetrack"], 0.8),
    ("setting/arena", &["arena"], 0.8),
    ("setting/menu-screen", &["menu screen", "main menu", "character menu"], 0.8),
    ("setting/desktop", &["desktop capture", "desktop ui"], 0.8),
    ("setting/unknown", &[], 0.8),
    ("event/kill", &["kill confirmed", "eliminated", "elimination", "eliminations", "eliminates", "knocked out", "enemy defeated"], 0.86),
    ("event/death", &["dead body reported", "dead body", "you died", "death", "dies", "dying"], 0.86),
    ("event/assist", &["assist"], 0.8),
    ("event/win", &["victory", "you win", "winner", "wins", "won", "first place"], 0.86),
    ("event/loss", &["defeat", "you lose", "lost round", "round is lost", "lost result"], 0.86),
    ("event/round-start", &["round start", "buy phase", "next round", "another round", "new round"], 0.8),
    ("event/round-end", &["round end", "round complete", "round result", "placement result", "round-ending"], 0.8),
    ("event/objective", &["new mission", "mission", "task list", "tasks completed", "task", "refuel station", "reboot van", "objective", "objective capture", "capture point", "capture", "payload", "escort"], 0.8),
    ("event/vehicle-crash", &["vehicle crash", "car crash", "collision"], 0.8),
    ("event/jump", &["jumping", "jump"], 0.8),
    ("event/fall", &["falling", "fall"], 0.8),
    ("event/construction", &["construction", "building placed", "placing blocks", "build fight", "building edits", "place a road", "place a path"], 0.8),
    ("event/discovery", &["discovered", "discovery", "new area"], 0.8),
    ("event/dialogue", &["chat message", "chat room", "dialogue"], 0.8),
    ("event/inventory", &["inventory", "backpack menu"], 0.8),
    ("event/scoreboard", &["scoreboard", "results screen", "result screen", "match results", "team stats", "team lineup", "voting screen", "voting begins", "who is the impostor"], 0.8),
    ("event/character-select", &["character select", "character selection"], 0.8),
    ("event/menu", &["main menu", "settings menu", "character menu", "buy menu", "shop menu", "lobby", "locker", "storefront", "selection screen"], 0.8),
    ("event/loading", &["loading screen"], 0.8),
    ("event/respawn", &["respawn", "respawning"], 0.8),
    ("event/none-observed", &[], 0.8),
];
const EXCLUSIVE_SETTINGS: &[&str] = &["setting/indoor", "setting/outdoor", "setting/menu-screen", "setting/desktop"];

/// Confidence of the tags a game is known to have, by its key.
static GAME_PRIORS: LazyLock<HashMap<String, HashMap<String, f64>>> = LazyLock::new(|| {
    let mut all: HashMap<String, HashMap<String, f64>> = HashMap::new();
    let mut add = |game: &str, tag: &str, confidence| {
        all.entry(key(game)).or_default().insert(tag.into(), confidence);
    };
    add("astroneer", "perspective/third-person", 0.92);
    add("among us", "gameplay/social-deduction", 0.98);
    add("among us", "perspective/top-down", 0.95);
    let profiles = data::parse(data::GAME_PROFILES);
    for (game, profile) in profiles["games"].as_object().into_iter().flatten() {
        for (tag, confidence) in profile["priors"].as_object().into_iter().flatten() {
            if let Some(confidence) = confidence.as_f64() {
                add(game, tag, confidence);
            }
        }
    }
    all
});

/// `TaxonomyEngine().definition()`
pub fn definition() -> Json {
    let tags = TAGS.iter().map(
        |(path, aliases, minimum)| json!({"path": path, "aliases": aliases, "minimum_confidence": minimum}),
    );
    json!({
        "version": VERSION,
        "decision_provider": DECISION_PROVIDER,
        "novelty_provider": NOVELTY_PROVIDER,
        "tags": tags.collect::<Vec<_>>(),
    })
}

struct Decision {
    path: &'static str,
    confidence: f64,
    evidence: Vec<String>,
    /// Whether the game itself suggests this tag.
    prior: bool,
}

/// `classify(...).to_dict()`: version, tags, assignments, proposals, reviews.
pub fn classify(evidence: &ClipEvidence, game: &str) -> Object {
    let fold = |values: &[String]| values.iter().map(|value| casefold(value)).collect::<Vec<_>>();
    let fields = [
        ("scene", 0.86, vec![casefold(&evidence.scene)]),
        ("action", 0.9, vec![casefold(&evidence.action)]),
        ("characters", 0.8, fold(&evidence.characters)),
        ("locations", 0.82, fold(&evidence.locations)),
        ("onscreen_text", 0.95, fold(&evidence.onscreen_text)),
        ("notable", 0.84, fold(&evidence.notable)),
        ("tags", 0.82, fold(&evidence.tags)),
    ];
    let priors = GAME_PRIORS.get(&key(game));
    let family = |path: &'static str| path.split('/').next().unwrap();
    let mut assignments: Vec<Decision> = vec![];
    for kind in unique(TAGS.iter().map(|(path, ..)| family(path))) {
        let mut decisions = vec![];
        for (path, aliases, minimum) in TAGS.iter().filter(|(path, ..)| family(path) == kind) {
            let prior = priors.and_then(|known| known.get(*path));
            let mut matches: Vec<(f64, String)> =
                prior.map(|confidence| (*confidence, format!("game-context:{game}"))).into_iter().collect();
            for (field, weight, values) in &fields {
                if kind == "event" && !shows_event(field, path) {
                    continue;
                }
                for value in values {
                    if let Some(alias) = aliases.iter().find(|alias| contains(value, alias)) {
                        matches.push((*weight, format!("{field}:{alias}")));
                    }
                }
            }
            if matches.is_empty() {
                continue;
            }
            let best = matches.iter().map(|(score, _)| *score).fold(0.0, f64::max);
            let confidence = f64::min(0.99, best + 0.02 * (matches.len() - 1) as f64);
            if confidence >= *minimum {
                let mut evidence = unique(matches.into_iter().map(|(_, found)| found));
                evidence.truncate(8);
                let confidence = round(confidence, 3);
                decisions.push(Decision { path, confidence, evidence, prior: prior.is_some() });
            }
        }
        assignments.extend(settle(kind, decisions));
    }
    let tags = unique(assignments.iter().map(|found| found.path.rsplit('/').next().unwrap()));
    let assignments = assignments.iter().map(|found| {
        json!({
            "path": found.path, "confidence": found.confidence, "evidence": found.evidence,
            "provider": DECISION_PROVIDER, "member_votes": [],
        })
    });
    let assignments: Vec<Json> = assignments.collect();
    object(json!({"version": VERSION, "tags": tags, "assignments": assignments, "proposals": [], "reviews": []}))
}

/// A clip has one perspective, mode and base setting. What is known about the game goes first.
fn settle(family: &str, mut decisions: Vec<Decision>) -> Vec<Decision> {
    let strongest = |of: &[Decision]| first_max(of.iter(), |d| d.confidence).map(|d| (d.path, d.confidence));
    match family {
        "perspective" => {
            if decisions.iter().any(|d| d.prior) {
                decisions.retain(|d| d.prior);
            } else if let Some((_, best)) = strongest(&decisions) {
                decisions.retain(|d| d.confidence == best);
            }
            decisions
        }
        "mode" => {
            if let Some((best, _)) = strongest(&decisions) {
                decisions.retain(|d| d.path == best);
            }
            decisions
        }
        "setting" => {
            let (mut base, mut all): (Vec<_>, Vec<_>) =
                decisions.into_iter().partition(|d| EXCLUSIVE_SETTINGS.contains(&d.path));
            if base.iter().any(|d| d.prior) {
                base.retain(|d| d.prior);
            } else if let Some((best, _)) = strongest(&base) {
                base.retain(|d| d.path == best);
            }
            all.extend(base);
            all
        }
        _ => decisions,
    }
}

/// Events count from actions and readable text. A few are more often seen as part of the interface.
fn shows_event(field: &str, path: &str) -> bool {
    match field {
        "action" | "onscreen_text" => true,
        "scene" | "locations" => path == "event/dialogue",
        "notable" => matches!(path, "event/dialogue" | "event/objective"),
        _ => false,
    }
}

/// Whether a phrase stands in the text without another letter or digit at its ends.
fn contains(folded: &str, phrase: &str) -> bool {
    let part = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    folded.match_indices(phrase).any(|(at, _)| {
        !folded[..at].ends_with(part) && !folded[at + phrase.len()..].starts_with(part)
    })
}
