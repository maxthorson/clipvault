//! `titles.py`: the title of a clip, assembled only from timed evidence and stored facts.
//!
//! Speech and generated captions never reach this module. A phrase appears only when
//! an event, a place or a setting on screen supports it. Unknown details are left out.

use std::collections::BTreeSet;
use std::ptr;

use cv_core::pytext::{self, capitalize, casefold, first_max, is_digit, squeeze, truthy, unique, upper};
use cv_core::{Json, Object};
use indexmap::IndexMap;

use crate::data::{list, number, objects, start, text, texts};
use crate::games;
use crate::re::re;

/// A card shows one line of 248 points.
const WIDTH: usize = 244;
/// Letters of its 13 point bold heading that are 3, 4, 5... points wide.
const LETTERS: &[&str] = &[
    " ",
    "',./:Iijl·",
    "ft",
    "-r",
    "1svxz",
    "27EFJLabcdeghknopquy",
    "0345689ABKPRSTVXYZ",
    "CDGHNOQU",
    "w",
    "Mm",
    "W",
];
/// Rounds decide these matches, so a result banner normally closes one round.
const ROUND_GAMES: &[&str] = &["valorant", "counter-strike 2", "counter-strike global offensive"];
/// True of most clips, or only a menu. Never worth a title.
const NOISE: &[&str] = &["buy phase", "round start", "respawn", "match replay", "quick match"];
/// Menus and lobbies print these too, so alone they do not say what was played.
const MENUS: &[&str] =
    &["match history", "competitive", "ranked", "unrated", "unranked", "quick match", "quick play"];
/// Names that are no map.
pub(crate) const PLACEHOLDERS: &[&str] = &["loading", "lobby", "menu"];
const AWARDS: &[&str] = &["ace", "clutch", "team ace"];
/// (medal, how a title says it, kills it stands for)
const MULTIKILLS: &[(&str, &str, usize)] = &[
    ("penta kill", "Pentakill", 5),
    ("quad kill", "Quad kill", 4),
    ("triple kill", "Triple kill", 3),
    ("double kill", "Double kill", 2),
];
pub(crate) const RESULTS: &[&str] = &["victory", "defeat"];
const PLANTS: &[&str] = &["spike planted", "bomb planted"];
const DEFUSES: &[&str] = &["spike defused", "bomb defused"];

// All in seconds. A result this long after the last fight still closes the same
// round, because a new round would show its own banners. A plant lasts 45 seconds.
const LINK: f64 = 60.0;
const FUSE: f64 = 45.0;
const AFTERMATH: f64 = 7.0;
const QUICK: f64 = 3.0;
const TRADE: f64 = 2.0;

const CREATURES: &[&str] = &[
    "zombie",
    "skeleton",
    "creeper",
    "spider",
    "enderman",
    "witch",
    "blaze",
    "ghast",
    "hoglin",
    "zoglin",
    "piglin",
    "drowned",
    "husk",
    "stray",
    "phantom",
    "pillager",
    "vindicator",
    "evoker",
    "ravager",
    "vex",
    "slime",
    "silverfish",
    "guardian",
    "shulker",
    "wolf",
    "bee",
    "breeze",
    "bogged",
    "goat",
    "llama",
    "wither skeleton",
    "cave spider",
    "magma cube",
    "piglin brute",
    "zombified piglin",
    "elder guardian",
    "zombie villager",
    "iron golem",
    "polar bear",
];
const UNIQUE: &[&str] = &["ender dragon", "wither", "warden"];
const CAUSES: &[&str] =
    &["lava", "fire", "fall damage", "the void", "the storm", "poison", "hunger", "suffocation"];
const VERBS: &[&str] = &[
    "fell",
    "drowned",
    "burned",
    "blew",
    "tried",
    "hit",
    "starved",
    "suffocated",
    "froze",
    "went",
    "walked",
    "withered",
    "experienced",
    "discovered",
];

type Event<'a> = &'a Object;

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 { one.into() } else { format!("{number} {many}") }
}

fn article(word: &str) -> String {
    let vowel = casefold(word).starts_with(['a', 'e', 'i', 'o', 'u']) || word.is_empty();
    format!("{} {word}", if vowel { "an" } else { "a" })
}

fn kind(event: &Object) -> &str {
    text(event, "type")
}

/// An action by the recording player.
fn is(event: Event, wanted: &str) -> bool {
    kind(event) == wanted && event.get("scope").is_none_or(|scope| scope == "player")
}

/// "you", "teammate", "enemy" or "".
fn owner(event: &Object) -> &str {
    match text(event, "owner") {
        owner @ ("you" | "teammate" | "enemy") => owner,
        _ if text(event, "scope") == "player" => "you",
        _ => "",
    }
}

/// "match", "round" or "" for a result.
pub fn level(event: &Object) -> &'static str {
    if casefold(&event.get("title").map(pytext::str).unwrap_or_default()).contains("royale") {
        return "match";
    }
    let told = event.iter().filter(|(key, _)| !matches!(key.as_str(), "scope" | "area" | "detail" | "map"));
    let marks: Vec<String> = told.filter_map(|(_, value)| value.as_str()).map(casefold).collect();
    if text(event, "scope") == "round" || marks.iter().any(|mark| mark == "round" || mark.starts_with("round ")) {
        return "round";
    }
    let result = re!(start, r"match (?:won|lost|win|loss|victory|defeat|result)\b");
    if marks.iter().any(|mark| mark == "match" || result.matches(mark)) { "match" } else { "" }
}

/// Name a place only if every key moment was recorded there.
fn place_of(events: &[Event], rounds: bool) -> String {
    let areas: BTreeSet<&str> = events.iter().map(|event| text(event, "area")).collect();
    let sites: BTreeSet<&str> = areas.iter().filter_map(|area| pytext::split(area).first().copied()).collect();
    match (areas.first(), sites.first()) {
        _ if areas.contains("") => String::new(),
        (Some(area), _) if areas.len() == 1 => format!(" at {area}"),
        (_, Some(site)) if rounds && sites.len() == 1 && matches!(*site, "A" | "B" | "C" | "Mid") => {
            format!(" around {site}")
        }
        _ => String::new(),
    }
}

/// The HUD often drops its label as the player falls. Use the last one, loosely.
fn fall(death: Event, areas: &[&Object]) -> String {
    let area = text(death, "area");
    if !area.is_empty() {
        return format!(" at {area}");
    }
    let t = start(death);
    let recent = areas.iter().filter(|span| start(span) <= t && number(span.get("end")) >= t - 2.0);
    let names: BTreeSet<&str> = recent.map(|span| text(span, "name")).collect();
    match names.first() {
        Some(name) if names.len() == 1 => format!(" near {name}"),
        _ => String::new(),
    }
}

/// What killed the player, as printed on screen.
fn cause(death: Event) -> String {
    let detail = squeeze(text(death, "detail"));
    let detail = re!(search_any_case, "^was [a-z ]+? by ").replace(detail.trim_end_matches(['.', '!']), "");
    let words = casefold(&detail);
    if !(2..=32).contains(&detail.chars().count()) || words.starts_with("was ") {
        return String::new();
    }
    let known = |names: &[&str]| names.contains(&words.as_str());
    if pytext::split(&words).first().is_some_and(|verb| VERBS.contains(verb)) {
        let first = detail.chars().next().unwrap();
        return upper(&first.to_string()) + &detail[first.len_utf8()..];
    }
    if known(CAUSES) {
        return format!("Died to {words}");
    }
    if known(UNIQUE) {
        return format!("Killed by the {detail}");
    }
    if known(CREATURES) {
        return format!("Killed by {}", article(&detail));
    }
    String::new() // Any other name may be a person. Leave them out of the title.
}

fn width(text: &str) -> usize {
    text.chars().map(|c| LETTERS.iter().position(|letters| letters.contains(c)).map_or(10, |i| i + 3)).sum()
}

/// The first wording that fits a card, or the shortest one.
fn fit<T: Into<String>>(choices: impl IntoIterator<Item = T>) -> String {
    let choices: Vec<String> = choices.into_iter().map(T::into).collect();
    let fitting = choices.iter().find(|choice| width(choice) <= WIDTH);
    fitting.or_else(|| choices.iter().min_by_key(|choice| width(choice))).cloned().unwrap_or_default()
}

/// Drop the map first, which the card also shows, then the place, then the ending.
fn compose(leads: &[String], spot: &str, on: &str, ending: &str) -> String {
    let mut choices = vec![];
    for spot in [spot, ""] {
        for lead in leads {
            choices.extend([on, ""].map(|shown| format!("{lead}{spot}{shown}{ending}")));
        }
    }
    let shortest = &leads[leads.len() - 1];
    choices.extend([format!("{shortest}{on}"), shortest.clone()]);
    fit(choices)
}

/// Context for a title without a map: the mode in play, or else the game.
fn setting(game: &str, facts: &Object) -> String {
    let modes: Vec<&str> =
        texts(facts, "modes").into_iter().filter(|mode| !MENUS.contains(&casefold(mode).as_str())).collect();
    match modes[..] {
        [mode] if !texts(facts, "activities").contains(&"Matchmaking") => {
            let key = games::key(game);
            if key.starts_with("overwatch") || key.starts_with("marvel rivals") {
                format!(" in {} match", article(mode))
            } else {
                format!(" in {mode}")
            }
        }
        _ if game != "Unknown" => format!(" in {game}"),
        _ => String::new(),
    }
}

/// Split a clip wherever a new round or a new life begins.
fn spans<'a>(events: &[Event<'a>], rounds: bool) -> Vec<Vec<Event<'a>>> {
    let mut spans = vec![];
    let mut current: Vec<Event> = vec![];
    let (mut closed, mut dead) = (None, false);
    for &event in events {
        let (kind, start) = (kind(event), start(event));
        let new_round = rounds
            && (matches!(kind, "buy phase" | "round start")
                || closed.is_some_and(|closed| start - closed > AFTERMATH));
        let new_life = dead && (is(event, "kill") || is(event, "death"));
        // Match point replaces the buy phase banner at the start of the same round.
        let quiet = |event: &Event| NOISE.contains(&self::kind(event)) || self::kind(event) == "match point";
        let waiting = kind == "buy phase" && current.iter().all(quiet);
        if !current.is_empty() && (new_round && !waiting || new_life) {
            spans.push(std::mem::take(&mut current));
            (closed, dead) = (None, false);
        }
        current.push(event);
        if closed.is_none() && (RESULTS.contains(&kind) || AWARDS.contains(&kind)) {
            closed = Some(start);
        }
        dead |= is(event, "death");
    }
    if !current.is_empty() {
        spans.push(current);
    }
    spans
}

/// How much a story matters, and its title.
type Story = (usize, String);

/// An ace or clutch banner names the feat, not always whose it was.
fn award_story(
    award: Event,
    kills: &[Event],
    death: Option<Event>,
    on: &str,
    rounds: bool,
    matched: Option<Event>,
) -> Story {
    let (kind, owner, at) = (kind(award), owner(award), start(award));
    let ends = matched.filter(|result| start(result) >= at);
    let ending = ends.map(|result| outcome(result, false)).unwrap_or_default();
    if owner == "you" && kind != "team ace" {
        let verb = if kind == "ace" { "aced" } else { "clutched" };
        if ending == ", match won" && ends.is_some_and(|result| start(result) - at <= AFTERMATH * 2.0) {
            let title = fit([
                format!("You {verb} to win the match{on}"),
                format!("You {verb} to win{on}"),
                format!("You {verb} to win the match"),
            ]);
            return (200, title);
        }
        let mut leads = vec![format!("You {verb}")];
        if kind == "clutch" && kills.len() > 1 {
            leads.insert(0, format!("You {verb} with {} kills", kills.len()));
        }
        let moments: Vec<Event> = [award].into_iter().chain(kills.iter().copied()).collect();
        return (200, compose(&leads, &place_of(&moments, rounds), on, &ending));
    }
    let named = matches!(owner, "teammate" | "enemy");
    let noun = if named { format!("{owner} {kind}") } else { kind.into() };
    let kills = kills.iter().filter(|kill| start(kill) <= at).count();
    let single = |lead: String| compose(&[lead], "", on, &ending);
    let lead = if death.is_some_and(|death| start(death) <= at) {
        if kills == 0 && named {
            return (60, single(format!("{} after your death", capitalize(&noun))));
        }
        if kills > 0 { count(kills, "Kill", "kills") + " and a death" } else { "Died".into() }
    } else if kills > 0 {
        count(kills, "Kill", "kills")
    } else if !named && kind != "team ace" && rounds {
        return (45, single(format!("{} round", capitalize(kind))));
    } else {
        let lead = if named || kind == "team ace" { noun } else { article(kind) };
        return (45, single(capitalize(&lead)));
    };
    (60 + 10 * kills, single(format!("{lead}, then {}", article(&noun))))
}

/// How a story ended, worded only as strongly as the banner allows.
fn outcome(result: Event, rounds: bool) -> String {
    let won = kind(result) == "victory";
    match level(result) {
        "" if !rounds => format!(", then a {}", if won { "win" } else { "loss" }),
        level => {
            let scale = if level.is_empty() { "round" } else { level };
            format!(", {scale} {}", if won { "won" } else { "lost" })
        }
    }
}

/// Describe one round or life.
fn story(span: &[Event], on: &str, areas: &[&Object], rounds: bool, matched: Option<Event>) -> Story {
    let first = |kinds: &[&str]| span.iter().copied().find(|event| kinds.contains(&kind(event)));
    let kills: Vec<Event> = span.iter().copied().filter(|event| is(event, "kill")).collect();
    let death = span.iter().copied().find(|event| is(event, "death"));
    if let Some(award) = AWARDS.iter().find_map(|award| first(&[award])) {
        return award_story(award, &kills, death, on, rounds, matched);
    }
    let (result, plant, defuse) = (first(RESULTS), first(PLANTS), first(DEFUSES));

    let Some(opening) = kills.first().copied().or(death) else {
        return if let Some(result) = result {
            bare_result(result, plant, defuse, on, rounds)
        } else if let Some(defuse) = defuse {
            (10, text(defuse, "title").to_string() + on)
        } else if let Some(plant) = plant {
            (6, text(plant, "title").to_string() + on)
        } else if first(&["match point"]).is_some() {
            (5, format!("Match point{on}"))
        } else {
            (0, String::new())
        };
    };
    let begin = start(opening);
    let last = start(death.or(kills.last().copied()).unwrap());
    let planted = plant.is_some_and(|plant| 0.0 < begin - start(plant) && begin - start(plant) <= FUSE);
    let after = if planted { " after the plant" } else { "" };
    // Banners and kill notices of one moment are often read in either order.
    let near = |result: &Event| {
        matched.is_some_and(|matched| ptr::eq(matched, *result))
            || (-QUICK..=LINK).contains(&(start(result) - last))
    };
    let closing = matched.filter(|matched| last <= start(matched) + QUICK).or(result);
    let ending = if let Some(closing) = closing.filter(near) {
        outcome(closing, rounds)
    } else if first(&["match point"]).is_some() {
        ", match point".into()
    } else if let Some(defuse) = defuse.filter(|defuse| (0.0..=FUSE).contains(&(start(defuse) - last))) {
        format!(", {}", kind(defuse))
    } else {
        String::new()
    };

    if kills.is_empty() {
        let death = death.unwrap();
        let cause = cause(death);
        let weight = if cause.is_empty() { 14 } else { 20 };
        let leads =
            if cause.is_empty() { unique([format!("Died{after}"), "Died".into()]) } else { vec![cause] };
        return (weight, compose(&leads, &fall(death, areas), on, &ending));
    }
    let total = count(kills.len(), "Kill", "kills");
    let mut counts = vec![total.clone()];
    if kills.len() > 1 && kills.windows(2).all(|pair| start(pair[1]) - start(pair[0]) <= QUICK) {
        counts.insert(0, format!("{} quick kills", kills.len()));
    }
    let moments: Vec<Event> = kills.iter().copied().chain(death).collect();
    let leads = if death.is_none() {
        let tails = unique([after, ""]);
        tails.iter().flat_map(|tail| counts.iter().map(move |lead| format!("{lead}{tail}"))).collect()
    } else if kills.len() == 1 && last - begin <= TRADE {
        vec![format!("Traded kills{after}"), "Traded kills".into()]
    } else {
        let mut leads: Vec<String> = counts.iter().map(|lead| format!("{lead} before dying")).collect();
        if planted {
            leads.insert(0, format!("{total} after the plant, then died"));
        }
        leads
    };
    let won = result.is_some_and(|result| kind(result) == "victory");
    (20 + 12 * kills.len() + 4 * won as usize, compose(&leads, &place_of(&moments, rounds), on, &ending))
}

fn bare_result(result: Event, plant: Option<Event>, defuse: Option<Event>, on: &str, rounds: bool) -> Story {
    let won = kind(result) == "victory";
    let scale = level(result);
    let on = match result.get("map").map(|map| map.as_str().unwrap_or("")) {
        Some("") => String::new(),
        Some(map) => format!(" on {map}"),
        None => on.into(),
    };
    let since = |event: Option<Event>, most: f64| {
        event.is_some_and(|event| (0.0..=most).contains(&(start(result) - start(event))))
    };
    if scale == "match" {
        return (50, format!("Match {}{on}", if won { "won" } else { "lost" }));
    }
    if rounds && won && since(defuse, 4.0) {
        return (16, format!("Defuse won the round{on}"));
    }
    // The same words close a round, a control point or a whole match. Call it a
    // round only if the spike was in play or another buy phase follows.
    let live = since(plant, FUSE) || since(defuse, FUSE);
    if scale == "round" || rounds && (live || result.get("continues").is_some_and(truthy)) {
        return (12, format!("Round {}{on}", if won { "won" } else { "lost" }));
    }
    (12, format!("{}{on}", if won { "Win" } else { "Loss" }))
}

fn combat(game: &str, on: &str, events: &[Event], areas: &[&Object]) -> String {
    let rounds = ROUND_GAMES.contains(&casefold(game).as_str());
    let buys: Vec<f64> = events.iter().filter(|event| kind(event) == "buy phase").map(|event| start(event)).collect();
    let mut all: Vec<Object> = events.iter().map(|event| (*event).clone()).collect();
    for event in &mut all {
        let t = start(event);
        let continues = buys.iter().any(|buy| 0.0 < buy - t && buy - t <= 20.0);
        event.insert("continues".into(), continues.into());
    }
    // A death read in the same frame as a kill follows it.
    all.sort_by(|a, b| start(a).total_cmp(&start(b)).then(is(a, "death").cmp(&is(b, "death"))));
    let mut ordered: Vec<Event> = all.iter().collect();
    let kills: Vec<Event> = ordered.iter().copied().filter(|event| is(event, "kill")).collect();
    let deaths: Vec<Event> = ordered.iter().copied().filter(|event| is(event, "death")).collect();
    let closing = |event: &&Event| RESULTS.contains(&kind(event)) && level(event) == "match";
    let mut matched = ordered.iter().rfind(closing).copied();
    if let Some(result) = matched
        && kind(result) == "victory"
        && casefold(text(result, "title")).contains("royale")
    {
        let before = ordered.iter().filter(|e| start(e) <= start(result) + QUICK && owner(e) == "you");
        let medal = |event: Event| MULTIKILLS.iter().find(|row| row.0 == kind(event)).map_or(0, |row| row.2);
        let (counted, medals): (Vec<bool>, Vec<usize>) = before.map(|e| (is(e, "kill"), medal(e))).unzip();
        let counted = counted.into_iter().filter(|kill| *kill).count();
        let most = medals.into_iter().max().unwrap_or(0).max(counted);
        let mut leads = vec!["Victory Royale".to_string()];
        if most > 1 {
            leads.insert(0, format!("Victory Royale with {most} kills"));
        }
        return compose(&leads, "", on, "");
    }
    if let Some(result) = matched.filter(|result| result.contains_key("map")) {
        // That result closed an earlier match on another map.
        ordered.retain(|event| !ptr::eq(*event, result));
        matched = None;
        if kills.is_empty() && deaths.is_empty() {
            let lead = bare_result(result, None, None, on, rounds).1;
            // The card shows the map being played now, so name both.
            let map = text(result, "map");
            return match on.strip_prefix(" on ") {
                Some(now) if !map.is_empty() && !now.is_empty() && now != map => {
                    fit([format!("{lead}, then {now}"), lead])
                }
                _ => lead,
            };
        }
    }
    if let Some(result) = matched
        && !kills.iter().any(|kill| start(kill) <= start(result) + QUICK)
    {
        // Nothing else in the clip outranks the end of the match.
        if !ordered.iter().any(|event| AWARDS.contains(&kind(event)) && owner(event) == "you") {
            if kills.len() < 3 {
                return bare_result(result, None, None, on, rounds).1;
            }
            matched = None;
        }
    }
    let ending = matched.map(|result| outcome(result, false)).unwrap_or_default();
    let spans = spans(&ordered, rounds);
    let stories = spans.iter().map(|span| story(span, on, areas, rounds, matched));
    let (weight, title) = first_max(stories, |story| story.0).unwrap_or_default();
    if weight >= 200 {
        return title;
    }
    if spans.iter().filter(|span| span.iter().any(|event| is(event, "kill"))).count() > 1 {
        // Kills spread over several lives or rounds read better as a tally.
        let mut lead = count(kills.len(), "Kill", "kills");
        if !deaths.is_empty() {
            lead += &format!(", {}", count(deaths.len(), "1 death", "deaths"));
        }
        return compose(&[lead], "", on, &ending);
    }
    if deaths.len() > 1 && weight <= 45 {
        if kills.is_empty() {
            return if weight <= 20 { format!("{} deaths{on}", deaths.len()) } else { title };
        }
        if start(deaths[deaths.len() - 1]) < start(kills[0]) {
            let lead = format!("{} after {} deaths", count(kills.len(), "Kill", "kills"), deaths.len());
            return compose(&[lead], "", on, &ending);
        }
    }
    title
}

fn racing(game: &str, events: &[Event], facts: &Object) -> String {
    let shown = |label: &str| events.iter().filter(|event| kind(event) == label).count();
    let (race, position, target) = (text(facts, "race_name"), text(facts, "race_position"), text(facts, "target"));
    let first = shown("first place") > 0;
    if first || shown("finish") > 0 {
        let lead = if first { "1st place" } else { "Race finish" };
        if race.is_empty() {
            return lead.into();
        }
        let verb = if first { "Won" } else { "Finished" };
        return fit([format!("{lead} at {race}"), format!("{verb} {race}"), format!("{lead} in a race")]);
    }
    if shown("personal best") > 0 {
        return "New personal best".into();
    }
    if shown("timed challenge") > 0 {
        return if target.is_empty() { "Timed run".into() } else { format!("Timed run · {target} target") };
    }
    let (drifts, misses) = (shown("drift"), shown("near miss"));
    if drifts > 0 && misses > 0 {
        return count(drifts, "Drift", "drifts") + " and " + &count(misses, "a near miss", "near misses");
    }
    if drifts > 0 || misses > 0 {
        let lead =
            if drifts > 0 { count(drifts, "Drift", "drifts") } else { count(misses, "Near miss", "near misses") };
        let mut choices = vec![format!("{lead} in {game}"), lead.clone()];
        if !race.is_empty() {
            choices.insert(0, format!("{lead} at {race}"));
        }
        return fit(choices);
    }
    let activities = texts(facts, "activities");
    if activities.contains(&"Racing") {
        let place = if position.is_empty() { "Racing".into() } else { format!("Racing in {position} place") };
        if race.is_empty() {
            return place;
        }
        return fit([format!("{place} at {race}"), format!("Racing at {race}"), race.into()]);
    }
    match [&[race], &activities[..]].concat().into_iter().find(|name| !name.is_empty()) {
        Some(name) => fit([format!("{name} in {game}"), name.into()]),
        None => String::new(),
    }
}

fn days(facts: &Object) -> String {
    let days = list(facts, "days").iter().map(pytext::str).filter(|day| is_digit(day));
    let days: BTreeSet<i64> = days.filter_map(|day| pytext::int(&day)).collect();
    match (days.first(), days.last()) {
        (Some(first), Some(last)) if first < last => format!("Days {first} to {last}"),
        (Some(day), _) => format!("Day {day}"),
        _ => String::new(),
    }
}

fn sandbox_death(deaths: &[Event], on: &str) -> String {
    if let Some(cause) = deaths.iter().map(|death| cause(death)).find(|cause| !cause.is_empty()) {
        return fit([format!("{cause}{on}"), cause]);
    }
    if deaths.len() > 1 {
        return format!("{} deaths{on}", deaths.len());
    }
    if on.is_empty() { "You died".into() } else { format!("Died{on}") }
}

/// A multikill medal may lead only if it covers every kill in the clip.
fn medal(events: &[Event], on: &str, rounds: bool) -> String {
    let find = |name: &str| events.iter().copied().find(|event| kind(event) == name);
    let found = MULTIKILLS.iter().find_map(|row| Some((find(row.0)?, row)));
    let Some((medal, (name, phrase, worth))) = found else { return String::new() };
    let kills = events.iter().filter(|event| is(event, "kill")).count();
    if events.iter().any(|event| AWARDS.contains(&kind(event)) || level(event) == "match")
        || kills > 0 && matches!(owner(medal), "teammate" | "enemy")
    {
        return String::new();
    }
    let closes = |event: &&Event| {
        RESULTS.contains(&kind(event)) && (0.0..=LINK).contains(&(start(event) - start(medal) + QUICK))
    };
    let ending = events.iter().find(closes).map(|result| outcome(result, rounds)).unwrap_or_default();
    if kills <= *worth {
        return compose(&[single(&[medal], "", &[name])], "", on, &ending);
    }
    if *worth >= 4 && owner(medal) == "you" {
        return compose(&[format!("{kills} kills with a {}", casefold(phrase))], "", on, &ending);
    }
    String::new()
}

/// The title of the first of these kinds that occurs.
fn single(events: &[Event], on: &str, kinds: &[&str]) -> String {
    for name in kinds {
        let own = events.iter().filter(|event| is(event, name)).count();
        // A combat report keeps showing one assist, so those are not counted.
        if own > 1 && matches!(*name, "goal" | "save") {
            return format!("{own} {name}s{on}");
        }
        let Some(found) = events.iter().find(|event| kind(event) == *name) else { continue };
        let title = text(found, "title");
        let detail = squeeze(text(found, "detail"));
        if matches!(*name, "advancement" | "achievement") && !detail.is_empty() {
            return fit([format!("{title}: {detail}"), format!("{title}{on}")]);
        }
        if let Some((_, phrase, _)) = MULTIKILLS.iter().find(|row| row.0 == *name) {
            return match text(found, "owner") {
                owner @ ("teammate" | "enemy") => format!("{} {}{on}", capitalize(owner), casefold(phrase)),
                _ => format!("{phrase}{on}"),
            };
        }
        return fit([format!("{title}{on}"), title.into()]);
    }
    String::new()
}

/// Where an uneventful clip spends its time. A spawn says nothing about it.
fn around(areas: &[&Object], on: &str) -> String {
    let mut dwell: IndexMap<&str, f64> = IndexMap::new();
    for span in areas {
        let name = text(span, "name");
        if !re!(search_any_case, r"\bspawn\b").matches(name) {
            let time = dwell.entry(name).or_insert(0.0);
            *time = *time + number(span.get("end")) - start(span);
        }
    }
    dwell.sort_by(|a, x, b, y| y.total_cmp(x).then(a.cmp(b)));
    let ranked: Vec<(&str, f64)> = dwell.into_iter().collect();
    let Some((first, longest)) = ranked.first() else { return String::new() };
    let mut choices = vec![format!("Around {first}{on}"), format!("Around {first}")];
    if let Some((second, time)) = ranked.get(1)
        && time * 2.0 >= *longest
    {
        choices.insert(0, format!("Around {first} and {second}{on}"));
    }
    fit(choices)
}

/// Say what happened, then where and how it ended, as far as evidence allows.
pub fn clip_title(game: &str, name: &str, when: &str, events: &[Json], facts: &Object) -> String {
    let mut events: Vec<Event> = events.iter().filter_map(Json::as_object).collect();
    let family = games::family(game);
    let place = if name.is_empty() { String::new() } else { format!(" on {name}") };
    let on = if name.is_empty() { setting(game, facts) } else { place.clone() };
    let on = on.as_str();
    let (days, areas) = (days(facts), objects(facts, "areas"));
    let mut title = String::new();
    if family == "racing" {
        title = racing(game, &events, facts);
    } else if family == "sandbox" {
        let deaths: Vec<Event> = events.iter().copied().filter(|event| is(event, "death")).collect();
        if !deaths.is_empty() {
            title = if days.is_empty() {
                sandbox_death(&deaths, on)
            } else {
                sandbox_death(&deaths, &format!(" on {days}"))
            };
        }
    }
    // Outside a competitive shooter a lone "ace" is usually an item or a name.
    if !matches!(family, "shooter" | "arena") {
        events.retain(|event| !AWARDS.contains(&kind(event)) || !owner(event).is_empty());
    }
    let events = events.as_slice();
    let rounds = ROUND_GAMES.contains(&casefold(game).as_str());
    let steps: [&dyn Fn() -> String; 6] = [
        &|| medal(events, on, rounds),
        &|| single(events, on, &["goal", "save"]),
        &|| combat(game, on, events, &areas),
        &|| single(events, on, &MULTIKILLS.iter().map(|row| row.0).collect::<Vec<_>>()),
        &|| single(events, on, &["assist", "objective captured", "advancement", "achievement", "overtime"]),
        &|| single(events, on, &unique(events.iter().map(|event| kind(event)).filter(|kind| !NOISE.contains(kind)))),
    ];
    for step in steps {
        if title.is_empty() {
            title = step();
        }
    }
    if !title.is_empty() {
        return title;
    }
    if let Some(objective) = texts(facts, "objectives").first() {
        return fit([format!("{objective}{place}"), objective.to_string()]);
    }
    if !days.is_empty() {
        return format!("{game} · {days}");
    }
    // Several modes at once are a menu, not the mode being played.
    let modes: Vec<&str> =
        texts(facts, "modes").into_iter().filter(|mode| casefold(mode) != "match history").collect();
    let mode = if let [mode] = modes[..] { Some(mode) } else { None };
    if texts(facts, "activities").contains(&"Matchmaking") && name.is_empty() {
        return format!("In queue for {}", mode.unwrap_or(game));
    }
    if let Some(mode) = mode.filter(|mode| !name.is_empty() || !MENUS.contains(&casefold(mode).as_str())) {
        let context = if place.is_empty() { format!(" in {game}") } else { place };
        return fit([format!("{mode}{context}"), mode.into()]);
    }
    let around = around(&areas, on);
    if !around.is_empty() {
        return around;
    }
    let (code, progress) = (text(facts, "island_code"), text(facts, "progress"));
    if !code.is_empty() && name.is_empty() {
        return format!("Creative island {code}");
    }
    if !progress.is_empty() {
        if name.is_empty() {
            return format!("{game} · {progress}");
        }
        return fit([format!("{progress}{place}"), progress.into()]);
    }
    // The time tells clips of one day apart, but the day matters more on a full line.
    let shown = if game == "Unknown" { "Gameplay" } else { game };
    let date = |letters: usize| when.chars().take(letters).collect::<String>().replace('T', " ");
    let extras = if name.is_empty() { vec![date(19), date(16), date(10)] } else { vec![name.into()] };
    fit(extras.iter().map(|extra| {
        let parts = [shown, extra].into_iter().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(" · ")
    }))
}
