//! Asks Rust. See `parity::check`.

use std::path::PathBuf;
use std::sync::Mutex;

use cv_core::pytext::Counter;
use cv_core::{ClipEvidence, NeverCancel, Object, ProviderIdentity, Result, Sample, VisionProvider};
use cv_rules::game_names::{self, Support};
use cv_rules::{details, games, hud, notices, organize, places, player_events, screen, synthesis, taxonomy, titles};
use serde_json::{Value, json};

#[test]
fn matches_python() {
    parity::check("cv-rules", answer);
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// Python also takes None where Rust takes an empty text or list.
fn text_or_none(value: &Value) -> &str {
    if value.is_null() { "" } else { text(value) }
}

fn list_or_none(value: &Value) -> &[Value] {
    if value.is_null() { &[] } else { list(value) }
}

fn object(value: &Value) -> &Object {
    value.as_object().unwrap()
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

fn strings(value: &Value) -> Vec<String> {
    list(value).iter().map(|v| text(v).into()).collect()
}

fn segments(value: &Value) -> Vec<ClipEvidence> {
    list(value).iter().map(|v| ClipEvidence::from_object(object(v))).collect()
}

fn samples(value: &Value) -> Vec<Sample> {
    let sample = |row: &Value| {
        let signals = object(row).iter().filter(|(key, _)| !matches!(key.as_str(), "time" | "text"));
        Sample {
            time: row["time"].as_f64().unwrap(),
            text: row.get("text").map(strings).unwrap_or_default(),
            signals: signals.map(|(key, value)| (key.clone(), value.clone())).collect(),
        }
    };
    list(value).iter().map(sample).collect()
}

fn counts(value: &Value) -> Option<Counter<String>> {
    let mut counter = Counter::new();
    for (name, n) in value.as_object()? {
        counter.add(name.clone(), n.as_i64().unwrap().try_into().unwrap());
    }
    Some(counter)
}

/// Gives prepared answers and notes which frames were shown.
struct Reader {
    answers: Mutex<Vec<String>>,
    asked: Mutex<Vec<Value>>,
}

impl VisionProvider for Reader {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity::default()
    }

    fn analyze(&self, images: &[PathBuf], _prompt: &str) -> Result<ClipEvidence> {
        self.asked.lock().unwrap().push(numbers(images));
        let mut answers = self.answers.lock().unwrap();
        let game = if answers.is_empty() { "Unknown".into() } else { answers.remove(0) };
        Ok(ClipEvidence { game, ..ClipEvidence::default() })
    }
}

/// Python's frames are numbers. Larger versions of them have a letter before it.
fn numbers(frames: &[PathBuf]) -> Value {
    let number = |path: &PathBuf| {
        let name = path.to_str().unwrap();
        name.parse::<usize>().map_or_else(|_| name.into(), Value::from)
    };
    frames.iter().map(number).collect()
}

struct Frames<'a> {
    count: usize,
    pages: &'a Value,
    asked: Mutex<Vec<Value>>,
}

impl games::Pictures for Frames<'_> {
    /// Python takes frames that it can't open, but no more than this many.
    fn distinct(&self) -> Result<Vec<PathBuf>> {
        let count = self.count.min(60);
        Ok((0..count).map(|i| (i * self.count / count).to_string().into()).collect())
    }

    fn stills(&self, frames: &[PathBuf]) -> Result<Vec<PathBuf>> {
        let asked = std::iter::once("stills".into()).chain(list(&numbers(frames)).clone()).collect();
        self.asked.lock().unwrap().push(asked);
        Ok(if self.pages.is_null() { vec![] } else { lettered("s", frames) })
    }

    fn pages(&self, stills: &[PathBuf]) -> Result<Vec<Vec<String>>> {
        Ok(list_or_none(self.pages).iter().take(stills.len()).map(strings).collect())
    }

    fn closer(&self, stills: &[PathBuf]) -> Result<Vec<PathBuf>> {
        Ok(lettered("c", stills))
    }
}

fn lettered(letter: &str, frames: &[PathBuf]) -> Vec<PathBuf> {
    frames.iter().map(|path| format!("{letter}{}", path.display()).into()).collect()
}

fn identify(row: &Value) -> Value {
    let vision = Reader { answers: Mutex::new(strings(&row["answers"])), asked: Mutex::default() };
    let count = row["frames"].as_u64().unwrap() as usize;
    let pictures = Frames { count, pages: &row["pages"], asked: Mutex::default() };
    let clip = games::Clip {
        filename: text(&row["filename"]),
        recording: object(&row["recording"]),
        folders: text_or_none(&row["folders"]),
        pictures: &pictures,
    };
    let found = games::identify(&clip, &vision, &NeverCancel).unwrap();
    json!([found, vision.asked.into_inner().unwrap(), pictures.asked.into_inner().unwrap()])
}

fn finish(row: &Value, facts: &Object) -> Object {
    let parts = segments(&row["segments"]);
    let (filename, game) = (text(&row["filename"]), text(&row["game"]));
    let duration = row["duration"].as_f64().unwrap();
    let mut facts = hud::corroborate(facts, &parts, row["interval"].as_f64().unwrap());
    facts = hud::recorded(&facts, object(&row["recording"]));
    facts.insert("game_source".into(), "recorder".into());
    let merged = synthesis::merge_clip_evidence(&parts);
    let tags = taxonomy::classify(&merged);
    let governed = strings(&tags["tags"]);
    let transcript = text(&row["transcript"]);
    let metadata =
        synthesis::synthesize(filename, &merged, transcript, duration, "thumb.jpg", Some(governed.as_slice()));
    let metadata = hud::describe(&metadata, game, object(&row["recording"]), &facts, duration);
    let rules = organize::rules(game, list(&metadata["highlights"]["events"]));
    let mut stored = metadata.clone();
    stored.insert("filename".into(), filename.into());
    let sections = details::sections(&stored);
    let all = json!({"hud": facts, "tags": tags, "metadata": metadata, "rules": rules, "sections": sections});
    object(&all).clone()
}

fn clip(row: &Value) -> Value {
    let (game, parts, interval) = (text(&row["game"]), segments(&row["segments"]), row["interval"].as_f64().unwrap());
    let samples = samples(&row["samples"]);
    let raw = hud::pack(&samples);
    let mut facts = hud::analyze(&samples, game, counts(&row["callouts"]).as_ref(), &parts, interval);
    let again = hud::analyze(&hud::unpack(object(&raw), 0.5), game, None, &parts, interval);
    facts.insert("raw".into(), raw);
    let mut all = object(&json!({"again": again})).clone();
    all.extend(finish(row, &facts));
    all.into()
}

fn answer(kind: &str, input: &Value) -> Value {
    let at = |i: usize| text(&input[i]);
    match kind {
        "clip" => clip(input),
        "stored" => finish(input, object(&input["hud"])).into(),
        "analyze" => hud::analyze(
            &samples(&input["samples"]),
            text(&input["game"]),
            counts(&input["callouts"]).as_ref(),
            &segments(&input["segments"]),
            input["interval"].as_f64().unwrap(),
        )
        .into(),
        "corroborate" => {
            hud::corroborate(object(&input["hud"]), &segments(&input["segments"]), input["interval"].as_f64().unwrap())
                .into()
        }
        "describe" => hud::describe(
            object(&input["metadata"]),
            text(&input["game"]),
            object(&input["recording"]),
            object(&input["hud"]),
            input["duration"].as_f64().unwrap(),
        )
        .into(),
        "identify" => identify(input),
        "recorded" => hud::recorded(object(&input[0]), object(&input[1])).into(),
        "notice" => json!([notices::victim(at(0), at(1)), notices::meaning(at(0), at(1), input[2] == true)]),
        "pack" => hud::pack(&samples(input)),
        "unpack" => {
            let row = |s: Sample| json!({"time": s.time, "text": s.text, "signals": s.signals});
            hud::unpack(object(input), 0.5).into_iter().map(row).collect()
        }
        "normalize" => hud::normalize(text(input)).into(),
        "classify" => hud::classify(text(input)).into(),
        "award" => hud::award(text(input)).into(),
        "title" => titles::clip_title(at(0), at(1), at(2), list(&input[3]), object(&input[4])).into(),
        "level" => titles::level(object(input)).into(),
        "rules" => json!(organize::rules(at(0), list_or_none(&input[1]))),
        "icon" => organize::game_icon(text(input)).into(),
        "won" => organize::match_won(object(&input[0]), at(1)).into(),
        "definition" => taxonomy::definition(),
        // The game has no say in the tags.
        "tags" => taxonomy::classify(&ClipEvidence::from_object(object(&input[0]))).into(),
        "sections" => details::sections(object(input)).into(),
        "game name" => synthesis::game_from_filename(text(input)).into(),
        "synthesize" => {
            let evidence = ClipEvidence::from_object(object(&input[1]));
            let tags = input[5].as_array().map(|_| strings(&input[5]));
            let duration = input[3].as_f64().unwrap();
            synthesis::synthesize(at(0), &evidence, at(2), duration, at(4), tags.as_deref()).into()
        }
        "merge" => synthesis::merge_clip_evidence(&segments(input)).to_object().into(),
        "game" => {
            let name = text(input);
            json!([
                games::key(name),
                games::canonical(name),
                games::family(name),
                games::instruction(name),
                places::game_key(name)
            ])
        }
        "same" => games::same(at(0), at(1)).into(),
        "answer" => games::answer(text_or_none(input)).into(),
        "known titles" => games::known_titles().into(),
        "from segments" => {
            let part = |game: String| ClipEvidence { game, ..ClipEvidence::default() };
            let parts: Vec<ClipEvidence> = strings(&input[1]).into_iter().map(part).collect();
            games::from_segments(object(&input[0]).clone(), &parts).into()
        }
        "agree" => {
            let found = game_names::agree(&strings(input));
            json!([found.title, found.count, found.others, found.one])
        }
        "name" => {
            let name = text(input);
            json!([
                game_names::words(name),
                game_names::series(name),
                game_names::distinct(name),
                game_names::without_edition(name),
                game_names::single(name, games::known_titles())
            ])
        }
        "alike" => game_names::alike(text_or_none(&input[0]), text_or_none(&input[1])).into(),
        "on screen" => {
            let pages: Vec<Vec<String>> = list(input).iter().map(strings).collect();
            let desktops: Vec<bool> = pages.iter().map(|page| game_names::desktop(page)).collect();
            json!([game_names::on_screen(&pages, games::known_titles()), desktops])
        }
        "supports" => match game_names::supports(&strings(&input[0]), at(1)) {
            Support::Yes => true.into(),
            Support::No => false.into(),
            Support::Other => Value::Null,
        },
        "mentioned" => game_names::mentioned(at(0), at(1), games::known_titles()).into(),
        "written" => {
            let (name, source) = games::written(at(0), object(&input[1]));
            json!([name, source, games::label_key(at(0), object(&input[1]))])
        }
        "place" => places::key(text(input)).into(),
        "maps" => places::maps().iter().map(|(k, v)| (k.clone(), json!(v))).collect::<Object>().into(),
        "titled" => places::titled(at(0), at(1), &segments(&input[2])).into(),
        "killer" => places::killer(at(0), text_or_none(&input[1])).into(),
        "labels" => places::labels(object(input)).into(),
        "infer" => json!(places::infer(&counts(input).unwrap())),
        "read" => places::read(at(0), &samples(&input[1]), &counts(&input[2]).unwrap()).into(),
        "place facts" => places::describe(at(0), at(1), object(&input[2])).into(),
        "screen" => screen::interpret(at(0), &samples(&input[1])).into(),
        "closest" => {
            let names = strings(&input[1]);
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            player_events::closest(at(0), &names, input[2].as_f64().unwrap()).into()
        }
        "named" => player_events::named(at(0), at(1)).into(),
        "clean name" => player_events::clean_name(text(input)).into(),
        "minecraft" => player_events::minecraft_death(&strings(input)).into(),
        "unproven" => json!(player_events::unproven(&samples(input))),
        "transitions" => player_events::transitions(&samples(input)).into(),
        _ => panic!("no answer for {kind}"),
    }
}
