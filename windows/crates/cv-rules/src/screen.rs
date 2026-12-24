//! `screen.py`, the part that interprets. `observe` is in `cv_vision::screen`.

use std::collections::{BTreeMap, BTreeSet};

use cv_core::pytext::{self, Counter, capitalize, casefold, first_max, is_digit, is_upper, split, strip, unique, upper};
use cv_core::{Json, Object, Sample};
use indexmap::IndexMap;
use serde_json::json;

use crate::data::{list, number, object, text, texts};
use crate::games::plain;
use crate::places::CORPUS;
use crate::re::{group, re};

/// Facts that repeated signals prove. Uses `data::PLACES`, as every caller in Python does.
/// Anything uncertain stays absent.
pub fn interpret(game: &str, samples: &[Sample]) -> Object {
    match game {
        "overwatch" => overwatch(samples),
        "marvel rivals" => rivals(samples),
        "fortnite" => fortnite(samples),
        "minecraft" => minecraft(samples),
        "marathon" => marathon(samples),
        "among us" => among(samples),
        "valorant" => valorant(samples),
        "gamble with your friends" => gamble(samples),
        _ if game.starts_with("forza") => racing(samples),
        _ => Object::new(),
    }
}

/// Lines of a frame that `observe` found by name, such as "title: Busan".
fn tagged<'a>(sample: &'a Sample, name: &str) -> Vec<&'a str> {
    let lines = texts(&sample.signals, "context").into_iter();
    lines.filter_map(|line| line.strip_prefix(name)?.strip_prefix(": ")).collect()
}

/// The other lines, joined.
fn untagged(sample: &Sample) -> String {
    let lines = texts(&sample.signals, "context").into_iter();
    lines.filter(|line| !line.contains(": ")).collect::<Vec<_>>().join(" ")
}

/// Unlike the keys in `places`, this one reads an accented letter as a gap.
fn key(value: &str) -> String {
    plain(&casefold(value).replace('\'', ""))
}

/// Names of the catalog by their key.
fn names(catalog: &'static Json) -> IndexMap<String, &'static str> {
    let list = match catalog {
        Json::Object(row) => row.keys().map(String::as_str).collect(),
        _ => catalog.as_array().into_iter().flatten().filter_map(Json::as_str).collect::<Vec<_>>(),
    };
    list.into_iter().map(|name| (key(name), name)).collect()
}

/// The one value that was read often and far more than any other.
fn steady<K: std::hash::Hash + Eq + AsRef<str>>(values: &Counter<K>, least: i64) -> String {
    match values.most_common()[..] {
        [(value, n)] if n >= least => value.as_ref().into(),
        [(value, n), (_, other), ..] if n >= least && n >= 3 * other => value.as_ref().into(),
        _ => String::new(),
    }
}

fn title_case(text: &str) -> String {
    let text = upper(text);
    let words = split(&text).into_iter().map(|word| {
        let short = word.chars().count() <= 3 && !word.contains(['A', 'E', 'I', 'O', 'U']);
        if short { word.into() } else { capitalize(word) }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The known or more frequent name that differs only by a misread letter.
fn spelling(name: &str, counts: &Counter<String>, known: &[&str]) -> String {
    if known.contains(&name) {
        return name.into();
    }
    let size = name.chars().count();
    let near = |other: &str| match other.chars().count() {
        n if n == size => name.chars().zip(other.chars()).filter(|(a, b)| a != b).count() == 1,
        n => n > size && n - size <= 2 && other.contains(name),
    };
    let others = known.iter().copied().chain(counts.iter().map(|(other, _)| other.as_str()));
    let better = others.filter(|other| {
        near(other) && (known.contains(other) || (counts.get(*other), *other) > (counts.get(name), name))
    });
    better.max_by_key(|other| (known.contains(other), counts.get(*other), *other)).unwrap_or(name).into()
}

fn modes(mode: &str) -> Vec<&str> {
    if mode.is_empty() { vec![] } else { vec![mode] }
}

fn overwatch(samples: &[Sample]) -> Object {
    let titles = names(&CORPUS["maps"]["overwatch"]);
    let (mut payload, mut letters, mut maps, mut found): (Counter<String>, Counter<String>, Counter<&str>, Counter<String>) =
        Default::default();
    let mut shares: Counter<i64> = Counter::new();
    let (mut push, mut checks) = (0, vec![]);
    for sample in samples {
        let text = casefold(&untagged(sample));
        if let Some(task) = re!(search, r"(escort|stop) ?the ?payload").find(&text) {
            payload.add(format!("{} the payload", capitalize(group(&task, 1))), 1);
            checks.push(number(sample.signals.get("point_taken")) > 0.5);
        }
        if let Some(point) = re!(search, r"(attack|defend) ?objective ?([a-e])\b").find(&text) {
            letters.add(format!("{} objective {}", capitalize(group(&point, 1)), upper(group(&point, 2))), 1);
        }
        // Push shows both robot distances around the clock.
        push += re!(search, r"\d:\d\d\W+\d{1,3}\.?\d\d ?m\b").matches(&text) as i64;
        shares.add(number(sample.signals.get("shares")) as i64, 1);
        for line in tagged(sample, "title") {
            let line = key(line);
            let words: Vec<&str> = line.split(' ').collect();
            let cuts = (0..words.len().min(3)).map(|cut| words[cut..].join(" "));
            if let Some(name) = cuts.filter_map(|title| titles.get(&title)).next() {
                maps.add(name, 1);
            }
        }
        for line in tagged(sample, "header") {
            // The mode beside the name makes one exact reading enough.
            let line = casefold(line);
            let both = re!(search, r"\b(escort|hybrid|control|push|flashpoint|clash)\b\W+(.+)").find(&line);
            if let Some(both) = both
                && let Some(name) = titles.get(&key(group(&both, 2)))
            {
                maps.add(name, 2);
                found.add(group(&both, 1).into(), 2);
            }
        }
        for line in tagged(sample, "mode") {
            let line = casefold(line);
            if let Some(mode) = re!(start, r"\W*(escort|hybrid|control|push|flashpoint|clash)\b").find(&line) {
                found.add(group(&mode, 1).into(), 1);
            }
        }
    }
    let mut mode = steady(&found, 2);
    if mode.is_empty() && checks.len() >= 5 {
        let taken = checks.iter().filter(|check| **check).count() as f64 / checks.len() as f64;
        mode = if taken >= 0.5 {
            "hybrid".into()
        } else if taken <= 0.1 {
            "escort".into()
        } else {
            mode
        };
    }
    if mode.is_empty() && push >= 3 {
        mode = "push".into();
    }
    if mode.is_empty() && shares.get(&2) >= 5 && shares.get(&2) >= 3 * shares.get(&3) {
        mode = "control".into();
    }
    // A kill cam shows the task of the other team, so one side wins.
    let most = |tasks: &Counter<String>| {
        tasks.most_common().first().filter(|(_, n)| *n >= 3).map(|(task, _)| task.to_string())
    };
    let objectives: Vec<String> = [&letters, &payload].into_iter().filter_map(most).collect();
    object(json!({"map": steady(&maps, 2), "source": "HUD", "modes": modes(&mode), "objectives": objectives}))
}

fn rivals(samples: &[Sample]) -> Object {
    let arenas = names(&CORPUS["maps"]["marvel rivals"]);
    let objectives = CORPUS["rivals_objectives"].as_object().unwrap();
    let (mut live, mut ended): (Counter<&str>, Counter<&str>) = Default::default();
    let (mut end_modes, mut buttons): (Counter<String>, Counter<String>) = Default::default();
    let mut waiting = 0;
    for sample in samples {
        let lines = texts(&sample.signals, "context").into_iter().filter(|line| !line.contains(": "));
        let lines: Vec<String> = lines.map(|line| format!(" {} ", key(line))).collect();
        for (arena, row) in objectives {
            let mut phrases = row["phrases"].as_array().into_iter().flatten().filter_map(Json::as_str);
            if phrases.any(|phrase| lines.iter().any(|line| line.contains(&format!(" {phrase} ")))) {
                live.add(arena, 1);
            }
        }
        let result: Vec<String> = tagged(sample, "result").into_iter().map(key).collect();
        let found = result.iter().flat_map(|line| {
            arenas.iter().filter(move |(k, _)| line.ends_with(&format!(" {k}"))).map(|(_, name)| *name)
        });
        if let [arena] = found.collect::<Vec<_>>()[..] {
            ended.add(arena, 1);
            let named = result.into_iter().filter(|line| matches!(line.as_str(), "convergence" | "domination" | "convoy"));
            end_modes.extend(named);
        }
        let words = tagged(sample, "button").into_iter().map(key).collect::<Vec<_>>().join(" ");
        if let Some(menu) = re!(search, r"\b(quick match|competitive)\b").find(&words) {
            buttons.add(group(&menu, 1).into(), 1);
        }
        waiting += words.contains("cancel match") as i64;
    }
    let (now, last) = (steady(&live, 3), steady(&ended, 2));
    if !now.is_empty() && !last.is_empty() && now != last {
        return object(json!({"candidates": BTreeSet::from([now, last])}));
    }
    let mut mode = match objectives.get(&now) {
        Some(row) => row["mode"].as_str().unwrap_or("").into(),
        None if !last.is_empty() => steady(&end_modes, 2),
        None => String::new(),
    };
    let source = if now.is_empty() { "HUD" } else { "objective" };
    let name = if now.is_empty() { last } else { now };
    let mut activities = vec![];
    if name.is_empty() && waiting >= 3 {
        activities.push("Matchmaking");
        mode = steady(&buttons, 3);
    }
    object(json!({"map": name, "source": source, "modes": modes(&mode), "activities": activities}))
}

fn fortnite(samples: &[Sample]) -> Object {
    let catalog = names(&CORPUS["places"]["fortnite"]);
    let island_words = CORPUS["island_words"].as_object().unwrap();
    let (mut codes, mut titles): (Counter<String>, Counter<String>) = Default::default();
    let mut pairs: Counter<(String, String)> = Counter::new();
    let mut rounds: Counter<i64> = Counter::new();
    let mut royale = 0;
    let (mut areas, mut labels): (Vec<(String, f64)>, Vec<(String, f64)>) = (vec![], vec![]);
    let mut landmarks = BTreeSet::new();
    for sample in samples {
        for line in tagged(sample, "pill") {
            if let Some(code) = re!(search, r"(?<!\d)\d{4}-\d{4}-\d{4}(?!\d)").find(line) {
                let found = code.get(0).unwrap();
                codes.add(found.as_str().into(), 1);
                let before = strip(&line[..found.start()]);
                if let Some(label) = re!(search, r"((?:[A-Z0-9]{3,} ?){1,5})$").find(before) {
                    pairs.add((found.as_str().into(), strip(group(&label, 1)).into()), 1);
                }
            } else if let Some(tail) = re!(search, r"([A-Z]{4,})\S*-(\d{4})\b").find(line) {
                // A spectating banner covers the middle of the code.
                let matching = island_words.iter().filter(|(code, word)| {
                    group(&tail, 1).starts_with(word.as_str().unwrap()) && code.ends_with(group(&tail, 2))
                });
                if let [(code, _)] = matching.collect::<Vec<_>>()[..] {
                    codes.add(code.clone(), 1);
                }
            }
        }
        if let Some(title) = lobby_title(&tagged(sample, "ready")) {
            titles.add(title, 1);
        }
        let words = casefold(&texts(&sample.signals, "context").join(" "));
        royale += re!(search, "battle bus launch|last stop in").matches(&words) as i64;
        for line in tagged(sample, "round") {
            if let Some(number) = re!(search_any_case, r"\bround 0*(\d{1,4}) ?/ ?[\d,]+").find(line) {
                rounds.add(pytext::int(group(&number, 1)).unwrap(), 1);
            }
        }
        let place = tagged(sample, "place");
        let heading = place.iter().any(|line| re!(search, r"\b(?:LANDMARK|ENTERED)\b").matches(line));
        for line in place {
            let name = catalog.get(&key(line)).or_else(|| {
                let line = re!(search, r"^\W*\w{0,2}\W+").replace(line, "");
                catalog.get(&key(&line))
            });
            if let Some(name) = name {
                areas.push((name.to_string(), sample.time));
            } else if let Some(label) = re!(search, r"((?:[A-Z][A-Z']+ ?){1,4})$").find(line) {
                let title = strip(group(&label, 1));
                if title.len() >= 6 && !matches!(title, "LANDMARK" | "ENTERED") {
                    let title = title_case(title);
                    if heading {
                        landmarks.insert(title.clone());
                    }
                    labels.push((title, sample.time));
                }
            }
        }
    }
    // One reading below its heading identifies the label for the whole clip.
    let counts: Counter<String> = labels.iter().map(|(name, _)| name.clone()).collect();
    let known: Vec<&str> = catalog.values().copied().collect();
    let named = labels.iter().filter(|(name, _)| landmarks.contains(name));
    areas.extend(named.map(|(name, t)| (spelling(name, &counts, &known), *t)));
    areas.sort_by(|a, b| a.1.total_cmp(&b.1));
    let counted: Object = codes.iter().map(|(code, n)| (code.clone(), n.into())).collect();
    let modes = if royale >= 2 { vec!["battle royale"] } else { vec![] };
    let mut output = object(json!({"codes": counted, "areas": areas, "modes": modes}));

    let code = steady(&codes, 3);
    let mut beside: Counter<&str> = Counter::new();
    for ((_, label), n) in pairs.iter().filter(|((of, _), _)| *of == code) {
        beside.add(label, n);
    }
    let title = [steady(&titles, 3), steady(&beside, 3)].into_iter().find(|title| !title.is_empty());
    if let Some(title) = title {
        output.insert("map".into(), title_case(&title).into());
        output.insert("source".into(), "HUD".into());
    }
    // Rounds follow each other, so a number apart from the rest is a misread digit.
    let kept: Vec<i64> = rounds.iter().filter(|(_, n)| *n >= 3).map(|(number, _)| number).copied().collect();
    if let Some(most) = first_max(set_order(&kept), |number| rounds.get(number)) {
        let (mut first, mut last) = (most, most);
        while kept.contains(&(first - 1)) {
            first -= 1;
        }
        while kept.contains(&(last + 1)) {
            last += 1;
        }
        let progress = if first == last { format!("Round {first}") } else { format!("Round {first} to {last}") };
        output.insert("progress".into(), progress.into());
    }
    output
}

/// The island title above NOT READY in a lobby.
fn lobby_title(ready: &[&str]) -> Option<String> {
    let end = ready.iter().position(|line| re!(full, r"\W*NOT READY\W*").matches(line))?;
    let mut title = vec![];
    for line in ready[..end].iter().rev() {
        let line = re!(search, r"^\W+|\W+$").replace(line, "");
        let letters: Vec<String> = line.chars().map(String::from).collect();
        let big = letters.iter().filter(|c| is_upper(c) || is_digit(c) || *c == " ").count();
        if letters.len() < 5
            || upper(&line).matches(&letters[0]).count() == letters.len()
            || re!(search, r"\d{4}-\d{4}").matches(&line)
            || (big as f64) < 0.85 * letters.len() as f64
        {
            break;
        }
        title.insert(0, line);
    }
    let title = title.join(" ");
    (!title.is_empty()).then(|| upper(title.split(" - ").next().unwrap()))
}

/// The order in which CPython walks a set of these small numbers. It settles a tie.
fn set_order(numbers: &[i64]) -> Vec<i64> {
    fn insert(table: &mut [Option<i64>], number: i64) {
        let mask = table.len() - 1;
        let (mut i, mut perturb) = (number as usize & mask, number as usize);
        loop {
            let last = if i + 9 <= mask { i + 9 } else { i };
            if let Some(free) = (i..=last).find(|slot| table[*slot].is_none()) {
                table[free] = Some(number);
                return;
            }
            perturb >>= 5;
            i = (i * 5 + 1 + perturb) & mask;
        }
    }
    let mut table = vec![None; 8];
    for (i, number) in numbers.iter().enumerate() {
        insert(&mut table, *number);
        let used = i + 1;
        if used * 5 >= (table.len() - 1) * 3 {
            let mut grown = vec![None; (used * 4 + 1).next_power_of_two().max(8)];
            table.into_iter().flatten().for_each(|number| insert(&mut grown, number));
            table = grown;
        }
    }
    table.into_iter().flatten().collect()
}

fn minecraft(samples: &[Sample]) -> Object {
    let catalog = names(&CORPUS["places"]["minecraft"]);
    let (mut days, mut toasts): (Counter<&str>, Counter<&str>) = Default::default();
    let mut biomes: Vec<(&str, f64)> = vec![];
    let mut track: Vec<(f64, Vec<i64>)> = vec![];
    for sample in samples {
        let day = text(&sample.signals, "day");
        if !day.is_empty() {
            days.add(day, 1);
        }
        let position = text(&sample.signals, "position");
        if !position.is_empty() {
            track.push((sample.time, position.split(", ").filter_map(pytext::int).collect()));
        }
        for line in tagged(sample, "hud") {
            // The small capitals of some HUD fonts blur the fixed prefix, never
            // a name that still matches the biome catalog exactly.
            let biome = re!(search_any_case, r"^\W*b\w{3,4}\s*:\s*(?:\S+ ?\S*:\s*)?([a-z_ ]+)$").find(line);
            let name = biome.and_then(|biome| catalog.get(&key(&group(&biome, 1).replace('_', " "))));
            biomes.extend(name.map(|name| (*name, sample.time)));
        }
        for pair in tagged(sample, "toast").windows(2) {
            let name = strip(pair[1]);
            if key(pair[0]) == "advancement made" && re!(full, r"[A-Za-z][A-Za-z' ,!?-]{3,40}").matches(name) {
                toasts.add(name, 1);
            }
        }
    }
    // One misread digit moves the player far away for a single frame.
    let close = |p: &(f64, Vec<i64>), q: &(f64, Vec<i64>)| {
        (p.0 - q.0).abs() <= 2.0 && p.1.iter().zip(&q.1).all(|(a, b)| (a - b).abs() <= 40)
    };
    let steady: Vec<_> = (0..track.len())
        .filter(|&i| (i.saturating_sub(2)..track.len().min(i + 3)).any(|j| j != i && close(&track[i], &track[j])))
        .map(|i| &track[i])
        .collect();
    let mut deaths: Vec<(f64, &Vec<i64>)> = vec![];
    for sample in samples {
        let t = sample.time;
        if !sample.text.iter().any(|line| re!(full_any_case, "you died!?").matches(strip(line))) {
            continue;
        }
        match deaths.last_mut() {
            Some(last) if t - last.0 <= 15.0 => last.0 = t,
            _ => {
                let before = steady.iter().rfind(|p| t - 6.0 <= p.0 && p.0 <= t);
                deaths.extend(before.map(|p| (t, &p.1)));
            }
        }
    }
    let show = |spot: &Vec<i64>| spot.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
    let least = f64::max(3.0, days.total() as f64 / 20.0);
    let mut shown: Vec<&str> = days.iter().filter(|(_, n)| *n as f64 >= least).map(|(day, _)| *day).collect();
    shown.sort_by_key(|day| pytext::int(day));
    let ends = steady.first().into_iter().chain(steady.last());
    let advancements: Vec<&str> = toasts.iter().filter(|(_, n)| *n >= 3).map(|(name, _)| *name).collect();
    object(json!({
        "days": shown,
        "areas": biomes,
        "positions": unique(ends.map(|p| show(&p.1))),
        "death_places": unique(deaths.iter().map(|(_, spot)| show(spot))),
        "advancements": advancements,
    }))
}

const ZONES: &[(&str, &str)] = &[
    ("drift zone", "Drift Zone"),
    ("speed zone", "Speed Zone"),
    ("speed trap", "Speed Trap"),
    ("danger sign", "Danger Sign"),
    ("trailblazer", "Trailblazer"),
    // Not a zone, but listed after them.
    ("double skill score", "Skill Song"),
];

fn racing(samples: &[Sample]) -> Object {
    let showcases = names(&CORPUS["showcase_races"]);
    let (mut events, mut cars): (Counter<&str>, Counter<String>) = Default::default();
    let mut seen = BTreeMap::new();
    let (mut ranks, mut race) = (vec![], 0);
    for sample in samples {
        let plain = untagged(sample);
        let timed = re!(search, r"Time\W+\d\d:\d\d").matches(&plain);
        race += (timed && re!(search, r"%\s*Prog").matches(&plain)) as i64;
        let rank = number(sample.signals.get("rank")) as i64;
        if rank != 0 && timed {
            ranks.push(rank);
        }
        let panel = key(&tagged(sample, "panel").join(" "));
        // A score with its unit proves that the zone is being driven.
        let scored = re!(search, r"\d (?:pts|mph|ft|km h|m)\b").matches(&panel);
        for (i, (phrase, name)) in ZONES.iter().enumerate() {
            let shown = match *name {
                "Skill Song" => key(&plain).contains(phrase),
                _ => scored && format!(" {panel} ").contains(&format!(" {phrase} ")),
            };
            *seen.entry(i).or_insert(0) += shown as i64;
        }
        for line in tagged(sample, "event") {
            if let Some(name) = showcases.get(&key(line)) {
                events.add(name, 1);
            }
        }
        for line in tagged(sample, "car") {
            const CAR: &str = r"\b(?:19[2-9]\d|20[0-4]\d) [A-Z][\w#.&'-]*(?: [\w#.&'-]+){1,8}$";
            if let Some(car) = re!(search, CAR).find(strip(line)) {
                cars.add(group(&car, 0).into(), 1);
            }
        }
    }
    let mut activities = if race >= 4 { vec!["Racing"] } else { vec![] };
    activities.extend(seen.iter().filter(|(_, n)| **n >= 3).map(|(i, _)| ZONES[*i].1));
    let mut output =
        object(json!({"activities": activities, "race_name": steady(&events, 2), "car": steady(&cars, 2)}));
    if let [.., a, b, c, d, n] = ranks[..]
        && race >= 4
        && [a, b, c, d] == [n; 4]
    {
        let ending = match n {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        };
        output.insert("race_position".into(), format!("{n}{ending}").into());
    }
    output
}

fn marathon(samples: &[Sample]) -> Object {
    let mut rows = vec![];
    for sample in samples {
        for line in tagged(sample, "place") {
            if let Some(name) = re!(full, r"\W*([A-Z]{4,}(?: [A-Z]{3,}){0,2})\W*").find(line) {
                rows.push((group(&name, 1).to_string(), sample.time));
            }
        }
    }
    let counts: Counter<String> = rows.iter().map(|(name, _)| name.clone()).collect();
    let rows = rows.iter().filter(|(name, _)| counts.get(name) >= 4);
    let areas: Vec<_> = rows.map(|(name, t)| (title_case(&spelling(name, &counts, &[])), t)).collect();
    object(json!({"areas": areas}))
}

fn among(samples: &[Sample]) -> Object {
    let rooms = names(&CORPUS["places"]["among us"]);
    let mut rows = vec![];
    for sample in samples {
        let found = tagged(sample, "place").into_iter().filter_map(|line| rooms.get(&key(line)));
        rows.extend(found.map(|room| (*room, sample.time)));
    }
    let skeld = texts(&CORPUS, "skeld_rooms");
    let only = rows.iter().filter(|(room, _)| skeld.contains(room)).count();
    object(json!({"areas": rows, "map": if only >= 3 { "The Skeld" } else { "" }, "source": "room names"}))
}

fn valorant(samples: &[Sample]) -> Object {
    let score = |sample: &Sample| -> Vec<i64> {
        list(&sample.signals, "score").iter().map(|n| number(Some(n)) as i64).collect()
    };
    let totals: Counter<Vec<i64>> = samples.iter().map(score).filter(|score| !score.is_empty()).collect();
    let mut kept: Vec<Vec<i64>> = totals.iter().filter(|(_, n)| *n >= 4).map(|(score, _)| score.clone()).collect();
    kept.retain(|score| *score != [0, 0]); // the start of a match, or of the next one
    let scores: Vec<String> = kept.iter().map(|score| format!("{}–{}", score[0], score[1])).collect();
    let panels = samples.iter().flat_map(|sample| tagged(sample, "panel"));
    let range = panels.filter(|line| key(line) == "shooting range").count();
    object(json!({"scores": scores, "map": if range >= 3 { "The Range" } else { "" }, "source": "HUD"}))
}

fn gamble(samples: &[Sample]) -> Object {
    let counters = samples.iter().flat_map(|sample| tagged(sample, "counter"));
    let days: Counter<String> = counters
        .filter_map(|line| Some(group(&re!(full, r"\W*DAY (\d{1,3})\W*").find(line)?, 1).to_string()))
        .collect();
    let day = steady(&days, 5);
    object(json!({"progress": if day.is_empty() { day } else { format!("Day {day}") }}))
}

#[cfg(test)]
mod tests {
    #[test]
    fn walks_a_set_like_cpython() {
        assert_eq!(super::set_order(&[9, 1, 8]), [8, 9, 1]);
    }
}
