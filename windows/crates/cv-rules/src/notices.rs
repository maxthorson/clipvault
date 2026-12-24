//! `notices.py`: the player's own kills and deaths, as each game words them and as recorders mark them.
//!
//! `hud` holds the announcements that many games share. This holds the rest: wordings
//! that mean something in one game only, notices that name a victim, and the events a
//! recorder saved with the clip. All of it is general knowledge of the games.

use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

use cv_core::pytext::{self, split};
use cv_core::{Json, Object, Sample};

use crate::data::{number, objects, start, text};
use crate::games::{self, family};
use crate::player_events;
use crate::re::{Pattern, full, group, re};

const SOULS: &[&str] = &["elden ring", "dark souls", "demon s souls", "bloodborne", "sekiro", "lies of p"];
/// (games, label, lines). Printed in capitals over the game. In another game the word
/// could mean anything. An empty name stands for every game.
const PRINTED: &[(&[&str], &str, &[&str])] = &[
    (&["grand theft auto", "gta"], "death", &["wasted"]),
    (&["red dead"], "death", &["dead"]),
    (&["sekiro"], "death", &["death"]),
    (&["escape from tarkov"], "death", &["killed in action"]),
    (&[""], "death", &["you are dead", "you're dead"]),
    (
        &["apex legends"],
        "victory",
        &["you are the champion", "you are the champions", "you are the apex champion", "you are the apex champions"],
    ),
    (
        SOULS,
        "victory",
        &[
            "victory achieved",
            "enemy felled",
            "great enemy felled",
            "legend felled",
            "demigod felled",
            "god slain",
            "heir of fire destroyed",
            "lord of cinder fallen",
            "prey slaughtered",
            "nightmare slain",
            "shinobi execution",
        ],
    ),
    (&["fall guys"], "victory", &["winner"]),
    (&["call of duty", "battlefield"], "kill", &["enemy killed", "enemy eliminated"]),
];
/// These print "ELIMINATED name" for the player alone. Elsewhere it can be feed text.
const BARE: &[&str] = &["apex legends", "call of duty", "battlefield", "the finals", "xdefiant", "splitgate"];
/// Their medals belong to the player. League of Legends announces everyone's.
pub const MEDALS: &[&str] = &["halo", "call of duty", "splitgate"];
/// These have a reader of their own that counts kills.
pub const READ: &[&str] = &["valorant", "fortnite", "overwatch", "marvel rivals"];

/// Words that follow the verb in speech, subtitles and misread lines, not in a notice.
macro_rules! speech {
    () => {
        "a|all|an|and|assist|assists|b|be|because|but|bv|by|8y|each|enemies|enemy|every|everybody|everyone|for|\
he|her|him|his|how|i|if|in|it|its|me|my|no|nobody|nothing|of|on|one|our|she|so|somebody|someone|sy|team|teammate|\
that|the|their|them|then|these|they|this|those|to|two|us|we|what|when|who|why|with|you|your|yourself"
    };
}
pub(crate) use speech;

fn is_speech(word: &str) -> bool {
    static WORDS: LazyLock<HashSet<&str>> = LazyLock::new(|| speech!().split('|').collect());
    WORDS.contains(word)
}

macro_rules! notice {
    ($before:expr, $after:expr) => {
        concat!(
            $before,
            "(?:killed|eliminated|slain|fragged|executed|obliterated)",
            $after,
            // A weapon, a distance or a reward can follow the name.
            r"(?: (?:with|using|from|by headshot)\b.*)?(?: \d+ ?(?:m|xp|pts|points)?)?"
        )
    };
}

fn of(game: &str, names: &[&str]) -> bool {
    let k = games::key(game);
    names.iter().any(|name| name.is_empty() || games::named(&k, name))
}

/// A name, not the rest of a sentence.
fn name(pattern: &Pattern, line: &str) -> String {
    let Some(found) = pattern.find(line) else { return String::new() };
    let words = split(group(&found, 1));
    let joined = words.join(" ");
    let named = !words.iter().any(|word| is_speech(word)) && re!(search, r"\w{2}").matches(&joined);
    if named { joined } else { String::new() }
}

/// Whom a notice says the player killed, or "".
pub fn victim(game: &str, line: &str) -> String {
    if of(game, READ) {
        return String::new();
    }
    let found = name(re!(full, notice!("you (?:have )?", r" (\S+(?: \S+){0,2}?)")), line);
    if found.is_empty() && of(game, BARE) {
        return name(re!(full, notice!("", r" (\S+(?: \S+){0,2}?)")), line);
    }
    found
}

/// What a normalized line means in this game: a label, or "".
pub fn meaning(game: &str, line: &str, capitals: bool) -> &'static str {
    if of(game, READ) {
        return "";
    }
    if !victim(game, line).is_empty() {
        return "kill";
    }
    if !name(re!(full, notice!(r"(\S+) ", " you")), line).is_empty() {
        return "death";
    }
    let printed = |(names, _, lines): &&(&[&str], &str, &[&str])| capitals && lines.contains(&line) && of(game, names);
    PRINTED.iter().find(printed).map_or("", |(_, label, _)| *label)
}

/// One kill per victim. Two quick kills print two names, often at once.
pub(crate) fn kills(samples: &[Sample], game: &str, normalize: impl Fn(&str) -> String) -> Vec<Json> {
    if of(game, READ) || matches!(family(game), "racing" | "sports") {
        return vec![];
    }
    let named = samples.iter().map(|sample| {
        let lines: BTreeSet<String> = sample.text.iter().map(|line| normalize(line)).collect();
        let victims = lines.iter().map(|line| victim(game, line)).filter(|name| !name.is_empty());
        let text = victims.map(|name| format!("you eliminated {name}")).collect();
        Sample { time: sample.time, text, signals: Object::new() }
    });
    player_events::credits(&named.collect::<Vec<_>>())
}

/// The names recorders give their marks. Bare "Eliminated" or "Knocked" could be either side.
/// The group marks a round.
const MARKS: &[(&str, &str)] = &[
    (
        "kill",
        "kills?|enemy (?:killed|eliminated)|elimination|(?:headshot|knife|melee|grenade|final) kill|kill headshot",
    ),
    ("death", "deaths?|died|you died|player (?:death|died)"),
    ("assist", "assists?|kill assist"),
    ("double kill", "double kill|2 kills|double elimination"),
    ("triple kill", "triple kill|3 kills|triple elimination"),
    ("quad kill", "(?:quad|quadra|quadruple) kill|4 kills|quad elimination"),
    ("penta kill", "penta ?kill"),
    ("ace", "ace"),
    ("clutch", "clutch"),
    ("goal", "goal|goal scored"),
    ("save", "(?:epic )?save"),
    ("victory", "victory|win|won|match (?:won|win|victory)|game won|victory royale|(round (?:won|win|victory))"),
    ("defeat", "defeat|loss|lost|match (?:lost|loss|defeat)|game lost|(round (?:lost|loss|defeat))"),
];
/// Seconds between a mark and the same event on screen.
const NEAR: f64 = 3.0;

/// What the recorder marked and the picture did not prove, as (label, time, scope, whether
/// it only ends a round).
///
/// The game itself reports these, for the local player only. Each mark confirms one event
/// on screen at most, so a third kill beside two that were read stays.
pub(crate) fn marked(
    hud: &Object,
    markers: &[Json],
    normalize: impl Fn(&str) -> String,
) -> Vec<(&'static str, f64, &'static str, bool)> {
    static PATTERNS: LazyLock<Vec<(&str, Pattern)>> =
        LazyLock::new(|| MARKS.iter().map(|(label, pattern)| (*label, full(pattern))).collect());
    let mut found: Vec<(f64, &str, bool)> = vec![];
    for marker in markers.iter().filter_map(Json::as_object) {
        let name = normalize(&marker.get("name").map_or_else(String::new, pytext::str));
        let label = PATTERNS.iter().find_map(|(label, pattern)| Some((*label, pattern.find(&name)?)));
        if let Some((label, words)) = label {
            found.push((number(marker.get("start")), label, !group(&words, 1).is_empty()));
        }
    }
    let mut added = vec![];
    for label in pytext::unique(found.iter().map(|(_, label, _)| *label)) {
        let mut times: Vec<(f64, bool)> =
            found.iter().filter(|(_, kind, _)| *kind == label).map(|(t, _, part)| (*t, *part)).collect();
        times.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        times.dedup();
        let result = matches!(label, "victory" | "defeat");
        let shown = objects(hud, "events").into_iter().filter(|event| {
            text(event, "type") == label
                && (text(event, "scope") == "player" || result || matches!(label, "ace" | "clutch"))
        });
        let shown: Vec<f64> = shown.map(start).collect();
        let near = if result { 12.0 } else { NEAR };
        let mut pairs: Vec<(f64, usize, usize)> = vec![];
        for (i, (t, _)) in times.iter().enumerate() {
            let apart = shown.iter().enumerate().map(|(j, s)| ((t - s).abs(), i, j));
            pairs.extend(apart.filter(|(apart, ..)| *apart <= near));
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let (mut marks, mut seen) = (HashSet::new(), HashSet::new());
        for (_, i, j) in pairs {
            if !marks.contains(&i) && !seen.contains(&j) {
                marks.insert(i);
                seen.insert(j);
            }
        }
        // If none of several events meet, the two clocks differ. Trust the picture.
        if shown.len() >= 2 && marks.is_empty() {
            continue;
        }
        let scope = if result { "match" } else { "player" };
        let left = times.iter().enumerate().filter(|(i, _)| !marks.contains(i));
        added.extend(left.map(|(_, (t, part))| (label, *t, scope, *part)));
    }
    added
}
