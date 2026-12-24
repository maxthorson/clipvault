//! `places.py` and the voting half of `minimap.py`: maps, areas, modes and other context.
//! Speech never comes in here.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use cv_core::pytext::{self, Counter, capitalize, casefold, first_max, squeeze, truthy, unique};
use cv_core::{ClipEvidence, Json, Object, Sample};
use indexmap::{IndexMap, IndexSet};
use serde_json::json;
use unicode_normalization::UnicodeNormalization;

use crate::data::{self, list, number, object, objects, text, texts};
use crate::games::plain;
use crate::re::{Pattern, group, re};
use crate::{player_events, screen};

pub const VERSION: &str = "context-2";

pub(crate) static CORPUS: LazyLock<Object> = LazyLock::new(|| data::parse(data::PLACES));

/// Location labels of Valorant, and how strongly each points to a map.
struct Model {
    maps: Vec<String>,
    terms: Vec<String>,
    /// A row for each term, with a column for each map.
    weights: Vec<Vec<f64>>,
    by_key: IndexMap<String, String>,
}

static MODEL: LazyLock<Model> = LazyLock::new(|| {
    let model = data::parse(data::MAP_CONTEXT);
    let names = |field| texts(&model, field).into_iter().map(String::from).collect::<Vec<_>>();
    let row = |row: &Json| row.as_array().into_iter().flatten().map(|n| number(Some(n))).collect();
    let terms = names("terms");
    Model {
        maps: names("maps"),
        weights: list(&model, "weights").iter().map(row).collect(),
        by_key: by_key(&terms),
        terms,
    }
});

type Names = IndexMap<String, String>;

fn by_key(names: &[String]) -> Names {
    names.iter().map(|name| (key(name), name.clone())).collect()
}

/// Named places of each game, by key.
static LANDMARKS: LazyLock<IndexMap<String, Names>> = LazyLock::new(|| {
    let games = CORPUS["places"].as_object().unwrap();
    let names = |game: &str| texts(games, game).into_iter().map(|name| (key(name), name.into())).collect();
    games.keys().map(|game| (game.clone(), names(game))).collect()
});

/// Known maps of each game, by key.
pub(crate) static TITLES: LazyLock<IndexMap<String, Names>> =
    LazyLock::new(|| maps().iter().map(|(game, names)| (game.clone(), by_key(names))).collect());

/// (map, area, notice of a task there) in Marvel Rivals.
static TASKS: LazyLock<Vec<(&str, &str, Pattern)>> = LazyLock::new(|| {
    let arenas = CORPUS["objectives"].as_object().unwrap();
    let areas = arenas.keys().flat_map(|arena| texts(arenas, arena).into_iter().map(move |area| (arena, area)));
    let notice = |area| format!(r"\b(?:capture|defend|control|head to) (?:the )?{}\b", key(area));
    areas.map(|(arena, area)| (arena.as_str(), area, crate::re::search(&notice(area)))).collect()
});

const ROYALE_MODES: &[&str] = &["battle royale", "zero build", "ranked", "reload"];
/// Modes a match is played in, unlike those only a menu lists.
const PLAYED: &[&str] = &[
    "convergence",
    "domination",
    "convoy",
    "control",
    "escort",
    "hybrid",
    "push",
    "flashpoint",
    "clash",
    "quick match",
];

fn game_modes(game: &str) -> &'static [&'static str] {
    match game {
        "marvel rivals" => &["convergence", "domination", "convoy", "competitive", "quick match"],
        "valorant" => &["competitive", "unrated", "swiftplay", "team deathmatch", "deathmatch", "spike rush"],
        "overwatch" => &["control", "escort", "hybrid", "push", "flashpoint", "clash", "competitive", "quick play"],
        "fortnite" => ROYALE_MODES,
        _ => &[],
    }
}

/// Optional facts that only some games print. They are left out when unknown.
const FACTS: &[&str] =
    &["dimension", "death_places", "advancements", "activities", "progress", "scores", "race_position", "car"];
const CAUSES: &[&str] = &["lava", "fire", "fall damage", "the void", "the storm", "poison", "hunger", "suffocation"];
const NETHER: &[&str] = &["Nether Wastes", "Soul Sand Valley", "Crimson Forest", "Warped Forest", "Basalt Deltas"];
const END: &[&str] = &["The End", "End Highlands", "End Midlands", "End Barrens", "Small End Islands"];

/// Not the same as `games::key`: it drops accents and apostrophes.
pub fn key(value: &str) -> String {
    plain(&casefold(value).nfkd().filter(|c| c.is_ascii() && *c != '\'').collect::<String>())
}

/// The catalog a game uses.
pub fn game_key(game: &str) -> String {
    let game = casefold(game);
    if game == "overwatch 2" { "overwatch".into() } else { game }
}

/// `MAPS`: the known maps of each game, by its lower case name.
pub fn maps() -> &'static IndexMap<String, Vec<String>> {
    static MAPS: LazyLock<IndexMap<String, Vec<String>>> = LazyLock::new(|| {
        let games = CORPUS["maps"].as_object().unwrap().iter();
        let names = |maps: &Json| maps.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        let mut maps: IndexMap<_, _> = games.map(|(game, maps)| (game.clone(), names(maps))).collect();
        maps.insert("overwatch 2".into(), maps["overwatch"].clone());
        maps
    });
    &MAPS
}

/// Whether text names a panel. It gives its heading to what it holds, not to a place.
fn panel(text: &str) -> bool {
    re!(
        search,
        r"\b(?:inventory|storage|container|backpack|crafting|equipment|loot|loading|please wait|settings|options|main menu|lobby|matchmaking|wake up|pick up|interact)\b"
    )
    .matches(&key(text))
}

/// Whether a printed heading may be the map of a game without a catalog.
///
/// A locker, a crafting bench and a loading screen print headings too, so a name that
/// ever shares its view with such a panel is an object, not a map. Without a known game
/// only a map that some catalog holds is accepted.
pub fn titled(game: &str, place: &str, segments: &[ClipEvidence]) -> bool {
    if panel(place) {
        return false;
    }
    let place = key(place);
    if game == "unknown" {
        return TITLES.values().any(|names| names.contains_key(&place));
    }
    !segments
        .iter()
        .any(|part| part.locations.iter().any(|name| key(name) == place) && panel(&part.onscreen_text.join(" ")))
}

/// What ended the player, only from a printed vocabulary. Any other name may be a person.
pub fn killer(game: &str, text: &str) -> String {
    let text = squeeze(text);
    let text = re!(search_any_case, "^was [a-z ]+? by ").replace(text.trim_end_matches(['.', '!']), "");
    let known: Vec<&str> = match game_key(game).as_str() {
        "valorant" => player_events::AGENTS.into(),
        "overwatch" => texts(CORPUS["heroes"].as_object().unwrap(), "overwatch"),
        "minecraft" => player_events::MOBS.into(),
        _ => vec![],
    };
    let wanted = key(&text);
    // A death such as "drowned" goes before the mob of that name.
    let mut names = CAUSES.iter().chain(player_events::FALLS).chain(&known);
    names.find(|name| key(name) == wanted).map_or("", |name| *name).into()
}

/// Every stored context value a search may name, spelled as people type it.
pub fn labels(row: &Object) -> Vec<String> {
    let progress = text(row, "progress");
    let mut words: Vec<String> =
        ["setting", "dimension", "progress", "car", "race_name"].map(|field| text(row, field).into()).into();
    if let Some(rounds) = re!(full, r"Round (\d+) to (\d+)").find(progress) {
        let [first, last] = [1, 2].map(|i| pytext::int(group(&rounds, i)).unwrap_or(0));
        words.extend((first..=last).map(|n| format!("Round {n}")));
    }
    for field in ["modes", "activities", "advancements", "death_places", "positions"] {
        words.extend(texts(row, field).into_iter().map(String::from));
    }
    words.extend(texts(row, "scores").iter().map(|score| score.replace('–', "-")));
    words.extend(list(row, "days").iter().map(|day| format!("Day {}", pytext::str(day))));
    if let Some(name) = text(row, "dimension").strip_prefix("The ") {
        words.push(name.into());
    }
    // "1st place" already means a finish.
    if let Some(position) = row.get("race_position").and_then(Json::as_str).filter(|position| *position != "1st") {
        words.push(format!("{position} place"));
    }
    words.retain(|word| !word.is_empty());
    words
}

/// The island code of a clip, allowing for a digit or two that OCR confuses.
fn island(codes: &Counter<String>) -> String {
    let codes: Vec<(&String, i64)> = codes.iter().filter(|(_, n)| *n >= 3).collect();
    let islands = CORPUS["islands"].as_object().unwrap();
    let known: Vec<_> = codes.iter().filter(|(code, _)| islands.contains_key(*code)).copied().collect();
    let best = if known.len() == 1 { Some(known[0]) } else { first_max(codes.iter().copied(), |(_, n)| *n) };
    let Some((best, most)) = best else { return String::new() };
    let same = |code: &str, n: i64| {
        code.chars().zip(best.chars()).filter(|(a, b)| a != b).count() <= 2
            && (islands.contains_key(best) || n * 3 <= most)
    };
    let clear = codes.iter().all(|(code, n)| *code == best || same(code, *n));
    if clear { best.clone() } else { String::new() }
}

/// The map its location labels allow, or the few that remain possible.
///
/// Requires an unambiguous set of repeated, discriminative labels as well as model agreement.
pub fn infer(callouts: &Counter<String>) -> (String, Vec<String>) {
    let nothing = (String::new(), vec![]);
    let repeated = callouts.iter().filter(|(_, count)| *count >= 2);
    let heard: BTreeSet<&String> = repeated.filter_map(|(term, _)| MODEL.by_key.get(&key(term))).collect();
    let evidence: Vec<&&String> =
        heard.iter().filter(|name| !name.ends_with(" Spawn") && !name.ends_with(" Site")).collect();
    if evidence.len() < 2 {
        return nothing;
    }
    let rows: Vec<&Vec<f64>> = MODEL
        .terms
        .iter()
        .zip(&MODEL.weights)
        .filter(|(term, _)| heard.contains(term) && !term.ends_with(" Spawn"))
        .map(|(_, row)| row)
        .collect();
    let scores = (0..MODEL.maps.len()).map(|i| (i, sum(rows.iter().map(|row| row[i]))));
    let mut ranked: Vec<(usize, f64)> = scores.collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let best = &MODEL.maps[ranked[0].0];
    let callouts = CORPUS["callouts"].as_object().unwrap();
    let allows = |map: &&String| {
        let labels = texts(callouts, map);
        evidence.iter().all(|name| labels.contains(&name.as_str()))
    };
    let mut possible: Vec<String> = callouts.keys().filter(allows).cloned().collect();
    possible.sort();
    if possible != [best.as_str()] || ranked[0].1 - ranked[1].1 < 0.06 {
        return if matches!(possible.len(), 2..=3) { (String::new(), possible) } else { nothing };
    }
    (best.clone(), vec![])
}

/// Python's `sum` keeps track of what each addition rounds away.
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut lost) = (0.0, 0.0);
    for value in values {
        let next: f64 = total + value;
        lost += if f64::abs(total) >= f64::abs(value) { (total - next) + value } else { (value - next) + total };
        total = next;
    }
    total + lost
}

/// Join adjacent sightings, leaving longer gaps and one-frame errors out.
fn sightings(rows: &[(String, f64)]) -> Vec<Json> {
    let mut spans: Vec<(&str, f64, f64)> = vec![];
    for (name, t) in rows {
        match spans.iter_mut().rfind(|span| span.0 == name) {
            Some(span) if t - span.2 <= 1.5 => span.2 = *t,
            _ => spans.push((name, *t, *t)),
        }
    }
    spans.retain(|(_, start, end)| end > start);
    spans.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0)));
    spans.into_iter().map(|(name, start, end)| json!({"name": name, "start": start, "end": end})).collect()
}

/// The key of a location label. It starts with its site letter, so a digit there is misread.
fn site(term: &str) -> String {
    let term = key(term);
    let fixed = match term.split_once(' ') {
        Some(("4", rest)) => format!("a {rest}"),
        Some(("6" | "8", rest)) => format!("b {rest}"),
        _ => return term,
    };
    if MODEL.by_key.contains_key(&fixed) { fixed } else { term }
}

fn callout(term: &str, anchors: &IndexSet<String>) -> Option<&'static str> {
    if let Some(name) = MODEL.by_key.get(term) {
        return Some(name);
    }
    // Repair a single OCR substitution only for a label independently read
    // twice in this clip. Keep the site prefix intact and reject ties.
    let first = |term: &str| term.split(' ').next().unwrap().to_string();
    let choices = anchors.iter().filter(|word| {
        term.len() >= 6
            && word.len() == term.len()
            && first(term) == first(word)
            && term.bytes().zip(word.bytes()).filter(|(a, b)| a != b).count() == 1
    });
    if let [word] = choices.collect::<Vec<_>>()[..] { Some(&MODEL.by_key[word]) } else { None }
}

/// `minimap.consensus`: the one map that at least two minimaps matched.
pub fn consensus(samples: &[Sample]) -> String {
    let names = samples.iter().map(|sample| text(&sample.signals, "minimap"));
    let votes: Counter<&str> = names.filter(|name| !name.is_empty()).collect();
    match votes.most_common()[..] {
        [(name, n)] if n >= 2 => name.to_string(),
        _ => String::new(),
    }
}

/// The map and other context the samples prove.
pub fn read(game: &str, samples: &[Sample], counts: &Counter<String>) -> Object {
    let game = game_key(game);
    let game = game.as_str();
    let none = Names::new();
    let names = TITLES.get(game).unwrap_or(&none);
    let places = LANDMARKS.get(game).unwrap_or(&none);
    let mut rows: Vec<(String, f64)> = vec![];
    let mut summaries: Vec<(&str, f64)> = vec![];
    let (mut maps, mut objectives, mut tasks): (Counter<&str>, Counter<&str>, Counter<&str>) = Default::default();
    let (mut modes, mut loading): (Counter<&str>, Counter<&str>) = Default::default();
    let (mut islands, mut days, mut coordinates): (Counter<String>, Counter<String>, Counter<String>) =
        Default::default();
    let mut terms: Counter<String> = Counter::new();
    for (term, n) in counts.iter() {
        terms.add(if game == "valorant" { site(term) } else { term.clone() }, n);
    }
    let repeated = terms.iter().filter(|(_, n)| *n >= 2).map(|(term, _)| key(term));
    let anchors: IndexSet<String> = repeated.filter(|term| MODEL.by_key.contains_key(term)).collect();
    for sample in samples {
        let t = sample.time;
        let lines: IndexSet<String> = sample.text.iter().map(|line| key(line)).collect();
        let mut found: IndexSet<&str> = IndexSet::new();
        let mut titles: IndexSet<&str> = IndexSet::new();
        for line in &lines {
            let line = line.as_str();
            if let Some(name) = names.get(line.strip_prefix("map ").unwrap_or(line)) {
                titles.insert(name);
            }
            let place = match line.strip_prefix("biome ") {
                Some(biome) if game == "minecraft" => biome.strip_prefix("minecraft ").unwrap_or(biome),
                None if game == "minecraft" => continue,
                _ => line,
            };
            found.extend(places.get(place).map(String::as_str));
        }
        match game {
            "valorant" => {
                let term = site(text(&sample.signals, "callout"));
                if let Some(name) =
                    term.strip_prefix("mid skirmish ").and_then(|rest| names.get(&format!("skirmish {rest}")))
                {
                    maps.add(name, 1);
                }
                found.extend(callout(&term, &anchors));
                for line in &lines {
                    // The match summary names the map that was just played.
                    let result = re!(start, r"map ([a-z]+)\b( \d+ (?:defeat|victory)\b)?").find(line);
                    if let Some(result) = result
                        && let Some(name) = names.get(group(&result, 1))
                        && (result.get(2).is_some() || lines.iter().any(|other| other.contains("match summary")))
                    {
                        summaries.push((name, t));
                        titles.shift_remove(name.as_str());
                    }
                }
                if lines.contains("shooting range") {
                    titles.insert("The Range");
                }
            }
            "minecraft" => {
                for line in &lines {
                    if let Some(day) = re!(full, r"days played (\d{1,7})").find(line) {
                        days.add(group(&day, 1).into(), 1);
                    }
                }
                for line in unique(&sample.text) {
                    const POSITION: &str = r"Position:\s*(-?\d{1,8}),\s*(-?\d{1,4}),\s*(-?\d{1,8})";
                    if let Some(spot) = re!(full_any_case, POSITION).find(line) {
                        coordinates.add([1, 2, 3].map(|i| group(&spot, i)).join(", "), 1);
                    }
                }
            }
            "overwatch" => {
                for task in ["escort the payload", "stop the payload", "capture the objective", "defend the objective"]
                {
                    if lines.contains(task) {
                        tasks.add(task, 1);
                    }
                }
            }
            "fortnite" => {
                let code = re!(search, r"(?<!\d)\d{4}-\d{4}-\d{4}(?!\d)");
                islands
                    .extend(unique(sample.text.iter().flat_map(|line| code.all(line))).into_iter().map(String::from));
            }
            "marvel rivals" => {
                for (arena, area, notice) in TASKS.iter() {
                    if lines.iter().any(|line| notice.matches(line)) {
                        objectives.add(arena, 1);
                        found.insert(area);
                    }
                }
                if lines.iter().any(|line| line.contains("ratatoskr from being rescued")) {
                    objectives.add("Central Park", 1);
                }
            }
            _ => {}
        }
        maps.extend(titles);
        rows.extend(found.into_iter().map(|name| (name.to_string(), t)));
        for mode in game_modes(game) {
            let ends = format!(" {mode}");
            let started = lines.iter().any(|line| line.starts_with("quick match ") && line.ends_with(&ends));
            loading.add(mode, started as i64);
            modes.add(mode, (started || lines.contains(*mode)) as i64);
        }
    }
    let mut extra = screen::interpret(game, samples);
    for (code, n) in extra.get("codes").and_then(Json::as_object).into_iter().flatten() {
        islands.add(code.clone(), number(Some(n)) as i64);
    }
    rows.extend(list(&extra, "areas").iter().map(|row| (row[0].as_str().unwrap().to_string(), number(row.get(1)))));
    let spans = sightings(&rows);
    if game == "minecraft" && !spans.is_empty() {
        // Each biome generates in exactly one dimension.
        let world = |name: &str| match name {
            _ if NETHER.contains(&name) => "The Nether",
            _ if END.contains(&name) => "The End",
            _ => "Overworld",
        };
        let mut worlds: Vec<&str> = spans.iter().map(|span| world(span["name"].as_str().unwrap())).collect();
        worlds.dedup();
        let one = worlds.iter().all(|world| *world == worlds[0]);
        extra.insert("dimension".into(), if one { worlds[0] } else { "" }.into());
    }
    let played: Counter<&str> = summaries.iter().map(|(name, _)| *name).collect();
    if maps.is_empty() {
        maps = played.clone();
    }
    let mut direct: Vec<&str> = maps.iter().filter(|(_, n)| *n >= 2).map(|(name, _)| *name).collect();
    direct.sort();
    let (mut name, mut source, mut candidates): (String, &str, Vec<String>) = Default::default();
    match direct[..] {
        [one] => (name, source) = (one.into(), "HUD"),
        [] if game == "valorant" => {
            (name, candidates) = infer(&terms);
            source = if name.is_empty() { "" } else { "callouts" };
        }
        [_, _] | [_, _, _] => candidates = direct.iter().map(|name| name.to_string()).collect(),
        _ => {}
    }
    if game == "valorant" {
        let layout = consensus(samples);
        let others = !candidates.is_empty();
        if layout.is_empty() {
        } else if (!name.is_empty() && layout != name) || (others && !candidates.contains(&layout)) {
            candidates.extend([layout, std::mem::take(&mut name)]);
            candidates = sorted(candidates);
            source = "";
        } else {
            source = if source == "callouts" || others { "minimap + callouts" } else { "minimap" };
            (name, candidates) = (layout, vec![]);
        }
    }
    if direct.is_empty() && game == "marvel rivals" {
        let inferred: Vec<&str> = objectives.iter().filter(|(_, n)| *n >= 3).map(|(arena, _)| *arena).collect();
        if let [arena] = inferred[..] {
            (name, source) = (arena.into(), "objective");
        }
    }
    let printed = text(&extra, "map").to_string();
    let mut other: Vec<String> = texts(&extra, "candidates").into_iter().map(String::from).collect();
    if game == "marvel rivals" && !printed.is_empty() {
        // The last result screen and the next loading screen name two matches.
        let mut all = vec![printed.clone(), name.clone()];
        all.extend(direct.iter().map(|name| name.to_string()));
        let all = sorted(all);
        if all.len() > 1 {
            other = all;
        }
    }
    if !other.is_empty() {
        (name, source, candidates) = (String::new(), "", sorted(other));
    } else if !printed.is_empty() {
        (name, source, candidates) = (printed, text(&extra, "source"), vec![]);
    }
    let code = island(&islands);
    if let Some(title) = CORPUS["islands"].get(&code) {
        (name, source) = (title.as_str().unwrap().into(), "island code");
    }

    let mut seen: BTreeSet<&str> = modes.iter().filter(|(_, n)| *n >= 2).map(|(mode, _)| *mode).collect();
    let started: Vec<&str> = seen.iter().copied().filter(|mode| loading.get(mode) > 0).collect();
    let current = texts(&extra, "modes");
    let active = !list(&extra, "activities").is_empty();
    if !started.is_empty() && (active || current.is_empty()) {
        // The loading screen names the mode itself. A result screen outranks it,
        // because the loading screen after it belongs to the next match.
        seen.retain(|mode| !PLAYED.contains(mode));
        seen.extend(started);
    } else if active || !current.is_empty() {
        // A vote or a menu lists several modes. The game in progress has one.
        seen.retain(|mode| !PLAYED.contains(mode));
        seen.extend(current);
    }
    if !code.is_empty() {
        seen.retain(|mode| !ROYALE_MODES.contains(mode)); // An official mode name there is part of the island's title.
    }
    seen.retain(|mode| game_modes(game).contains(mode));
    let modes: BTreeSet<String> = seen.into_iter().map(pytext::title).collect();

    let either = |field: &str, otherwise: Vec<String>| match extra.get(field) {
        Some(value) if truthy(value) => value.clone(),
        _ => otherwise.into(),
    };
    let often = |counter: &Counter<String>, least: i64| -> Vec<String> {
        counter.iter().filter(|(_, n)| *n >= least).map(|(value, _)| value.clone()).collect()
    };
    let mut positions = often(&coordinates, 2);
    positions.truncate(5);
    // The targeted reader already settled which side of a kill cam counts.
    let tasks = tasks.iter().filter(|(_, n)| *n >= 3).map(|(task, _)| capitalize(task)).collect();
    let mut output = object(json!({
        "map": name,
        "map_source": source,
        "map_candidates": candidates,
        "areas": spans,
        "objectives": either("objectives", tasks),
        "days": either("days", often(&days, 3)),
        "positions": either("positions", positions),
        "island_code": code,
        "modes": modes,
        "race_name": text(&extra, "race_name"),
    }));
    copy_facts(&extra, &mut output);
    let mut last = vec![];
    for (name, _) in played.iter().filter(|(_, n)| *n >= 2) {
        let times = || summaries.iter().filter(|(map, _)| map == name).map(|(_, t)| *t);
        let (start, end) = (times().fold(f64::MAX, f64::min), times().fold(f64::MIN, f64::max));
        last.push(json!({"name": name, "start": start, "end": end}));
    }
    if !last.is_empty() {
        output.insert("summary_maps".into(), last.into());
    }
    output
}

fn sorted(names: Vec<String>) -> Vec<String> {
    names.into_iter().filter(|name| !name.is_empty()).collect::<BTreeSet<_>>().into_iter().collect()
}

fn copy_facts(from: &Object, to: &mut Object) {
    for fact in FACTS {
        if let Some(value) = from.get(*fact).filter(|value| truthy(value)) {
            to.insert(fact.to_string(), value.clone());
        }
    }
}

pub fn describe(game: &str, name: &str, info: &Object) -> Object {
    let game = game_key(game);
    let setting = CORPUS["maps"].get(&game).and_then(|maps| maps.get(name)?.get("setting")?.as_str());
    let callouts = CORPUS["callouts"].as_object().unwrap();
    let allowed = if game == "valorant" { texts(callouts, name) } else { vec![] };
    let spans = objects(info, "areas").into_iter();
    let spans: Vec<_> = spans.filter(|span| allowed.is_empty() || allowed.contains(&text(span, "name"))).collect();
    let mut output = object(json!({
        "areas": spans,
        "modes": list(info, "modes"),
        "setting": setting.unwrap_or(""),
        "objectives": list(info, "objectives"),
        "positions": list(info, "positions"),
        "days": list(info, "days"),
        "map_candidates": if name.is_empty() { list(info, "map_candidates") } else { &[] },
    }));
    copy_facts(info, &mut output);
    output
}
