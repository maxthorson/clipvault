//! `filters.py`: answers searches that stored facts settle, such as "valorant aces last week".

use std::collections::{HashMap, HashSet};

use chrono::{Days, Local};
use cv_core::pytext::{self, casefold, is_alnum};
use cv_core::{Json, Object, Result};
use cv_rules::data::{number, objects, start, text, texts};
use cv_rules::games::family;
use cv_rules::hud::{BANNERS, normalize};
use cv_rules::places;
use cv_rules::re::{group, search_any_case};
use indexmap::{IndexMap, IndexSet};
use serde_json::json;

use crate::Storage;

const ALIASES: &[(&str, &[&str])] = &[
    ("ace", &["aces", "aced"]),
    ("clutch", &["clutches", "clutched"]),
    ("kill", &["kills", "frag", "frags", "elimination", "eliminations", "eliminated"]),
    (
        "death",
        &[
            "you died",
            "deaths",
            "died",
            "got killed",
            "was killed",
            "taken out",
            "killed by",
            "died to",
            "died by",
            "slain by",
            "eliminated by",
        ],
    ),
    ("first place", &["1st place", "finished first", "finished 1st"]),
    ("timed challenge", &["time trial", "timed run"]),
    ("goal", &["goals", "scored"]),
    ("save", &["saves"]),
    ("assist", &["assists"]),
    ("drift", &["drifting", "drifts"]),
    ("double kill", &["double kills", "2k", "doublekill"]),
    ("triple kill", &["triple kills", "3k", "triplekill"]),
    ("quad kill", &["quad kills", "4k", "quadra kill"]),
    ("penta kill", &["pentakill", "5k"]),
    ("victory", &["win", "wins", "won", "victory royale"]),
    ("defeat", &["loss", "lost", "losses"]),
    ("spike planted", &["spike plant", "planted the spike"]),
    ("spike defused", &["spike defuse", "defused the spike"]),
];
const KILLS: &[&str] = &["kill", "double kill", "triple kill", "quad kill", "penta kill"];
const FILLER: &str = "a an the my me i all those that show find from for during last this in on at and with got get \
    where of clips clip game games map round match highlight highlights had was is did score scores mode modes area \
    room place places position coordinates to by near when we played playing car drove driving player someone somebody";
/// "The end" is a Minecraft dimension and also how people speak of any clip.
const COMMON: &[&str] = &["the end", "end"];
const RACED: &[&str] = &["first place", "finish"];
const RESULTS: &[&str] = &["victory", "defeat"];
const TECH: &str = r"\b(?:\d{3,4}p|\d{1,3}\s*fps|hdr|h\.?26[45]|hevc|av1|aac|opus|mp4|mov|mkv|\d+ audio tracks?|auto clipped|autoclipped)\b";
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn contains(text: &str, phrase: &str) -> bool {
    format!(" {text} ").contains(&format!(" {phrase} "))
}

fn is_banner(text: &str) -> bool {
    BANNERS.iter().any(|(kind, _)| *kind == text)
}

/// The longest value the text names, or "".
fn pick(text: &str, values: &IndexSet<String>) -> String {
    let mut values: Vec<&String> = values.iter().filter(|value| !value.is_empty()).collect();
    values.sort_by_key(|value| std::cmp::Reverse(value.chars().count()));
    values.into_iter().find(|value| contains(text, &normalize(value))).cloned().unwrap_or_default()
}

/// Words without a plural ending, so "fight" finds "Fights".
fn stems<'a>(words: impl IntoIterator<Item = &'a str>) -> HashSet<&'a str> {
    let stem = |word: &'a str| {
        let plural = word.chars().count() > 3 && word.ends_with('s') && !word.ends_with("ss");
        if plural { &word[..word.len() - 1] } else { word }
    };
    words.into_iter().map(stem).collect()
}

/// Puts a space for a phrase that stands on its own: the first one, or `every` one.
fn cut(text: &str, phrase: &str, every: bool) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c == '_' || is_alnum(c.encode_utf8(&mut [0; 4])));
    let (mut out, mut kept, mut at) = (String::new(), 0, 0);
    while let Some(found) = text[at..].find(phrase).filter(|_| !phrase.is_empty()) {
        let (from, to) = (at + found, at + found + phrase.len());
        if word(text[..from].chars().next_back()) || word(text[to..].chars().next()) {
            at = from + text[from..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out += &text[kept..from];
        out.push(' ');
        (kept, at) = (to, to);
        if !every {
            break;
        }
    }
    out + &text[kept..]
}

fn drop_phrase(text: &str, phrase: &str) -> String {
    pytext::squeeze(&cut(&pytext::squeeze(text), &normalize(phrase), false))
}

/// A clip that shows a race, not only a car.
fn raced(row: &Object) -> bool {
    texts(row, "activities").contains(&"Racing")
        || ["race_name", "race_position"].iter().any(|key| row.get(*key).is_some_and(pytext::truthy))
        || objects(row, "events").iter().any(|event| RACED.contains(&text(event, "type")))
}

fn shown_map<'a>(event: &'a Object, row: &'a Object) -> &'a str {
    if event.contains_key("map") { text(event, "map") } else { text(row, "map_name") }
}

/// The words of the query that give a date, and the end of the date they mean.
fn date_query(text: &str) -> (String, String) {
    let whole = |part: &str| pytext::int(part).unwrap_or_default();
    if let Some(found) = re!(search, r"\b(20\d\d)[-/](\d{1,2})[-/](\d{1,2})\b").find(text) {
        let [year, month, day] = [1, 2, 3].map(|index| whole(group(&found, index)));
        return (group(&found, 0).into(), format!("{year}-{month:02}-{day:02}"));
    }
    static NAMED: std::sync::LazyLock<Vec<cv_rules::re::Pattern>> = std::sync::LazyLock::new(|| {
        let pattern =
            |name: &&str| format!(r"\b(?:{name}|{})\.? +(\d{{1,2}})(?:st|nd|rd|th)?(?:,? +(20\d\d))?\b", &name[..3]);
        MONTHS.iter().map(|name| search_any_case(&pattern(name))).collect()
    });
    for (month, pattern) in (1..).zip(NAMED.iter()) {
        if let Some(found) = pattern.find(text) {
            let date = format!("{}-{month:02}-{:02}", group(&found, 2), whole(group(&found, 1)));
            return (group(&found, 0).into(), date);
        }
    }
    if let Some(found) = re!(search, r"\b(today|yesterday)\b").find(text) {
        let ago = Days::new(u64::from(group(&found, 1) == "yesterday"));
        let date = Local::now().date_naive() - ago;
        return (group(&found, 0).into(), date.format("%Y-%m-%d").to_string());
    }
    Default::default()
}

fn matches_media(media: &Object, terms: &[String]) -> bool {
    let empty = Object::new();
    let part = |key: &str| media.get(key).and_then(Json::as_object).unwrap_or(&empty);
    let (video, capture, audio) = (part("video"), part("capture"), objects(media, "audio"));
    let is = |row: &Object, key: &str| row.get(key).is_some_and(pytext::truthy);
    let codec = casefold(text(video, "codec_name"));
    let mut values: HashSet<String> = HashSet::from([codec.clone(), casefold(text(part("file"), "extension"))]);
    if codec == "hevc" {
        values.insert("h265".into());
    }
    if is(video, "height") {
        values.insert(format!("{}p", pytext::general(number(video.get("height")))));
    }
    if is(video, "fps") {
        values.insert(format!("{}fps", pytext::round_int(number(video.get("fps")))));
    }
    if is(capture, "hdr_enabled") {
        values.insert("hdr".into());
    }
    if is(capture, "is_autoclipped") {
        values.insert("autoclipped".into());
    }
    if media.contains_key("audio") {
        values.insert(format!("{}audiotrack", audio.len()));
        values.extend(audio.iter().map(|track| casefold(text(track, "codec_name"))));
    }
    terms.iter().all(|term| values.contains(&term.replace([' ', '.'], "").replace("tracks", "track")))
}

struct Match {
    clip: i64,
    recorded: String,
    start: Json,
    label: String,
    exact: bool,
    strong: bool,
}

/// The matching clips, or None if the query needs the text search.
pub fn filtered(storage: &Storage, query: &str, limit: usize) -> Result<Option<Vec<Object>>> {
    // Quoted stand-alone speech is handled by the literal full-text path.
    let rows = storage.indexed_facts()?;
    if rows.is_empty() {
        return Ok(None);
    }
    let filler: HashSet<&str> = FILLER.split_whitespace().collect();
    let mut said = casefold(query);
    let (date_raw, date) = date_query(&said);
    if !date.is_empty() {
        said = said.replace(&date_raw, " ");
    }
    let target = re!(search, r"\b(\d{1,2}:[0-5]\d(?:\.\d{3})?)\s+target\b")
        .find(&said)
        .map(|found| (group(&found, 0).to_string(), group(&found, 1).to_string()));
    if let Some((whole, _)) = &target {
        said = said.replace(whole, " ");
    }
    let time = re!(search, r"\b([01]?\d|2[0-3]):([0-5]\d)(?::([0-5]\d))?\s*(am|pm)?\b")
        .find(&said)
        .map(|found| [0, 1, 2, 3, 4].map(|index| group(&found, index).to_string()));
    let mut clock = String::new();
    if let Some([whole, hour, minute, second, half]) = &time {
        let mut hour = pytext::int(hour).unwrap_or_default();
        if !half.is_empty() {
            hour = hour % 12 + if half == "pm" { 12 } else { 0 };
        }
        clock = format!("{hour:02}:{minute}");
        if !second.is_empty() {
            clock += &format!(":{second}");
        }
        said = said.replace(whole, " ");
    }
    let channel = re!(search, r#"\b(chat|mic|voice|game):\s*("[^"]+"|\S+)"#)
        .find(&said)
        .map(|found| [0, 1, 2].map(|index| group(&found, index).to_string()));
    if let Some([whole, ..]) = &channel {
        said = said.replace(whole, " ");
    }
    let said = re!(search, r"(?<!\S)(\d{1,3})\s*[-–—]\s*(\d{1,3})(?!\S)")
        .replace_with(&said, |found| format!("{}-{}", group(found, 1), group(found, 2)));
    let tech: Vec<String> = re!(search, TECH).all(&said).into_iter().map(String::from).collect();
    let mut said = normalize(&re!(search, TECH).replace(&said, " "));
    let mut count = None;
    let counted = re!(search, r"\b(\d{1,2}) (?:kills?|eliminations?|frags?)\b").find(&said).map(|found| {
        let whole = found.get(0).expect("the whole match");
        (whole.start(), whole.end(), pytext::int(group(&found, 1)))
    });
    if let Some((from, to, n)) = counted {
        count = n;
        said.replace_range(from..to, "kill");
    }
    let personal = re!(search, r"\b(?:my|i)\b").matches(&said);

    let mut games: IndexSet<String> =
        rows.iter().map(|(_, game, _)| game.clone()).filter(|game| game != "Unknown").collect();
    let mut prefixes = vec![];
    for game in &games {
        let words = pytext::split(game);
        if words.first().is_some_and(|word| word.chars().count() >= 4) {
            prefixes.extend((1..words.len()).map(|n| words[..n].join(" ")));
        }
    }
    games.extend(prefixes);
    games.extend(["Valorant", "Fortnite", "Counter-Strike 2", "Overwatch 2"].map(String::from));
    let mut game = pick(&said, &games);
    if !game.is_empty() {
        said = drop_phrase(&said, &game);
    } else if contains(&said, "victory royale") {
        game = "Fortnite".into();
    }
    let asked_game = normalize(&game);
    let is_game = |title: &str| game.is_empty() || (normalize(title) + " ").starts_with(&format!("{asked_game} "));
    let first_said: HashSet<String> =
        pytext::split(&said).into_iter().filter(|word| !filler.contains(word)).map(String::from).collect();
    let scoped: Vec<&(i64, String, Object)> = rows.iter().filter(|(_, title, _)| is_game(title)).collect();
    let near = rows.iter().filter(|(_, title, _)| game.is_empty() || normalize(title).starts_with(&asked_game));
    let mut maps: IndexSet<String> = near.map(|(_, _, row)| text(row, "map_name").to_string()).collect();
    for (title, names) in places::maps() {
        if game.is_empty() || places::game_key(&game) == places::game_key(title) {
            let fits = |name: &&String| !is_banner(&normalize(name)) || !game.is_empty() || contains(&said, "map");
            maps.extend(names.iter().filter(fits).cloned());
        }
    }
    if game.is_empty() && !contains(&said, "map") {
        maps.retain(|name| !is_banner(&normalize(name)));
    }
    let usable = |value: &str, said: &str| {
        // One ordinary word names a room or a mode only if nothing else was asked.
        let words = normalize(value);
        if game.is_empty() && COMMON.contains(&words.as_str()) {
            return COMMON.contains(&normalize(query).as_str()) || contains(said, "dimension");
        }
        !game.is_empty() || !pytext::is_alpha(&words) || first_said.iter().all(|word| *word == words)
    };

    let areas = scoped.iter().flat_map(|(_, _, row)| objects(row, "areas")).map(|area| text(area, "name"));
    let local: IndexSet<String> = areas.filter(|name| usable(name, &said)).map(String::from).collect();
    let area = pick(&pytext::squeeze(&said), &local);
    if !area.is_empty() {
        said = drop_phrase(&said, &area);
    }
    let mut contexts: IndexSet<String> = scoped.iter().flat_map(|(_, _, row)| places::labels(row)).collect();
    contexts.retain(|value| !is_banner(&normalize(value)) && value != "Racing" && usable(value, &said));
    let mut context: Vec<String> = vec![];
    loop {
        let value = pick(&pytext::squeeze(&said), &contexts);
        if value.is_empty() {
            break;
        }
        contexts.shift_remove(&value);
        said = drop_phrase(&said, &value);
        context.push(value);
    }
    let mut race = re!(search, r"\b(?:races?|racing|raced)\b").find(&said).map(|found| group(&found, 0).to_string());
    let driving = race.as_deref() == Some("racing");
    let races = |(_, title, row): &&&(i64, String, Object)| raced(row) || driving && family(title) == "racing";
    let racing: HashSet<i64> = scoped.iter().filter(races).map(|(clip, ..)| *clip).collect();
    match &race {
        Some(word) if !racing.is_empty() || !game.is_empty() => said = drop_phrase(&said, word),
        _ => race = None,
    }
    let possible = contains(&said, "possible");
    let name = pick(&pytext::squeeze(&said), &maps);
    if !name.is_empty() {
        if possible {
            said = cut(&said, "possible", true);
        }
        said = drop_phrase(&said, &name);
    }
    let mut events: IndexSet<&str> = IndexSet::new();
    if channel.is_none() {
        let mut aliases: IndexMap<&str, &str> = IndexMap::new();
        for (kind, _) in BANNERS {
            aliases.insert(kind, kind);
            let others = ALIASES.iter().filter(|(known, _)| known == kind).flat_map(|(_, terms)| *terms);
            aliases.extend(others.map(|term| (*term, *kind)));
        }
        let mut aliases: Vec<(&str, &str)> = aliases.into_iter().collect();
        aliases.sort_by_key(|(term, _)| std::cmp::Reverse(term.len()));
        for (term, kind) in aliases {
            if contains(&said, term) {
                events.insert(kind);
                said = cut(&said, term, true);
            }
        }
    }
    if race.is_some() && events.shift_remove("victory") {
        events.insert("first place");
    }
    let dated = !date.is_empty() || !clock.is_empty();
    let asked_facts = dated
        || !(events.is_empty() && name.is_empty() && game.is_empty() && tech.is_empty())
        || channel.is_some()
        || target.is_some();
    if !(asked_facts || !area.is_empty() || !context.is_empty() || race.is_some()) {
        return Ok(None);
    }
    let remaining = stems(pytext::split(&said).into_iter().filter(|word| !filler.contains(word)));
    let asked = normalize(query);
    let other = if contains(&asked, "round") {
        "match"
    } else if contains(&asked, "match") {
        "round"
    } else {
        ""
    };
    let wants_kill = events.contains("kill");
    let map_wanted = normalize(&name);

    let mut matches: Vec<Match> = vec![];
    for (clip, title, row) in &rows {
        let seen = objects(row, "events");
        let recorded = text(row, "recorded_at").to_string();
        if normalize(text(row, "title")) == asked {
            // A pasted card title always finds its clip, even if its place and
            // its events were recorded a few seconds apart.
            let first = seen.iter().find(|e| events.contains(text(e, "type")) && text(e, "source") != "kill feed");
            matches.push(Match {
                clip: *clip,
                recorded,
                start: first.and_then(|event| event.get("start").cloned()).unwrap_or_default(),
                label: first.map_or("", |event| text(event, "title")).into(),
                exact: true,
                strong: true,
            });
            continue;
        }
        let empty = Object::new();
        let media = row.get("media").and_then(Json::as_object).unwrap_or(&empty);
        if !tech.is_empty() && !matches_media(media, &tech) {
            continue;
        }
        if race.is_some() && !racing.contains(clip) {
            continue;
        }
        if !context.is_empty() {
            let labels = places::labels(row);
            if !context.iter().all(|value| labels.contains(value)) {
                continue;
            }
        }
        let spans: Vec<&Object> = objects(row, "areas").into_iter().filter(|span| text(span, "name") == area).collect();
        if !area.is_empty() && spans.is_empty() {
            continue;
        }
        if target.as_ref().is_some_and(|(_, wanted)| row.get("target").and_then(Json::as_str) != Some(wanted)) {
            continue;
        }
        if !is_game(title) {
            continue;
        }
        let candidate = possible && !name.is_empty() && texts(row, "map_candidates").contains(&name.as_str());
        let here = |event: &Object| normalize(shown_map(event, row)) == map_wanted;
        if !name.is_empty() && !candidate && !here(&empty) && !seen.iter().any(|event| here(event)) {
            continue;
        }
        let from = |start: usize| recorded.char_indices().nth(start).map_or("", |(at, _)| &recorded[at..]);
        let day = &recorded[..recorded.len() - from(10).len()];
        if !date.is_empty() && !day.ends_with(&date) || !clock.is_empty() && !from(11).starts_with(&clock) {
            continue;
        }
        let mut targets: Vec<&Object> = seen
            .into_iter()
            .filter(|event| {
                let kind = text(event, "type");
                let kill = wants_kill && KILLS.contains(&kind);
                (events.contains(kind) || kill)
                    && text(event, "source") != "kill feed"
                    && (!personal && !kill || text(event, "scope") == "player" || RESULTS.contains(&kind))
            })
            .collect();
        if !name.is_empty() && !possible {
            targets.retain(|event| here(event));
        }
        // A banner known to close the other kind of contest is not an answer.
        if !other.is_empty() {
            targets.retain(|event| !(RESULTS.contains(&text(event, "type")) && text(event, "level") == other));
        }
        if !area.is_empty() && !targets.is_empty() {
            let inside = |event: &Object, span: &Object| {
                start(span) - 0.5 <= start(event) && start(event) <= number(span.get("end")) + 0.5
            };
            targets.retain(|event| spans.iter().any(|span| inside(event, span)));
        }
        if count.is_some_and(|n| targets.iter().filter(|event| text(event, "type") == "kill").count() as i64 != n) {
            continue;
        }
        let mut types: HashSet<&str> = targets.iter().map(|event| text(event, "type")).collect();
        if KILLS.iter().any(|kind| types.contains(kind)) {
            types.insert("kill");
        }
        if !events.iter().all(|kind| types.contains(kind)) {
            continue;
        }
        let first = targets.first();
        let mut start = first.and_then(|event| event.get("start").cloned()).unwrap_or_default();
        let mut label = first.map_or("", |event| text(event, "title")).to_string();
        if candidate {
            label = format!("Possible {name}");
            if start.is_null() {
                start = 0.0.into();
            }
        }
        if !spans.is_empty() && targets.is_empty() {
            (start, label) = (spans[0].get("start").cloned().unwrap_or_default(), area.clone());
        }
        if let Some([_, track, wanted]) = &channel {
            let track = if track == "voice" { "mic" } else { track.as_str() };
            let wanted = normalize(wanted);
            let Some(item) = storage.get_clip_detail(*clip)? else { continue };
            let parts = objects(&item, "transcript_segments");
            let spoken = |part: &&&Object| {
                casefold(text(part, "channel")) == track && contains(&normalize(text(part, "text")), &wanted)
            };
            let Some(part) = parts.iter().find(spoken) else { continue };
            start = part.get("start").cloned().unwrap_or_default();
            label = text(part, "channel").into();
        }
        // The end of a match and a real race come before lesser answers.
        let ended = |event: &&Object| RESULTS.contains(&text(event, "type")) && text(event, "level") == "match";
        let strong = targets.iter().any(ended) || race.is_some() && raced(row);
        matches.push(Match { clip: *clip, recorded, start, label, exact: false, strong });
    }
    matches.sort_by(|a, b| (b.exact, b.strong, &b.recorded).cmp(&(a.exact, a.strong, &a.recorded)));

    let mut output: Vec<Object> = vec![];
    'batches: for batch in matches.chunks(100) {
        let ids: Vec<i64> = batch.iter().map(|found| found.clip).collect();
        let clips = storage.clips_by_ids(&ids)?;
        let clips: HashMap<i64, Object> =
            clips.into_iter().map(|row| (row["id"].as_i64().unwrap_or_default(), row)).collect();
        for found in batch {
            let Some(mut clip) = clips.get(&found.clip).cloned() else { continue };
            let words = normalize(&["summary", "transcript", "filename", "tags"].map(|key| text(&clip, key)).join(" "));
            if !found.exact && !remaining.is_subset(&stems(pytext::split(&words))) {
                continue;
            }
            let by = if found.label.is_empty() { "metadata" } else { "highlight" };
            for (key, value) in [
                ("matched_by", json!([by])),
                ("matched_speech", channel.is_some().into()),
                ("match_start", found.start.clone()),
                ("match_title", found.label.as_str().into()),
                ("search_score", 1.0.into()),
            ] {
                clip.insert(key.into(), value);
            }
            output.push(clip);
            if output.len() >= limit {
                break 'batches;
            }
        }
    }
    if output.is_empty() && !remaining.is_empty() && !asked_facts {
        return Ok(None); // The printed value was a coincidence. Let the text search look at every word.
    }
    storage.with_highlights(output).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_are_cut_only_where_they_stand_alone() {
        assert_eq!(cut("win winner win", "win", true), "  winner  ");
        assert_eq!(cut("win winner win", "win", false), "  winner win");
        assert_eq!(cut("rewin éwin win", "win", false), "rewin éwin  ");
        assert_eq!(cut("a b", "", true), "a b");
        assert_eq!(pytext::unique(stems(["fights", "boss", "gas"])).len(), 3);
        assert!(stems(["fights"]).contains("fight") && stems(["boss"]).contains("boss"));
    }

    #[test]
    fn dates_are_read_in_every_form() {
        for (text, date) in [
            ("clips from 2026-9-4", "2026-09-04"),
            ("sept 3", ""),
            ("sep 3rd, 2026 aces", "2026-09-03"),
            ("may. 12", "-05-12"),
            ("march 1st", "-03-01"),
            ("nothing", ""),
        ] {
            assert_eq!(date_query(text).1, date, "{text}");
        }
        assert_eq!(date_query("aces yesterday").0, "yesterday");
    }
}
