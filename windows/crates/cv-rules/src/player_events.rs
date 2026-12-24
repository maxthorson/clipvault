//! `player_events.py`, without the parts that look at pictures.

use std::collections::BTreeSet;

use cv_core::pytext::{Counter, capitalize, casefold, first_max, is_digit, squeeze, strip, truthy};
use cv_core::{Json, Object, Sample};
use serde_json::json;

use crate::data::{list, number, text, texts};
use crate::re::{group, re};

/// `alike`: difflib's ratio.
pub use cv_core::pytext::ratio as alike;

/// Awards that need an owner.
pub const AWARDS: &[&str] = &["ace", "clutch"];
/// Valorant agents.
pub const AGENTS: &[&str] = &[
    "Astra",
    "Breach",
    "Brimstone",
    "Chamber",
    "Clove",
    "Cypher",
    "Deadlock",
    "Fade",
    "Gekko",
    "Harbor",
    "Iso",
    "Jett",
    "KAY/O",
    "Killjoy",
    "Miks",
    "Neon",
    "Omen",
    "Phoenix",
    "Raze",
    "Reyna",
    "Sage",
    "Skye",
    "Sova",
    "Tejo",
    "Veto",
    "Viper",
    "Vyse",
    "Waylay",
    "Yoru",
];
/// Minecraft mobs that can kill.
pub const MOBS: &[&str] = &[
    "Blaze",
    "Bogged",
    "Breeze",
    "Cave Spider",
    "Creaking",
    "Creeper",
    "Drowned",
    "Elder Guardian",
    "Ender Dragon",
    "Enderman",
    "Endermite",
    "Evoker",
    "Ghast",
    "Guardian",
    "Hoglin",
    "Husk",
    "Iron Golem",
    "Magma Cube",
    "Phantom",
    "Piglin",
    "Piglin Brute",
    "Pillager",
    "Ravager",
    "Shulker",
    "Silverfish",
    "Skeleton",
    "Slime",
    "Spider",
    "Stray",
    "Vex",
    "Vindicator",
    "Warden",
    "Witch",
    "Wither",
    "Wither Skeleton",
    "Wolf",
    "Zoglin",
    "Zombie",
    "Zombie Villager",
    "Zombified Piglin",
];
/// Minecraft deaths without a killer.
pub const FALLS: &[&str] = &[
    "fell from a high place",
    "hit the ground too hard",
    "fell out of the world",
    "tried to swim in lava",
    "burned to death",
    "went up in flames",
    "drowned",
    "starved to death",
    "suffocated in a wall",
    "froze to death",
    "withered away",
    "was pricked to death",
    "was struck by lightning",
    "discovered the floor was lava",
    "experienced kinetic energy",
    "was squashed by a falling anvil",
];

/// The one name an OCR reading is close to, or "". Python's default minimum is 0.8.
pub fn closest<'a>(text: &str, names: &[&'a str], minimum: f64) -> &'a str {
    let text = casefold(text);
    let (mut best, mut second) = ((0.0, ""), None);
    for name in names {
        let score = alike(&text, &casefold(name));
        if best.1.is_empty() || score > best.0 {
            second = (!best.1.is_empty()).then_some(best.0);
            best = (score, *name);
        } else if second.is_none_or(|second| score > second) {
            second = Some(score);
        }
    }
    let clear = second.is_none_or(|second| best.0 - second >= 0.08);
    if best.0 >= minimum && clear { best.1 } else { "" }
}

/// Whether an OCR line holds a name, allowing about one bad letter in five.
pub fn named(name: &str, text: &str) -> bool {
    let [name, text] = [name, text].map(|s| re!(search, r"\W|_").replace(&casefold(s), ""));
    let letters: Vec<char> = text.chars().collect();
    let size = name.chars().count();
    if size < 3 || letters.len() < 3 {
        return false;
    }
    if letters.len() < size {
        return letters.len() as f64 >= 0.8 * size as f64 && alike(&name, &text) >= 0.8;
    }
    letters.windows(size).any(|part| alike(&name, &part.iter().collect::<String>()) >= 0.8)
}

/// A name of one word, or "". With several words, icon noise cannot be ruled out.
pub fn clean_name(text: &str) -> String {
    let words = re!(search, r"[\w.-]+").all(text).into_iter().map(|word| word.trim_matches(['.', '-']));
    let words: Vec<&str> = words.filter(|word| re!(search, r"\w{3}").matches(word) && !is_digit(word)).collect();
    if let [word] = words[..] { word.into() } else { String::new() }
}

/// The cause on a Minecraft death screen: None without the heading, "" if it cannot be read.
pub fn minecraft_death(lines: &[String]) -> Option<String> {
    let lines: Vec<String> = lines.iter().map(|line| squeeze(line)).filter(|line| !line.is_empty()).collect();
    let heading = |line: &String| {
        let letters = re!(search, "[^a-z ]").replace(&casefold(line), "");
        alike(strip(&letters), "you died") >= 0.75
    };
    let after = lines.iter().position(heading)? + 1;
    for i in after..lines.len().min(after + 2) {
        let tail = lines[i..lines.len().min(i + 2)].join(" ");
        let killed =
            re!(search_any_case, r"\b(?:slain|shot|killed|blown up|fireballed|impaled|stung|squashed) b[yu] (.+)");
        if let Some(found) = killed.find(&tail) {
            let words = re!(search, "[A-Za-z]+").all(group(&found, 1));
            for n in (1..=words.len().min(3)).rev() {
                let name = closest(&words[..n].join(" "), MOBS, 0.84);
                if !name.is_empty() {
                    return Some(name.into());
                }
            }
        }
        let folded = casefold(&lines[i]);
        let words = re!(search, "[a-z]+").all(&folded);
        for phrase in FALLS {
            let n = phrase.split(' ').count();
            let part = |k: usize| words[k..words.len().min(k + n)].join(" ");
            if (1..words.len()).any(|k| alike(&part(k), phrase) >= 0.85) {
                return Some(phrase.to_string());
            }
        }
    }
    Some(String::new())
}

fn event(kind: &str, start: f64, source: &str) -> Json {
    json!({"type": kind, "start": start, "title": capitalize(kind), "scope": "player", "source": source})
}

fn is_set(sample: &Sample, key: &str) -> bool {
    sample.signals.get(key).is_some_and(truthy)
}

/// A stored list of integers.
fn integers(value: &Json) -> Vec<i64> {
    value.as_array().into_iter().flatten().map(|n| number(Some(n)) as i64).collect()
}

/// Who earned an award: "you", "teammate", "enemy" or "" if that is not clear.
///
/// The name on the banner must match the killer of a visible feed row, or the teammate
/// being watched. Conflicting sides, or a local death just before, prove nothing.
pub(crate) fn owner(samples: &[Sample], start: f64, end: f64) -> String {
    let within = |sample: &&Sample, from: f64, to: f64| from <= sample.time && sample.time <= to;
    let award = |sample: &Sample| sample.signals.get("award").and_then(Json::as_object).cloned().unwrap_or_default();
    let banners: Vec<Object> = samples.iter().filter(|s| within(s, start, end + 0.5)).map(award).collect();
    let mut tokens = BTreeSet::new();
    for name in banners.iter().flat_map(|banner| texts(banner, "names")) {
        tokens.insert(name);
        tokens.extend(cv_core::pytext::split(name).into_iter().filter(|word| word.chars().count() >= 5));
    }
    let shown = |line: &str| tokens.iter().any(|token| named(token, line));
    let mut sides = BTreeSet::new();
    for award in samples.iter().filter(|s| within(s, start - 1.0, end + 2.0)).map(award) {
        for row in list(&award, "rows") {
            if shown(row[1].as_str().unwrap_or("")) {
                sides.insert(row[0].as_str().unwrap_or("").to_string());
            }
        }
        if shown(text(&award, "watching")) {
            sides.insert("teammate".into());
        }
    }
    let died = || {
        let mut near = samples.iter().filter(|s| within(s, start - 6.0, start + 0.5));
        near.any(|s| rows(s, "deaths").iter().any(|row| row.2 != 0))
    };
    match sides.pop_first() {
        Some(side) if sides.is_empty() && !(side == "you" && died()) => side,
        _ => String::new(),
    }
}

/// Rows as (place, seam, sure). Artifacts before hud-7 only kept a count.
fn rows(sample: &Sample, field: &str) -> Vec<(f64, i64, i64)> {
    match sample.signals.get(field) {
        Some(Json::Array(rows)) => {
            rows.iter().map(|row| (number(row.get(0)), number(row.get(1)) as i64, number(row.get(2)) as i64)).collect()
        }
        Some(count) => (0..number(Some(count)) as i64).map(|i| (i as f64, 0, 1)).collect(),
        None => vec![],
    }
}

pub(crate) struct Row {
    first: usize,
    last: usize,
    at: f64,
    seam: i64,
    /// Samples with a clear outline, and with one that was only hinted at.
    seen: i64,
    faint: i64,
    medals: usize,
}

/// Follow each local row. It only moves up, and new rows land below it.
pub(crate) fn feed_rows(samples: &[Sample], field: &str) -> Vec<Row> {
    let mut tracks: Vec<Row> = vec![];
    for (i, sample) in samples.iter().enumerate() {
        let mut used = vec![];
        let mut visible = rows(sample, field);
        visible.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        for (at, seam, sure) in visible {
            let gap = if seam != 0 { 3 } else { 2 };
            let known = tracks.iter().enumerate().filter(|(k, track)| {
                track.at >= at - 0.3 && !used.contains(k) && (track.seam - seam).abs() <= 6 && i - track.last <= gap
            });
            let k = known.min_by(|a, b| a.1.at.total_cmp(&b.1.at)).map(|(k, _)| k).unwrap_or_else(|| {
                tracks.push(Row { first: i, last: i, at, seam, seen: 0, faint: 0, medals: 0 });
                tracks.len() - 1
            });
            used.push(k);
            let track = &mut tracks[k];
            (track.at, track.seam, track.last) = (at, seam, i);
            track.seen += sure;
            track.faint += i64::from(sure == 0);
        }
    }
    let firsts = |clear: bool| -> Vec<usize> {
        tracks.iter().filter(|track| !clear || track.seen != 0).map(|track| track.first).collect()
    };
    let (all, clear) = (firsts(false), firsts(true));
    for track in &mut tracks {
        // A medal can come late, but once another row lands it belongs to that one.
        let others = if track.seen != 0 { &all } else { &clear };
        let next = others.iter().copied().filter(|first| *first > track.first).min();
        let end = (track.first + 5).min(next.unwrap_or(usize::MAX)).min(samples.len());
        track.medals = samples[track.first..end].iter().filter(|sample| is_set(sample, "medal")).count();
    }
    // An outline that never came out clearly needs a lasting row and a lasting medal of
    // its own, with no clear row that could have earned it.
    tracks.retain(|track| {
        track.seen != 0
            || field == "kills"
                && track.faint >= 3
                && track.medals >= 2
                && clear.iter().all(|first| track.first.abs_diff(*first) > 4)
    });
    tracks
}

/// Samples in which a lasting kill row begins that needs proof that it is the player's.
pub fn unproven(samples: &[Sample]) -> Vec<usize> {
    let rows = feed_rows(samples, "kills").into_iter();
    let doubtful = |row: &Row| row.first > 0 && (row.seen == 0 || row.seen >= 3 && row.medals == 0);
    rows.filter(doubtful).map(|row| row.first).collect()
}

/// Whether a followed row is the player's own kill or death.
///
/// A kill also needs the player's medal. Weapon skins redraw it, so a row that stays up
/// without one counts unless a teammate is being watched.
fn proven(row: &Row, field: &str, near: &[Sample]) -> bool {
    if field == "deaths" {
        return row.seen >= 2;
    }
    if row.seen != 0 && row.medals > 0 {
        return row.seen + row.faint >= 2;
    }
    (row.seen >= 3 || row.seen == 0) && !near.iter().any(|sample| is_set(sample, "watching"))
}

/// Valorant kills and deaths. `cv_vision::hud::collect` reads names around the deaths.
///
/// A row already visible at cut-in isn't new.
pub fn transitions(samples: &[Sample]) -> Vec<Json> {
    let mut events = vec![];
    for (field, kind, source) in [("deaths", "death", "local victim marker"), ("kills", "kill", "personal award")] {
        for row in feed_rows(samples, field) {
            let near = &samples[row.first..samples.len().min(row.first + 5)];
            if row.first > 0 && proven(&row, field, near) {
                events.push(event(kind, samples[row.first].time, source));
            }
        }
    }
    events.sort_by(|a, b| number(a.get("start")).total_cmp(&number(b.get("start"))));
    events
}

/// Victories and defeats by FLAWLESS, which names no winner. Only the score beside it can,
/// by one point.
pub(crate) fn flawless(samples: &[Sample]) -> Vec<(f64, &'static str)> {
    let shown = samples.iter().filter(|s| s.text.iter().any(|line| re!(full, r"\W*FLAWLESS\W*").matches(line)));
    let times: Vec<f64> = shown.map(|sample| sample.time).collect();
    let score = |begin: f64, end: f64| {
        let near = samples.iter().filter(|s| is_set(s, "score") && begin <= s.time && s.time <= end);
        let seen: Counter<Vec<i64>> = near.map(|sample| integers(&sample.signals["score"])).collect();
        match seen.most_common()[..] {
            [(score, n)] if n >= 2 => Some(score.clone()),
            [(score, n), (_, other), ..] if n >= 2 && n > 3 * other => Some(score.clone()),
            _ => None,
        }
    };
    let mut found = vec![];
    for (i, &start) in times.iter().enumerate() {
        if i > 0 && start - times[i - 1] <= 10.0 {
            continue;
        }
        // The score changes just before the word, so a clip that ends there still shows it.
        let before = score(start - 20.0, start - 4.0);
        let after = score(start, start + 8.0).or_else(|| score(start - 1.0, start + 8.0));
        let (Some(before), Some(after)) = (before, after) else { continue };
        match [after[0] - before[0], after[1] - before[1]] {
            [1, 0] => found.push((start, "victory")),
            [0, 1] => found.push((start, "defeat")),
            _ => {}
        }
    }
    found
}

/// Times at which the bar is empty after the player was seen alive.
///
/// Many islands respawn at once without naming the killer.
pub(crate) fn fortnite_deaths(samples: &[Sample]) -> Vec<f64> {
    let health = |sample: &Sample| text(&sample.signals, "health").to_string();
    let (mut down, mut alive, mut falling) = (vec![], None, false);
    for (i, sample) in samples.iter().enumerate() {
        let t = sample.time;
        match (health(sample).as_str(), alive) {
            ("alive", _) => (alive, falling) = (Some(t), false),
            ("empty", Some(alive)) if falling || t - alive <= 1.5 => {
                let around: Vec<String> = samples[i - 1..samples.len().min(i + 2)].iter().map(health).collect();
                if falling || around != ["alive", "empty", "alive"] {
                    if falling {
                        // The bar can be hidden for seconds before the player is back.
                        let last = down.iter().copied().fold(f64::MIN, f64::max);
                        down.extend(samples[..i].iter().map(|s| s.time).filter(|time| *time >= last));
                    }
                    down.extend([t, t + 0.5]);
                    falling = true;
                }
            }
            _ => {}
        }
    }
    down
}

struct Victim {
    first: f64,
    last: f64,
    names: Vec<String>,
    /// Number of samples that named the victim.
    seen: usize,
}

/// One event per victim. Notices last about three seconds and can overlap.
pub(crate) fn fortnite_kills(samples: &[Sample]) -> Vec<Json> {
    let Some(opening) = samples.first().map(|sample| sample.time) else { return vec![] };
    let (mut tracks, mut knocks): (Vec<Victim>, Vec<f64>) = (vec![], vec![]);
    for sample in samples {
        let t = sample.time;
        let mut names = BTreeSet::new();
        for line in &sample.text {
            let line = squeeze(&re!(search, r"[^\w' -]").replace(&casefold(line), " "));
            let killed =
                re!(full, r"you (?:killed|eliminated)(?: (\S.*))?|eliminated (?!(?:[b8e]y?|sy|bv)\b)([\w-]{2,24})");
            if line == "you knocked down" {
                knocks.push(t);
            } else if let Some(found) = killed.find(&line) {
                names.insert(format!("{}{}", group(&found, 1), group(&found, 2)));
            }
        }
        // A medal without a name belongs to the victim named beside it.
        if names.len() > 1 {
            names.remove("");
        }
        for name in names {
            let same = |track: &&mut Victim| {
                t - track.last <= 2.0
                    && (name.is_empty()
                        || track.names.is_empty()
                        || track.names.iter().any(|known| alike(&name, known) >= 0.5))
            };
            let k = tracks.iter_mut().rev().find(same);
            let track = match k {
                Some(track) => track,
                None => {
                    tracks.push(Victim { first: t, last: f64::MIN, names: vec![], seen: 0 });
                    tracks.last_mut().unwrap()
                }
            };
            track.seen += (track.last != t) as usize;
            track.last = t;
            if !name.is_empty() {
                track.names.push(name);
            }
        }
    }
    let lines = feed_lines(samples);
    let onsets: Vec<f64> = lines.iter().map(|line| line.first).collect();
    let mut starts: Vec<f64> = vec![];
    let mut before = f64::MIN; // when the last victim's notice ended
    for track in tracks {
        let mut first = track.first;
        if track.seen < 2 || first == opening {
            continue;
        }
        // A misread name looks like another victim, but adds no line to the feed.
        if let Some(last) = starts.last().filter(|_| first - before <= 2.0) {
            let mut meanwhile = samples.iter().filter(|s| first <= s.time && s.time <= track.last);
            let landed = onsets.iter().filter(|t| last - 1.0 <= **t && **t <= track.last).count();
            if meanwhile.any(|sample| is_set(sample, "feed")) && landed < 2 {
                before = track.last;
                continue;
            }
        }
        before = track.last;
        // The knockdown decided this fight. It counts only once it is confirmed.
        let run: Vec<f64> = knocks.iter().copied().filter(|t| 0.0 < first - t && first - t <= 6.0).collect();
        let from = run.windows(2).rposition(|pair| pair[1] - pair[0] > 1.0).map_or(0, |gap| gap + 1);
        if let (Some(begin), Some(end)) = (run.get(from), run.last())
            && first - end <= 3.0
            && *begin > opening
        {
            first = *begin;
        }
        // The feed line lands with the kill, also when the notice is unreadable.
        let landed = onsets
            .iter()
            .rfind(|t| first - 1.5 <= **t && **t < first && starts.iter().all(|start| (*t - start).abs() > 0.5));
        starts.push(landed.copied().unwrap_or(first));
    }
    // One swing can defeat two players, but the notice names one of them.
    // Its two lines land together, and stay up together.
    let mut together = onsets.clone();
    together.sort_by(f64::total_cmp);
    together.dedup();
    for first in together {
        let landed: Vec<&FeedLine> =
            lines.iter().filter(|line| first <= line.first && line.first <= first + 0.5).collect();
        let up_at = |t: &f64| landed.iter().filter(|line| line.times.contains(t)).count();
        let count = landed.iter().flat_map(|line| &line.times).map(up_at).max().unwrap_or(0);
        let (close, others): (Vec<f64>, Vec<f64>) =
            starts.iter().partition(|t| first - 1.5 <= **t && **t <= first + 1.5);
        if !close.is_empty() && !others.iter().any(|t| 0.0 < t - first && t - first <= 6.0) {
            starts.extend((close.len()..count).map(|_| close[0]));
        }
    }
    starts.sort_by(f64::total_cmp);
    starts.into_iter().map(|start| event("kill", start, "personal award")).collect()
}

struct FeedLine {
    first: f64,
    last: f64,
    top: i64,
    right: i64,
    times: Vec<f64>,
}

/// The player's own feed lines, with when each landed and was seen.
fn feed_lines(samples: &[Sample]) -> Vec<FeedLine> {
    let mut tracks: Vec<FeedLine> = vec![];
    for sample in samples {
        let mut used = vec![];
        for row in list(&sample.signals, "feed") {
            let row = integers(row);
            let (top, right) = (row[0], row[2]);
            let same = |(k, track): (usize, &FeedLine)| {
                (track.right - right).abs() <= 6
                    && top <= track.top + 4
                    && sample.time - track.last <= 3.0
                    && !used.contains(&k)
            };
            let k = tracks.iter().enumerate().position(same).unwrap_or_else(|| {
                tracks.push(FeedLine { first: sample.time, last: sample.time, top, right, times: vec![] });
                tracks.len() - 1
            });
            used.push(k);
            tracks[k].times.push(sample.time);
            (tracks[k].top, tracks[k].last) = (top, sample.time);
        }
    }
    tracks.retain(|track| track.times.len() >= 2 && track.first > samples[0].time);
    tracks
}

struct Credit {
    kind: &'static str,
    name: String,
    first: f64,
    last: f64,
    seen: usize,
}

/// One event per name, since notices for different players overlap.
pub(crate) fn credits(samples: &[Sample]) -> Vec<Json> {
    let mut tracks: Vec<Credit> = vec![];
    let mut replay = -1.0;
    for sample in samples {
        let t = sample.time;
        if sample.text.iter().any(|line| line == "killed by") {
            replay = t + 2.0;
        }
        if t <= replay {
            continue; // The kill cam shows the other player's notices.
        }
        for line in &sample.text {
            let Some(found) = re!(full, r"you (eliminated|assisted) (\S.*)").find(line) else { continue };
            let kind = if group(&found, 1) == "eliminated" { "kill" } else { "assist" };
            let name = casefold(group(&found, 2));
            let same = |track: &Credit| track.kind == kind && t - track.last <= 2.0 && alike(&track.name, &name) >= 0.6;
            let k = tracks.iter().position(same).unwrap_or_else(|| {
                tracks.push(Credit { kind, name, first: t, last: f64::MIN, seen: 0 });
                tracks.len() - 1
            });
            tracks[k].seen += (tracks[k].last != t) as usize;
            tracks[k].last = t;
        }
    }
    // A notice already up in the first frame is from before the clip.
    tracks.retain(|track| track.seen >= 2 && track.first > samples[0].time);
    let killed_too = |assist: &Credit| {
        let mut kills = tracks.iter().filter(|track| track.kind == "kill");
        kills.any(|kill| (kill.first - assist.first).abs() <= 3.0 && alike(&kill.name, &assist.name) >= 0.6)
    };
    let counted = tracks.iter().filter(|track| track.kind == "kill" || !killed_too(track));
    counted.map(|track| event(track.kind, track.first, "personal award")).collect()
}

/// When each feed row landed. Its left edge depends on the names in it, so it tells rows apart.
fn onsets(samples: &[Sample], field: &str, least: usize) -> Vec<f64> {
    struct Track {
        first: f64,
        last: f64,
        left: i64,
        seen: usize,
    }
    let mut tracks: Vec<Track> = vec![];
    for sample in samples {
        let t = sample.time;
        let mut used = vec![];
        for left in sample.signals.get(field).map(integers).unwrap_or_default() {
            let same = |(k, track): (usize, &Track)| {
                (track.left - left).abs() <= 5 && t - track.last <= 2.0 && !used.contains(&k)
            };
            let k = tracks.iter().enumerate().position(same).unwrap_or_else(|| {
                tracks.push(Track { first: t, last: t, left, seen: 0 });
                tracks.len() - 1
            });
            used.push(k);
            tracks[k].seen += 1;
            tracks[k].last = t;
        }
    }
    let counted = tracks.iter().filter(|track| track.seen >= least && track.first > samples[0].time);
    counted.map(|track| track.first).collect()
}

pub(crate) fn rivals_kills(samples: &[Sample]) -> Vec<Json> {
    onsets(samples, "feed", 2).into_iter().map(|start| event("kill", start, "personal award")).collect()
}

/// Kills and deaths by feed row. A watched teammate gets the same red frame, so after the
/// player's death nothing counts until a new round begins.
pub(crate) fn counter_strike_events(samples: &[Sample]) -> Vec<Json> {
    let deaths = onsets(samples, "fallen", 3);
    let begins = re!(full_any_case, r"\W*(?:buy phase|round start|warmup.*|match start.*)\W*");
    let fresh = samples.iter().filter(|s| s.text.iter().any(|line| begins.matches(line)));
    let fresh: Vec<f64> = fresh.map(|sample| sample.time).collect();
    let playing = |t: &f64| {
        let last = deaths.iter().copied().filter(|death| death < t).reduce(f64::max);
        last.is_none_or(|last| t - last >= 60.0 || fresh.iter().any(|begin| last < *begin && begin <= t))
    };
    let died = deaths.iter().filter(|t| playing(t)).map(|t| event("death", *t, "local victim marker"));
    let killed = onsets(samples, "feed", 2).into_iter().filter(playing);
    let mut events: Vec<Json> = died.chain(killed.map(|t| event("kill", t, "personal award"))).collect();
    events.sort_by(|a, b| number(a.get("start")).total_cmp(&number(b.get("start"))));
    events
}

/// A killer or cause that repeats across frames and outweighs other readings.
pub(crate) fn cause(samples: &[Sample], start: f64, end: f64) -> String {
    let near = samples.iter().filter(|sample| start <= sample.time && sample.time <= end);
    let readings: Vec<Vec<&str>> = near.map(|sample| texts(&sample.signals, "cause")).collect();
    let votes: Counter<&str> = readings.iter().flatten().copied().collect();
    // One name is often read in several spellings. Count those together.
    let mut groups: Vec<Vec<&str>> = vec![];
    for (name, _) in votes.most_common() {
        match groups.iter_mut().find(|group| alike(&casefold(group[0]), &casefold(name)) >= 0.8) {
            Some(group) => group.push(name),
            None => groups.push(vec![name]),
        }
    }
    let weight = |group: &Vec<&str>| group.iter().map(|name| votes.get(name)).sum::<i64>();
    let Some(group) = first_max(groups, weight) else { return String::new() };
    let seen = readings.iter().filter(|names| names.iter().any(|name| group.contains(name))).count();
    if seen >= 2 && weight(&group) * 2 > votes.total() { group[0].into() } else { String::new() }
}
