//! `hud.py`: turns what was read from the frames into events and facts.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use cv_core::pytext::{self, Counter, capitalize, casefold, squeeze, strip, truthy, unique};
use cv_core::{ClipEvidence, Json, Object, Sample};
use indexmap::{IndexMap, IndexSet};
use serde_json::json;

use crate::data::{list, number, object, objects, start, text, texts};
use crate::games::{self, family};
use crate::re::{Pattern, full, group, re};
use crate::titles::{self, RESULTS};
use crate::{notices, places, player_events};

/// Part of the stored result's version. It changes whenever the answers may.
pub const VERSION: &str = "hud-11";

/// (announcement, pattern for the whole normalized line). Search uses the names too.
pub const BANNERS: &[(&str, &str)] = &[
    ("ace", "(?:you scored an |flawless )?ace"),
    ("penta kill", "penta ?kill"),
    ("team ace", "team ace"),
    ("clutch", "clutch(?: victory)?|you clutched"),
    (
        "kill",
        concat!(
            r"you (?:killed|eliminated|have slain(?: an enemy)?)(?: (?!(?:",
            notices::speech!(),
            r")\b)[\w-]{2,24})?|eliminated (?!(?:[b8e]y?|sy|bv)\b)[\w-]{2,24}"
        ),
    ),
    ("double kill", "double kill|doublekill|double elim(?:ination)?"),
    ("triple kill", "triple kill|triplekill|triple elim(?:ination)?"),
    ("quad kill", "quad(?:ra)? ?kill|quad elim(?:ination)?"),
    ("team wipe", "enemy team wiped"),
    ("victory", "victory(?: royale)?|(?:round |match )?won|you win|winner winner chicken dinner"),
    ("defeat", "defeat|(?:round |match )?lost|you lose"),
    (
        "death",
        r"(?:you (?:died|have died|were (?:eliminated|killed|slain)|have been (?:slain|killed|eliminated|defeated))|killed by|eliminated by)(?: [\w-]{2,24})?",
    ),
    ("match point", "match point"),
    ("quick match", "quick match[ -]+(?:convergence|convoy|domination|conquest|clash|resource rumble)"),
    ("timed challenge", "timed challenge|time trial"),
    ("first place", "finished 1(?:st)?|1st place|first place"),
    ("finish", r"finished (?:[2-9]|[1-9]\d)(?:st|nd|rd|th)?|race complete"),
    ("personal best", "personal best|new personal best|new best time"),
    ("drift", r"(?:great |awesome |ultimate )?drift(?: \d+)?"),
    ("near miss", r"(?:great |awesome |ultimate )?near miss(?: \d+)?"),
    ("goal", r"(?:you scored|goal)(?: \d+)?"),
    ("save", r"(?:epic )?save \d+"),
    ("assist", r"assist \d+|you assisted(?: [\w-]{2,24})?"),
    ("advancement", "advancement made"),
    ("achievement", "achievement unlocked"),
    ("level up", "level up|levelled up"),
    ("objective captured", "objective captured|point captured"),
    ("buy phase", "buy phase|press b to buy|p?repare to (?:attack|defend)(?: [a-c])?"),
    ("spike planted", "spike planted"),
    ("spike defused", "spike defused"),
    ("bomb planted", "(?:the )?bomb (?:has been )?planted"),
    ("bomb defused", "(?:the )?bomb (?:has been )?defused"),
    ("match replay", "match replay"),
    ("overtime", "overtime"),
    ("round start", "round start"),
    ("respawn", r"respawning|respawn in \d+"),
    ("knockdown", r"(?:knocked down|knockdown)(?: [\w-]{2,24})?"),
];

pub fn normalize(text: &str) -> String {
    squeeze(&re!(search, r"[^\w' -]").replace(&casefold(text), " "))
}

/// The announcement a line is, tried in the order of `BANNERS`.
pub fn classify(text: &str) -> Option<&'static str> {
    static PATTERNS: LazyLock<Vec<(&str, Pattern)>> =
        LazyLock::new(|| BANNERS.iter().map(|(label, pattern)| (*label, full(pattern))).collect());
    let text = normalize(text);
    let label = || PATTERNS.iter().find(|(_, pattern)| pattern.matches(&text)).map(|(label, _)| *label);
    if re!(search, r"\b(?:assist|assisted|assists|streak)\b").matches(&text) {
        let assist = PATTERNS.iter().find(|(label, _)| *label == "assist");
        return assist.filter(|(_, pattern)| pattern.matches(&text)).and_then(|_| label());
    }
    if re!(start, r"(?:(?:you were |you have been )?(?:eliminated|killed|slain)|defeated) by\b").matches(&text) {
        return Some("death");
    }
    label()
}

/// `_award`: the award a line in capitals announces, or "". Lower case hits are misread scenery.
pub fn award(raw: &str) -> &'static str {
    classify(raw).filter(|label| player_events::AWARDS.contains(label) && !has_small(raw)).unwrap_or("")
}

fn has_small(raw: &str) -> bool {
    raw.contains(|c: char| c.is_ascii_lowercase())
}

const RACING: &[&str] = &["timed challenge", "first place", "finish", "personal best", "drift", "near miss"];
const COMBAT: &[&str] = &[
    "ace",
    "team ace",
    "clutch",
    "kill",
    "double kill",
    "triple kill",
    "quad kill",
    "penta kill",
    "team wipe",
    "knockdown",
    "bomb planted",
    "bomb defused",
];
/// Games whose rounds award these banners and print a bare WON or LOST.
const ROUNDS: &[&str] = &["valorant", "counter strike", "rainbow six", "spectre divide", "xdefiant"];
const ROUND_AWARDS: &[&str] = &["ace", "team ace", "clutch", "buy phase"];
const SHARED: &[&str] = &[
    "victory",
    "defeat",
    "match replay",
    "overtime",
    "match point",
    "quick match",
    "round start",
    "achievement",
    "level up",
];
/// Credits that belong to a moment, not to a state of the match.
const MOMENTS: &[&str] = &["kill", "death", "assist", "double kill", "triple kill", "quad kill"];

/// "player", "match" or "" for an announcement that means nothing here. One can apply to
/// the match without identifying the player.
fn scope(game: &str, family: &str, label: &str, line: &str) -> &'static str {
    let you = line.starts_with("you ");
    let shared = SHARED.contains(&label);
    let key = games::key(game);
    let rounds = ROUNDS.iter().any(|name| key.starts_with(name));
    let nothing = (!rounds && !you && (ROUND_AWARDS.contains(&label) || matches!(line, "won" | "lost")))
        // "55 ASSIST" is also a row in a combat report.
        || (label == "assist" && !you && family != "sports")
        || (family == "platform" && !shared && !you);
    if nothing {
        return "";
    }
    if RACING.contains(&label) {
        return if family == "racing" { "player" } else { "" };
    }
    let nothing = (family == "racing" && !shared)
        || (matches!(label, "goal" | "save") && family != "sports")
        || (matches!(family, "sandbox" | "sports")
            && COMBAT.contains(&label)
            && !(family == "sandbox" && !notices::victim(game, line).is_empty()))
        || (label.starts_with("spike ") && game != "valorant")
        || (label == "kill" && !you && !matches!(game, "fortnite" | "overwatch" | "overwatch 2"));
    if nothing {
        return "";
    }
    let personal = you
        || matches!(label, "kill" | "death" | "save" | "assist" | "advancement" | "achievement")
        || (label == "goal" && line.starts_with("goal "))
        // Fortnite prints these only over the player's own elimination medal.
        || (matches!(label, "double kill" | "triple kill" | "quad kill")
            && (game == "fortnite" || notices::MEDALS.iter().any(|name| key.starts_with(name))));
    if personal { "player" } else { "match" }
}

fn event(label: &str, start: Json, scope: &str, source: &str, extra: &Object) -> Json {
    let title = match (text(extra, "result"), label) {
        ("match", "victory" | "defeat") => format!("Match {label}"),
        ("round", "victory") => "Round won".into(),
        ("round", "defeat") => "Round lost".into(),
        ("", "quick match") => "Quick Match".into(),
        _ => capitalize(label),
    };
    let mut event = object(json!({"type": label, "start": start, "source": source, "scope": scope, "title": title}));
    event.extend(extra.clone());
    event.into()
}

fn result_extra(result: &str) -> Object {
    let result = (!result.is_empty()).then(|| ("result".to_string(), result.into()));
    result.into_iter().collect()
}

/// Seconds without a reading that end a run, before and after it is proven.
///
/// Scoreboards and menus cover a result, and one match has only one.
fn gaps(game: &str, label: &str, result: &str) -> (f64, f64) {
    let heroes = game == "marvel rivals" || game.starts_with("overwatch");
    match label {
        "buy phase" => (10.0, 10.0), // A lost round can be over in less than 14 seconds.
        "timed challenge" | "match replay" | "quick match" => (14.0, 14.0),
        "death" if heroes => (5.0, 5.0), // Covered by the scoreboard, or repeated by the kill cam.
        "victory" | "defeat" => match result {
            "match" => (12.0, 60.0),
            "" if heroes => (2.0, 60.0),
            "" => (2.0, 2.0),
            _ => (5.0, 5.0),
        },
        _ => (2.0, 2.0),
    }
}

/// The only name read at least twice, or "".
fn confirmed(counts: &Counter<String>) -> String {
    let names: Vec<&String> = counts.iter().filter(|(_, n)| *n >= 2).map(|(name, _)| name).collect();
    if let [name] = names[..] { name.clone() } else { String::new() }
}

/// What a personal notice may say, for unfamiliar ones that only the vision model recognizes.
fn personal(label: &str) -> Option<(&'static str, &'static Pattern)> {
    let (label, pattern) = match label {
        "kill" => (
            "kill",
            re!(
                full,
                r"(?:you (?:.* )?(?:fragged|defeated|slew|slain|vanquished|dispatched|eliminated|killed)|elimination|opponent eliminated)(?: [\w-]+)?"
            ),
        ),
        "death" => ("death", re!(full, r"you (?:.* )?(?:fell|perished|defeated|slain|died|eliminated|killed)")),
        "goal" => ("goal", re!(full, r"(?:you scored|goal)(?: \d+)?")),
        "ace" => ("ace", re!(full, r"(?:you scored an )?ace")),
        "clutch" => ("clutch", re!(full, r"clutch(?: victory)?|you clutched")),
        _ => return None,
    };
    Some((label, pattern))
}

/// Whether a line is this long notice with a wrong letter, which is no contradiction.
fn misread(phrase: &str, lines: &BTreeSet<String>) -> bool {
    let first = |text: &str| text.split(' ').next().unwrap_or("").to_string();
    phrase.chars().count() >= 8
        && lines.iter().filter(|text| !text.is_empty()).any(|text| {
            first(text) == first(phrase)
                && !re!(search, r"\b(?:were|been|got|are|by|team)\b").matches(text)
                && pytext::ratio(text, phrase) >= 0.85
        })
}

/// Notices the vision model attributes to the player. Requires a matching phrase in
/// independent OCR, an allowed meaning and an appropriate perspective.
fn personal_awards(
    segment: &ClipEvidence,
    lines: &BTreeSet<String>,
    family: &str,
    events: &[Json],
    t: f64,
) -> Vec<&'static str> {
    let mut found = vec![];
    for marker in &segment.notable {
        let (label, phrase) = marker.split_once('|').unwrap_or((marker, ""));
        let phrase = normalize(phrase);
        let Some((label, pattern)) = personal(&normalize(label)) else { continue };
        if phrase.is_empty()
            || !segment.onscreen_text.iter().any(|line| normalize(line) == phrase)
            || !lines.contains(&phrase) && !misread(&phrase, lines)
            || classify(&phrase).is_some_and(|other| other != label)
            || label == "kill" && re!(search, r"\b(?:were|been|got|are)\b").matches(&phrase)
            || !pattern.matches(&phrase)
            || re!(search, r"\b(?:assist|assisted|by|team)\b").matches(&phrase)
            || label == "goal" && family != "sports"
            || label != "goal" && matches!(family, "sports" | "racing")
        {
            continue;
        }
        if matches!(label, "ace" | "clutch") && !phrase.starts_with("you ") {
            // A generic banner needs an independent local finishing action.
            let last = events.iter().filter_map(Json::as_object).rfind(|event| {
                matches!(text(event, "type"), "death" | "kill") && (0.0..=3.0).contains(&(t - start(event)))
            });
            if last.is_none_or(|event| text(event, "type") != "kill") {
                continue;
            }
        }
        found.push(label);
    }
    found
}

/// `int(a // b)`
fn quotient(a: f64, b: f64) -> usize {
    ((a - a % b) / b).round() as usize
}

/// All of a clip's facts. Without `callouts` they are counted from the samples, as when
/// a stored result is read again. Python's default interval is 3.
pub fn analyze(
    samples: &[Sample],
    game: &str,
    callouts: Option<&Counter<String>>,
    segments: &[ClipEvidence],
    interval: f64,
) -> Object {
    let game = casefold(game);
    let game = game.as_str();
    let family = family(game);
    let cataloged = places::maps().contains_key(game);
    let mut down = vec![];
    let mut events = match game {
        "valorant" => {
            let mut events = player_events::transitions(samples);
            let round = result_extra("round");
            let ended = player_events::flawless(samples).into_iter();
            events.extend(ended.map(|(t, label)| event(label, t.into(), "match", "HUD", &round)));
            events
        }
        _ if game.starts_with("overwatch") => player_events::credits(samples),
        "marvel rivals" => player_events::rivals_kills(samples),
        "fortnite" => {
            down = player_events::fortnite_deaths(samples);
            player_events::fortnite_kills(samples)
        }
        _ if games::key(game).starts_with("counter strike") => player_events::counter_strike_events(samples),
        _ => vec![],
    };
    if !notices::READ.iter().any(|name| game.starts_with(name)) {
        events.extend(notices::kills(samples, game, normalize));
    }
    let counted: Counter<String>;
    let callouts = match callouts {
        Some(callouts) => callouts,
        None => {
            counted = samples.iter().map(|sample| text(&sample.signals, "callout").to_string()).collect();
            &counted
        }
    };
    let mut context = places::read(game, samples, callouts);
    let (mut names, mut races, mut targets): (Counter<String>, Counter<String>, Counter<String>) = Default::default();
    let mut observations: Vec<Vec<Json>> = vec![];
    let mut causes: Vec<Sample> = vec![];
    // When a notice was last seen, when its run began, and whether that counted.
    let mut recent: HashMap<(&str, &str, &str), (f64, f64, bool)> = HashMap::new();
    let mut spectating_until = -1.0;
    for sample in samples {
        let t = sample.time;
        let mut labels: IndexMap<&str, &str> = IndexMap::new();
        if down.contains(&t) {
            labels.insert("death", "player");
        }
        let mut result = "";
        let lines: BTreeSet<String> = sample.text.iter().map(|line| normalize(line)).collect();
        let capitals: BTreeSet<String> =
            sample.text.iter().filter(|line| !has_small(line)).map(|line| normalize(line)).collect();
        let shouted: Vec<&str> = capitals.iter().filter_map(|line| classify(line)).collect();
        if family == "racing" {
            for raw in unique(&sample.text) {
                if re!(full, r"target \d{1,2}:[0-5]\d(?:\.\d{3})?").matches(raw) {
                    targets.add(raw["target ".len()..].into(), 1);
                }
            }
            if lines.iter().any(|line| line.starts_with("finished ")) {
                let race = re!(full, "[a-z][a-z '-]{2,36} (?:cross country|circuit|sprint|scramble|trail)");
                races.extend(lines.iter().filter(|line| race.matches(line)).map(|line| pytext::title(line)));
            }
        }
        for line in &lines {
            if !cataloged && !matches!(family, "racing" | "sports" | "platform") {
                let found = re!(full, "map ([a-z][a-z0-9 '-]{2,30})").find(line);
                let name = found.as_ref().map_or("", |found| group(found, 1));
                if !matches!(name, "" | "name" | "rotation" | "select" | "voting" | "pool") {
                    names.add(pytext::title(name), 1);
                }
            }
            let mut label = classify(line);
            if game == "valorant" {
                if line == "enemy team eliminated" {
                    // The subtitle of WON, often readable when the word is not. The
                    // losing subtitle could be this one with its first word unread.
                    label = Some("victory");
                }
                if label.is_some_and(|label| RESULTS.contains(&label)) {
                    // Rounds print WON or LOST. The other two words end the match.
                    let ends = matches!(line.as_str(), "victory" | "defeat") || line.starts_with("match ");
                    result = if result == "match" || ends { "match" } else { "round" };
                }
            }
            let credited = matches!(label, Some("kill" | "assist")) && line.starts_with("you ");
            if game == "fortnite" && label == Some("kill") {
                continue; // Counted by victim in player_events.
            }
            if game.starts_with("overwatch") {
                if line == "team kill" {
                    label = Some("team wipe");
                } else if credited {
                    continue; // Credited by name in player_events.
                }
            }
            if label.is_some_and(|label| ROUND_AWARDS.contains(&label) && !shouted.contains(&label))
                && !line.starts_with("you ")
            {
                continue;
            }
            let scope = label.map_or("", |label| scope(game, family, label, line));
            if let Some(label) = label.filter(|_| !scope.is_empty()) {
                labels.insert(label, scope);
                continue;
            }
            let label = notices::meaning(game, line, capitals.contains(line));
            if !label.is_empty() && !matches!(family, "racing" | "sports") {
                labels.insert(label, if MOMENTS.contains(&label) { "player" } else { "match" });
            }
        }
        let reasons = match sample.signals.get("cause") {
            Some(cause) if truthy(cause) => cause.clone(),
            _ => {
                let names = unique(&sample.text).into_iter().map(|raw| killer(raw));
                names.filter(|name| !name.is_empty()).collect::<Vec<_>>().into()
            }
        };
        causes.push(Sample { time: t, text: vec![], signals: object(json!({"cause": reasons})) });
        if let Some(segment) = segments.get(quotient(t, interval)) {
            if !cataloged && matches!(family, "general" | "shooter" | "arena") && game != "fortnite" {
                for place in unique(segment.locations.iter().map(|place| normalize(place))) {
                    if lines.contains(&place)
                        && places::titled(game, &place, segments)
                        && re!(full, "[a-z][a-z0-9 '-]{2,30}").matches(&place)
                        && classify(&place).is_none()
                        && place != normalize(game)
                        && !matches!(place.as_str(), "unknown" | "spawn" | "map" | "lobby" | "menu" | "mid")
                    {
                        names.add(pytext::title(&place), 1);
                    }
                }
            }
            for label in personal_awards(segment, &lines, family, &events, t) {
                // Round awards need the owner's name. See player_events::owner.
                if !ROUND_AWARDS.contains(&label) || (labels.contains_key(label) && game != "valorant") {
                    labels.insert(label, "player");
                }
            }
        }
        let watching = re!(start, r"(?:spectating|spectator|watching player|kill cam|killcam)\b");
        if lines.iter().any(|line| watching.matches(line)) {
            spectating_until = t + 2.0;
        }
        let banner = text(&sample.signals, "banner");
        if RESULTS.contains(&banner) && !labels.contains_key(banner) {
            // Not proof alone. `corroborate` makes it an event if the vision model read it too.
            observations.push(vec![t.into(), banner.into(), "match".into()]);
        }
        if t <= spectating_until {
            // A death notice still belongs to the player during their own kill cam.
            labels.retain(|label, scope| *scope == "match" || *label == "death");
            events.retain(|event| number(event.get("start")) != t || event["scope"] != "player");
        }
        for (label, scope) in labels {
            let result = if RESULTS.contains(&label) { result } else { "" };
            let extra = result_extra(result);
            let mut row = vec![t.into(), label.into(), scope.into()];
            if !extra.is_empty() {
                row.push(extra.clone().into());
            }
            observations.push(row);
            let (before, after) = gaps(game, label, result);
            let run = recent.entry((label, scope, result)).or_insert((-100.0, t, false));
            if t - run.0 > if run.2 { after } else { before } {
                (run.1, run.2) = (t, false);
            }
            if !run.2 && t > run.1 {
                // A notice already up in the first frame is from before the clip.
                if !MOMENTS.contains(&label) || run.1 > samples[0].time {
                    events.push(event(label, run.1.into(), scope, "HUD", &extra));
                }
                run.2 = true;
            }
            run.0 = t;
        }
    }
    // A kill counted by its victim replaces the plain reading of the same notice.
    let at = |event: &Json| number(event.get("start"));
    let kills = |source: &'static str| move |event: &Json| event["type"] == "kill" && event["source"] == source;
    let by_name: Vec<f64> = events.iter().filter(|event| kills("personal award")(event)).map(at).collect();
    events.retain(|event| !kills("HUD")(event) || by_name.iter().all(|t| (at(event) - t).abs() > 2.0));
    attach(&mut events, &mut observations, samples, &causes);
    if !cataloged && text(&context, "map").is_empty() {
        let name = confirmed(&names);
        if !name.is_empty() {
            context.insert("map".into(), name.into());
            context.insert("map_source".into(), "HUD".into());
        }
    }
    let race = confirmed(&races);
    let mut facts = object(json!({"events": resolve(events)}));
    facts.extend(context);
    if !race.is_empty() {
        facts.insert("race_name".into(), race.into());
    }
    facts.extend(object(json!({
        "target": confirmed(&targets), "ocr": true, "observations": observations, "game": game,
    })));
    facts
}

/// The rest of a one-line "Eliminated by name" notice, as printed.
fn killer(raw: &str) -> String {
    const NOTICE: &str = r"^\W*(?:you were )?(?:eliminated|killed|defeated|slain) by[: ]+(\S.*)$";
    let found = re!(search_any_case, NOTICE).find(raw);
    found.map(|found| player_events::clean_name(group(&found, 1))).unwrap_or_default()
}

/// Add who earned a named banner and what caused a death, when proven.
fn attach(events: &mut [Json], observations: &mut [Vec<Json>], samples: &[Sample], causes: &[Sample]) {
    let applies = |label: &str| label == "death" || player_events::AWARDS.contains(&label);
    let extra = |label: &str, start: f64, end: f64| {
        let (field, value) = if label == "death" {
            ("detail", player_events::cause(causes, start - 0.5, start + 6.0))
        } else {
            ("owner", player_events::owner(samples, start, end))
        };
        let found = (!value.is_empty()).then(|| (field.to_string(), value.into()));
        found.into_iter().collect::<Object>()
    };
    let scope =
        |extra: &Object| extra.get("owner").map(|owner| Json::from(if owner == "you" { "player" } else { "match" }));
    for event in events.iter_mut().filter_map(Json::as_object_mut) {
        let (label, start) = (text(event, "type").to_string(), start(event));
        if !applies(&label) {
            continue;
        }
        let mut end = start;
        for row in observations.iter() {
            let t = number(row.first());
            if row[1] == label.as_str() && end <= t && t <= end + 2.0 {
                end = t;
            }
        }
        let extra = extra(&label, start, end);
        if let Some(scope) = scope(&extra) {
            event.insert("scope".into(), scope);
        }
        event.extend(extra);
    }
    for row in observations {
        let label = row[1].as_str().unwrap_or("").to_string();
        if applies(&label) {
            let t = number(row.first());
            let extra = extra(&label, t, t + 1.0);
            if let Some(scope) = scope(&extra) {
                row[2] = scope;
            }
            row.push(extra.into());
        }
    }
}

/// Sort the events and drop those another one already covers.
fn resolve(events: Vec<Json>) -> Vec<Json> {
    let mut events: Vec<Object> = events.into_iter().map(object).collect();
    events.sort_by(|a, b| start(a).total_cmp(&start(b)));
    let same = |a: &Object, b: &Object| a["type"] == b["type"];
    let apart = |a: &Object, b: &Object| (start(a) - start(b)).abs();
    let replay = events.iter().any(|event| event["type"] == "match replay");
    let mut result: Vec<&Object> = vec![];
    for event in &events {
        let own = |other: &&Object| other["scope"] == "player" && same(other, event) && apart(other, event) < 3.0;
        let lasting = matches!(
            text(event, "type"),
            "buy phase" | "match replay" | "quick match" | "timed challenge" | "match point"
        );
        let covered = event["scope"] == "match" && events.iter().any(|other| own(&other))
            || replay && event["scope"] == "player"
            || lasting && result.iter().any(|other| same(other, event) && start(event) - start(other) < 25.0)
            || event["type"] == "kill"
                && result
                    .iter()
                    .any(|other| same(other, event) && other["source"] != event["source"] && apart(other, event) < 2.0);
        if !covered {
            result.push(event);
        }
    }
    result.into_iter().cloned().map(Json::from).collect()
}

/// Every distinct line once, with the samples that showed it.
///
/// This keeps rule changes replayable without the source drive. It holds chat and player
/// names, so it stays in the stored result and out of `describe`.
pub fn pack(samples: &[Sample]) -> Json {
    let mut lines: IndexSet<&str> = IndexSet::new();
    let mut seen: Vec<Vec<usize>> = vec![];
    let mut signals = Object::new();
    for (i, sample) in samples.iter().enumerate() {
        let text = sample.text.iter().map(|line| strip(line));
        let text = unique(text.filter(|line| re!(search, r"\w{2}|\d").matches(line)));
        seen.push(text.into_iter().map(|line| lines.insert_full(line).0).collect());
        let kept = sample.signals.iter().filter(|(_, value)| truthy(value));
        let kept: Object = kept.map(|(key, value)| (key.clone(), value.clone())).collect();
        if !kept.is_empty() {
            signals.insert(i.to_string(), kept.into());
        }
    }
    json!({"v": 1, "lines": lines.iter().collect::<Vec<_>>(), "at": seen, "signals": signals})
}

/// The samples of a stored result. Python's default interval is 0.5.
pub fn unpack(raw: &Object, interval: f64) -> Vec<Sample> {
    let lines = list(raw, "lines");
    let signals = |i: usize| raw["signals"].get(i.to_string()).and_then(Json::as_object).cloned();
    let line = |k: &Json| lines[number(Some(k)) as usize].as_str().unwrap_or("").to_string();
    let samples = list(raw, "at").iter().enumerate().map(|(i, at)| Sample {
        time: i as f64 * interval,
        text: at.as_array().into_iter().flatten().map(line).collect(),
        signals: signals(i).unwrap_or_default(),
    });
    samples.collect()
}

/// Groups of frames in which the vision model read a Valorant result that supports itself.
///
/// One bare word can be a misread. Requires the banner's own subtitle or the same outcome
/// in the next group, and never a contradictory reading. `corroborate` also wants a trace of
/// the banner in the on-screen text.
fn round_results(segments: &[ClipEvidence]) -> Vec<(usize, &'static str)> {
    let lines = |part: &ClipEvidence| -> BTreeSet<String> {
        part.onscreen_text.iter().flat_map(|text| pytext::splitlines(text)).map(normalize).collect()
    };
    let readings: Vec<BTreeSet<String>> = segments.iter().map(lines).collect();
    let mut found = vec![];
    let mut index = 0;
    while index < readings.len() {
        let reading = &readings[index];
        let (word, label, subtitle) = match (reading.contains("won"), reading.contains("lost")) {
            (true, false) => ("won", "victory", re!(full, "(?:enemy|round) team eliminat(?:ed|ion)")),
            (false, true) => ("lost", "defeat", re!(full, "team eliminated")),
            _ => {
                index += 1;
                continue;
            }
        };
        let following = readings.get(index + 1);
        if following.is_some_and(|next| next.contains(word) || next.contains(label))
            || reading.iter().any(|line| subtitle.matches(line))
        {
            found.push((index, label));
            // The banner stays up across groups. Report it once.
            while readings.get(index + 1).is_some_and(|next| next.contains(word)) {
                index += 1;
            }
        }
        index += 1;
    }
    found
}

/// Whether the on-screen reader saw something close to this notice.
///
/// The vision model can write a likely phrase that is not on screen, and can write it
/// twice. Of 36 clips, 0.7 kept every real trace. Unrelated text reached it in about 1 of
/// 100 windows. A phrase printed whole inside a longer line, such as "MATCH REPLAY 01:22 /
/// 14:30", also counts. One word does not.
fn traced(hud: &Object, label: &str, start: f64, end: f64) -> bool {
    let phrases = match label {
        "victory" => &["won", "enemy team eliminated", "round team elimination"][..],
        "defeat" => &["lost", "team eliminated"],
        _ => &[label],
    };
    let Some(raw) = hud.get("raw").and_then(Json::as_object) else { return false };
    let (at, lines) = (list(raw, "at"), list(raw, "lines"));
    let end = ((end * 2.0) as usize).min(at.len());
    let shown = &at[((start * 2.0).max(0.0) as usize).min(end)..end];
    let seen: BTreeSet<usize> =
        shown.iter().filter_map(Json::as_array).flatten().map(|k| number(Some(k)) as usize).collect();
    let texts = seen.into_iter().map(|k| normalize(lines[k].as_str().unwrap_or("")));
    texts.filter(|text| text.chars().count() >= 3).any(|text| {
        phrases.iter().any(|phrase| {
            pytext::ratio(&text, phrase) >= 0.7
                || phrase.contains(' ') && format!(" {text} ").contains(&format!(" {phrase} "))
        })
    })
}

/// Adds announcements that the frames and the vision model agree on.
pub fn corroborate(hud: &Object, segments: &[ClipEvidence], seconds_per_segment: f64) -> Object {
    let game = text(hud, "game");
    let mut events = list(hud, "events").to_vec();
    let is = |event: &Json, label: &str| event["type"] == label;
    let at = |event: &Json| number(event.get("start"));
    let label = |line: &String| {
        let meaning = || Some(notices::meaning(game, &normalize(line), !has_small(line)));
        classify(line).or_else(meaning).filter(|label| !label.is_empty())
    };
    let seen: Vec<Vec<Option<&str>>> =
        segments.iter().map(|segment| segment.onscreen_text.iter().map(label).collect()).collect();
    let traced = |label: &str, start: f64| traced(hud, label, start - 1.0, start + 2.0 * seconds_per_segment + 1.0);
    let mut runs: HashMap<(&str, &str), (f64, f64)> = HashMap::new();
    let none = Object::new();
    for row in list(hud, "observations") {
        let (t, label) = (number(row.get(0)), row[1].as_str().unwrap_or(""));
        let extra = row.get(3).and_then(Json::as_object).unwrap_or(&none);
        let result = text(extra, "result");
        let run = runs.entry((label, result)).or_insert((t, t));
        if t - run.1 > gaps(game, label, result).1 {
            run.0 = t;
        }
        run.1 = t;
        let first = run.0;
        let agreed = seen.get(quotient(t, seconds_per_segment)).is_some_and(|seen| seen.contains(&Some(label)));
        if !agreed || MOMENTS.contains(&label) && first == 0.0 {
            continue;
        }
        // One unbroken notice is one event, however long it stays up.
        if !events.iter().any(|event| is(event, label) && first - 8.0 < at(event) && at(event) < t + 8.0) {
            events.push(event(label, row[0].clone(), row[2].as_str().unwrap_or(""), "HUD + vision", extra));
        }
    }
    if game == "valorant" {
        for (index, label) in round_results(segments) {
            let start = index as f64 * seconds_per_segment;
            // Direct HUD text wins, including when it shows the other result.
            let read = |event: &Json| RESULTS.iter().any(|label| is(event, label)) && (at(event) - start).abs() < 12.0;
            if !events.iter().any(read) && traced(label, start) {
                events.push(event(label, start.into(), "match", "vision", &result_extra("round")));
            }
        }
    }
    for label in ["buy phase", "match replay", "quick match"] {
        if label == "buy phase" && family(game) != "shooter" {
            continue;
        }
        let hits: Vec<usize> = (0..seen.len()).filter(|i| seen[*i].contains(&Some(label))).collect();
        let Some(&first) = hits.first() else { continue };
        let lasting = hits.windows(2).any(|pair| pair[1] == pair[0] + 1);
        let map = text(hud, "map");
        let on_map = || segments[first].onscreen_text.iter().any(|line| normalize(line) == normalize(map));
        if !lasting && !(label == "match replay" && !map.is_empty() && on_map()) {
            continue;
        }
        let start = first as f64 * seconds_per_segment;
        if !events.iter().any(|event| is(event, label)) && traced(label, start) {
            events.push(event(label, start.into(), "match", "vision", &none));
        }
    }
    let mut hud = hud.clone();
    hud.insert("events".into(), resolve(events).into());
    hud
}

/// Adds the events that the recorder marked and that no reader found.
pub fn recorded(hud: &Object, recording: &Object) -> Object {
    let markers = recording.get("media").and_then(Json::as_object).map_or(&[][..], |media| list(media, "markers"));
    let added = notices::marked(hud, markers, normalize);
    let mut hud = hud.clone();
    if added.is_empty() {
        return hud;
    }
    let mut events = list(&hud, "events").to_vec();
    for (label, t, scope, round) in added {
        events.push(event(label, t.into(), scope, "recorder", &result_extra(if round { "round" } else { "" })));
    }
    events.sort_by(|a, b| number(a.get("start")).total_cmp(&number(b.get("start"))));
    hud.insert("events".into(), events.into());
    hud
}

/// Copy an event without free text, which can be another player's name.
fn public(event: &Object, game: &str) -> Object {
    let kept = event.iter().filter(|(key, value)| match value {
        _ if matches!(key.as_str(), "type" | "start" | "end" | "title" | "source" | "scope") => true,
        // An event may say in different fields whether it closed a round or a match.
        Json::String(mark) => {
            matches!(casefold(mark).as_str(), "match" | "round" | "you" | "teammate" | "enemy" | "player")
        }
        Json::Array(_) | Json::Object(_) => false,
        _ => true,
    });
    let mut copy: Object = kept.map(|(key, value)| (key.clone(), value.clone())).collect();
    let detail = places::killer(game, text(event, "detail"));
    if !detail.is_empty() {
        copy.insert("detail".into(), detail.into());
    }
    copy
}

/// The banner's own words, kept in the stored samples, beside a Fortnite win.
fn royale(hud: &Object, won: f64) -> bool {
    let Some(raw) = hud.get("raw").and_then(Json::as_object) else { return false };
    let lines = list(raw, "lines");
    let banner = |k: &Json| normalize(lines[number(Some(k)) as usize].as_str().unwrap_or("")) == "victory royale";
    list(raw, "at")
        .iter()
        .enumerate()
        .any(|(i, shown)| (i as f64 / 2.0 - won).abs() <= 3.0 && shown.as_array().into_iter().flatten().any(banner))
}

/// Two seconds after the event starts, but not after the clip. Python keeps a whole number whole.
fn end(event: &Object, duration: f64) -> Json {
    match event.get("start").and_then(Json::as_i64) {
        Some(start) if ((start + 2) as f64) < duration => (start + 2).into(),
        _ => duration.min(start(event) + 2.0).into(),
    }
}

/// The map a result belongs to. A summary screen still shows the previous match.
fn result_map(hud: &Object, event: &Object, name: &str) -> String {
    let t = start(event);
    if text(event, "level") == "round" {
        return name.into();
    }
    let around = |span: &&Object| start(span) - 3.0 <= t && t <= number(span.get("end")) + 3.0;
    if let Some(span) = objects(hud, "summary_maps").iter().find(|span| around(span)) {
        return text(span, "name").into();
    }
    let later = objects(hud, "events").iter().any(|e| text(e, "type") == "buy phase" && start(e) - t > 20.0);
    let seen = objects(hud, "areas").into_iter().map(start).reduce(f64::min);
    if later && seen.is_some_and(|seen| seen > t + 5.0) { String::new() } else { name.into() }
}

/// Adds the title, events, map and tags to the synthesis result. Only structured facts
/// are displayed. The verbatim transcript is kept separately.
pub fn describe(metadata: &Object, game: &str, recording: &Object, hud: &Object, duration: f64) -> Object {
    let folded = casefold(game);
    let mut recorded = text(recording, "map");
    if let Some(names) = places::TITLES.get(&folded) {
        recorded = names.get(&places::key(recorded)).map_or("", String::as_str);
    }
    let mut name = if recorded.is_empty() { text(hud, "map") } else { recorded };
    if matches!(family(game), "racing" | "sports") || titles::PLACEHOLDERS.contains(&casefold(name).as_str()) {
        name = "";
    }
    let when = text(recording, "recorded_at");

    let mut events: Vec<Object> = vec![];
    for source in objects(hud, "events") {
        if text(source, "source") == "kill feed" {
            continue;
        }
        let mut event = public(source, game);
        let kind = text(source, "type");
        event.insert("end".into(), end(&event, duration));
        event.insert("kind".into(), kind.into());
        if RESULTS.contains(&kind) {
            let level = titles::level(source);
            if !level.is_empty() {
                event.insert("level".into(), level.into());
            }
            if folded == "fortnite" && kind == "victory" && royale(hud, start(&event)) {
                event.insert("title".into(), "Victory Royale".into());
                event.insert("level".into(), "match".into());
            }
            let played = result_map(hud, &event, name);
            if played != name {
                let named = !played.is_empty();
                event.insert("map".into(), played.into());
                if named {
                    event.insert("level".into(), "match".into()); // Only the summary of a finished match names it.
                }
            }
        }
        events.push(event);
    }
    let mut context = places::describe(game, name, hud);
    let island = text(hud, "island_code");
    if !island.is_empty() {
        context.insert("island_code".into(), island.into());
    }
    let areas = objects(&context, "areas");
    for event in &mut events {
        let t = start(event);
        let around = areas.iter().filter(|span| start(span) <= t && t <= number(span.get("end")) + 0.5);
        if let [area] = unique(around.map(|span| text(span, "name")))[..] {
            event.insert("area".into(), area.into());
        }
    }
    let events: Vec<Json> = events.into_iter().map(Json::from).collect();
    // Callouts from another map were already removed from the described areas.
    let mut facts = hud.clone();
    facts.insert("areas".into(), context["areas"].clone());
    let title = titles::clip_title(game, name, when, &events, &facts);

    let each = |field: &str| unique(events.iter().map(|event| event[field].as_str().unwrap_or("")));
    let (details, labels) = (each("title"), each("type"));
    let locations = unique(areas.iter().map(|span| text(span, "name")));
    let map_source = match (name, recorded) {
        ("", _) => "",
        (_, "") => text(hud, "map_source"),
        _ => "recorder",
    };
    let mut headline = title.clone();
    if !name.is_empty() && !casefold(&title).contains(&casefold(name)) {
        headline += &format!(" · {name}");
    }
    if matches!(map_source, "callouts" | "minimap" | "minimap + callouts" | "objective") {
        headline += " (inferred map)";
    }
    let setting = text(&context, "setting");
    let mut printed = vec![game, setting];
    printed.extend(texts(&context, "modes"));
    printed.extend(texts(&context, "activities"));
    printed.extend([text(hud, "race_name"), text(&context, "car"), text(&context, "progress")]);
    let known = casefold(&headline);
    let mut summary = headline;
    for value in printed {
        if !value.is_empty() && !known.contains(&casefold(value)) {
            summary += &format!(" · {value}");
        }
    }
    if let Some(objective) = texts(&context, "objectives").first().filter(|objective| !title.contains(**objective)) {
        summary += &format!(" · {objective}");
    }
    if !island.is_empty() {
        summary += &format!(" · Island {island}");
    }
    let mut timed = vec![];
    for event in events.iter().filter_map(Json::as_object) {
        if matches!(text(event, "type"), "buy phase" | "round start" | "quick match") {
            continue;
        }
        let notes = ["detail", "area", "map"].map(|field| text(event, field));
        let notes: Vec<&str> = notes.into_iter().filter(|note| !note.is_empty()).collect();
        let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) };
        let t = start(event) as i64;
        timed.push(format!("{}:{:02} {}{notes}", t / 60, t % 60, text(event, "title")));
    }
    if !timed.is_empty() {
        timed.truncate(10);
        summary += &format!("\n{}", timed.join("  ·  "));
    }
    let deaths = texts(&context, "death_places");
    if !deaths.is_empty() {
        summary += &format!("\nDied at {}.", deaths.join("; "));
    }
    if !locations.is_empty() {
        let shown = &locations[..locations.len().min(8)];
        summary += &format!("\nLocations shown include {}.", shown.join(", "));
    }
    let places = [name, setting].into_iter().chain(locations.iter().copied()).filter(|place| !place.is_empty());

    let stored = |key: &str, otherwise: Json| recording.get(key).cloned().unwrap_or(otherwise);
    let mut highlights = object(json!({"events": events, "title": title, "map_name": name}));
    for key in ["race_name", "target"] {
        if let Some(value) = hud.get(key).filter(|value| truthy(value)) {
            highlights.insert(key.into(), value.clone());
        }
    }
    highlights.extend(context.clone());
    highlights.extend(object(json!({
        "media": stored("media", json!({})),
        "game_source": text(hud, "game_source"),
        "map_source": map_source,
        "recorded_at": when,
        "date_source": stored("date_source", "".into()),
        "audio_tracks": stored("tracks", json!([])),
        "hud_available": hud["ocr"],
    })));
    let mut metadata = metadata.clone();
    metadata.extend(object(json!({
        "game": game,
        "summary": summary,
        "tags": labels.join(", "),
        "notable": details.join(" | "),
        "characters": "",
        "locations": places.collect::<Vec<_>>().join(" | "),
        "onscreen_text": details.join(" | "),
        "highlights": highlights,
    })));
    metadata
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_whole_lines() {
        assert_eq!(classify("  ENEMY TEAM, wiped! "), Some("team wipe"));
        assert_eq!(classify("eliminated by"), Some("death"));
        assert_eq!((award("ACE"), award("Ace")), ("ace", ""));
    }
}
