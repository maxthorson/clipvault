//! `hud.py`, the part that looks at pictures. The rules are in `cv_rules::hud`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;

use cv_core::pytext::{self, Counter};
use cv_core::{Cancel, ClipEvidence, EngineError, Json, Object, Result, Sample};
use cv_rules::{games, hud, player_events as rules};
use regex::Regex;
use serde_json::json;

use crate::ocr::{self, Ocr, Reader};
use crate::pillow::{Filter, Img, blank, crop, expand, paste, point, resize, to_l};
use crate::pixels::Mask;
use crate::{minimap, player_events, screen};

/// The size every reader expects.
const FRAME: (usize, usize) = (1920, 1080);
/// A location label on the sheet of a batch: the picture and the space below it.
const LABEL: (usize, usize) = (675, 54);
const ROW: usize = 84;

/// A JPEG as RGB.
pub fn open(path: &Path) -> Result<Img> {
    let file = std::fs::read(path).map_err(|error| EngineError::file(&error, path))?;
    let broken = |error| EngineError::new("OSError", format!("a frame could not be read: {error}"));
    let options = zune_jpeg::zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGB);
    let file = zune_jpeg::zune_core::bytestream::ZCursor::new(file);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(file, options);
    let px = decoder.decode().map_err(|error| broken(error.to_string()))?;
    let info = decoder.info().ok_or_else(|| broken("it has no size".into()))?;
    Ok(Img { w: info.width.into(), h: info.height.into(), c: 3, px })
}

/// `_load`: a frame as 1920 by 1080 RGB.
pub fn load_frame(path: &Path) -> Result<Img> {
    let frame = open(path)?;
    if (frame.w, frame.h) == FRAME {
        return Ok(frame);
    }
    Ok(resize(&frame, FRAME.0, FRAME.1, Filter::Bicubic))
}

/// White lettering as black on white.
fn white(image: &Img, [x0, y0, x1, y1]: [i64; 4]) -> Img {
    bright(to_l(&crop(image, x0, y0, x1, y1)))
}

/// The bright parts of a gray picture as black on white.
pub fn bright(gray: Img) -> Img {
    point(gray, |p| if p > 193 { 0 } else { 255 })
}

fn larger(im: &Img, w: usize, h: usize) -> Img {
    resize(im, w, h, Filter::Bicubic)
}

/// `_observe`: what one frame shows. The picture is the 675 by 54 location label in Valorant.
/// `panel` is true for the frames whose side panels are read too.
pub fn observe(image: &Img, game: &str, ocr: &dyn Ocr, panel: bool) -> Result<(Vec<String>, Object, Option<Img>)> {
    let read = |[x0, y0, x1, y1]: [i64; 4], mode| ocr.read(&crop(image, x0, y0, x1, y1), mode);
    let context = screen::observe(image, game, ocr)?;
    if games::family(game) == "racing" {
        return Ok((racing(&read)?, context, None));
    }
    let mut lines = ocr.read(&white(image, [740, 73, 1180, 272]), 6)?;
    lines.extend(ocr.read(&white(image, [695, 90, 1180, 218]), 7)?);
    if game == "valorant" {
        lines.extend(ocr.read(&white(image, [770, 730, 1150, 780]), 7)?);
        let location = larger(&white(image, [65, 15, 290, 33]), LABEL.0, LABEL.1);
        lines.extend(ocr.read(&larger(&white(image, [736, 128, 1184, 190]), 896, 124), 7)?);
        lines.extend(valorant_banner(image, ocr)?);
        if panel {
            lines.extend(read([0, 0, 1100, 225], 6)?);
        }
        let mut signals = player_events::valorant(image);
        signals.extend(context);
        return Ok((lines, signals, Some(location)));
    }
    let mut signals = context;
    let mut set = |key: &str, value: Json| signals.insert(key.to_string(), value);
    let mut killer = None;
    match game {
        "fortnite" => {
            lines.extend(player_events::fortnite(image, ocr)?);
            lines.extend(ocr.read(&white(image, [1510, 5, 1915, 360]), 11)?);
            lines.extend(read([445, 0, 1475, 80], 6)?);
            killer = player_events::fortnite_killer(image, ocr)?;
            set("health", player_events::fortnite_health(image).into());
            set("feed", json!(player_events::fortnite_feed(image)));
        }
        "overwatch" | "overwatch 2" => {
            lines.extend(player_events::overwatch(image, ocr)?);
            lines.extend(read([370, 0, 1550, 230], 11)?);
            killer = player_events::overwatch_killer(image, ocr)?;
        }
        "marvel rivals" => {
            lines.extend(read([0, 0, 850, 230], 6)?);
            lines.extend(read([20, 15, 560, 135], 7)?);
            killer = player_events::rivals_killer(image, ocr)?;
            set("feed", json!(player_events::rivals_feed(image)));
            let result = player_events::rivals_result(image, ocr)?;
            if !result.is_empty() {
                set("banner", json!(result));
            }
        }
        _ if games::key(game).starts_with("counter strike") => {
            let [kills, deaths] = player_events::counter_strike(image);
            set("feed", json!(kills));
            set("fallen", json!(deaths));
        }
        _ => {}
    }
    if let Some(names) = killer {
        // Fixed player panels. The name is optional, the death is not.
        lines.push("killed by".into());
        set("cause", names.into());
    }
    if game == "minecraft" {
        lines.extend(read([0, 0, 980, 570], 6)?);
        let page = ocr.read(&larger(&crop(image, 460, 120, 1460, 440), 2000, 640), 6)?;
        if let Some(reason) = rules::minecraft_death(&page) {
            lines.push("you died".into());
            set("cause", if reason.is_empty() { json!([]) } else { json!([reason]) });
        }
        lines.extend(ocr.read(&larger(&crop(image, 1540, 0, 1920, 130), 1140, 390), 6)?);
    }
    // Include lower-center elimination notices, medals and off-center banners.
    lines.extend(read([325, 190, 1595, 934], 11)?);
    if game == "marvel rivals" {
        lines.push(read([470, 410, 1450, 666], 6)?.join(" "));
    }
    Ok((lines, signals, None))
}

fn racing(read: &dyn Fn([i64; 4], u8) -> Result<Vec<String>>) -> Result<Vec<String>> {
    static TARGET: LazyLock<Regex> = LazyLock::new(|| {
        let space = pytext::SPACE;
        Regex::new(&format!(r"(?i)target{space}*:?{space}*(\d{{1,2}}):([0-5]\d)\.(\d{{3}})")).unwrap()
    });
    let mut lines = read([650, 20, 1270, 230], 6)?;
    let clock = read([0, 0, 535, 230], 6)?.join(" ");
    let lower = clock.to_lowercase();
    if lower.contains("time remaining") && lower.contains("target") {
        lines.push("timed challenge".into());
        if let Some(found) = TARGET.captures(&clock) {
            let minutes = pytext::int(&found[1]).unwrap_or(0);
            let part = if pytext::int(&found[3]) == Some(0) { String::new() } else { format!(".{}", &found[3]) };
            lines.push(format!("target {minutes}:{}{part}", &found[2]));
        }
    }
    let result = read([400, 270, 1520, 720], 6)?;
    let finished = result.iter().any(|line| line.to_lowercase().contains("finished"));
    lines.extend(result);
    if finished {
        lines.extend(read([570, 315, 1350, 390], 6)?);
    }
    Ok(lines)
}

/// The capitals of a page if they spell one of these words.
fn only(page: Vec<String>, wanted: [&str; 2]) -> Option<String> {
    let word: String = page.join(" ").chars().filter(char::is_ascii_uppercase).collect();
    wanted.contains(&word.as_str()).then_some(word)
}

/// The large round banner, and the match result over the middle of the game.
///
/// Pixels rule out most frames, so OCR starts only for large lettering.
fn valorant_banner(image: &Img, ocr: &dyn Ocr) -> Result<Vec<String>> {
    let mut lines = vec![];
    let area = white(image, [845, 155, 1075, 238]);
    let ink = Mask { w: area.w, h: area.h, on: area.px.iter().map(|p| *p == 0).collect() };
    let filled = ink.share(0, 0, ink.w, ink.h);
    if 0.12 < filled && filled < 0.6 {
        // Taller than the shared crops, which cut its letters in half. Read its
        // main line alone, without the subtitle.
        lines.extend(ocr.read(&larger(&white(image, [800, 150, 1120, 260]), 640, 220), 7)?);
        // Page mode 7 drops the three wide letters of WON. A short word leaves
        // both ends of the area empty.
        let ends = ink.share(0, 0, 28, ink.h).max(ink.share(ink.w - 28, 0, ink.w, ink.h));
        if 0.27 < filled && filled < 0.42 && ends < 0.12 {
            let page = expand(&larger(&area, 460, 166), 24);
            lines.extend(only(ocr.read(&page, 8)?, ["WON", "LOST"]));
        }
    }
    let ink = Mask::new(&crop(image, 560, 440, 1360, 640), |[r, g, b]| r.min(g).min(b) > 170);
    let filled = ink.share(0, 40, 800, 160);
    if 0.15 < filled && filled < 0.4 && ink.share(0, 0, 800, 25).max(ink.share(0, 175, 800, 200)) < 0.05 {
        let page = player_events::ink(&crop(image, 560, 480, 1360, 600), 170, Some((400, 60)));
        lines.extend(only(ocr.read(&expand(&page, 24), 7)?, ["VICTORY", "DEFEAT"]));
    }
    Ok(lines)
}

/// Runs a job for each number, up to `ocr::FRAMES` at a time. The answers keep their order,
/// and of several errors the first counts.
fn each<T: Send>(numbers: &[usize], reader: &Reader, job: impl Fn(usize) -> Result<T> + Sync) -> Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    let answers: Vec<Mutex<Option<Result<T>>>> = numbers.iter().map(|_| Mutex::new(None)).collect();
    thread::scope(|scope| {
        for _ in 0..numbers.len().min(ocr::FRAMES) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(number) = numbers.get(at) else { break };
                    let answer = reader.run(|| job(*number));
                    *answers[at].lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
                }
            });
        }
    });
    let answer = |slot: Mutex<Option<Result<T>>>| slot.into_inner().unwrap_or_else(PoisonError::into_inner);
    answers.into_iter().map(|slot| answer(slot).expect("every job ends")).collect()
}

/// Reads all frames, which are half a second apart. The counter holds the location
/// labels in the order they were first seen.
pub fn collect(frames: &[PathBuf], game: &str, cancel: &dyn Cancel) -> Result<(Vec<Sample>, Counter<String>)> {
    collect_with(&Reader::new(frames.first().and_then(|frame| frame.parent())), frames, game, cancel)
}

/// `collect` with a reader of the caller's choice.
pub fn collect_with(
    reader: &Reader,
    frames: &[PathBuf],
    game: &str,
    cancel: &dyn Cancel,
) -> Result<(Vec<Sample>, Counter<String>)> {
    let game = pytext::casefold(game);
    let valorant = game == "valorant";
    let mut samples: Vec<Sample> = vec![];
    let mut callouts = Counter::new();
    for (batch, files) in frames.chunks(ocr::FRAMES).enumerate() {
        cancel.check()?;
        let offset = batch * ocr::FRAMES;
        let numbers: Vec<usize> = (offset..offset + files.len()).collect();
        let found = each(&numbers, reader, |i| observe(&load_frame(&frames[i])?, &game, reader, i % 6 == 3))?;
        let mut locations = blank(LABEL.0, if valorant { ROW * files.len() } else { 0 });
        for (j, (text, signals, location)) in found.into_iter().enumerate() {
            if let Some(location) = location {
                paste(&mut locations, &location, 0, j * ROW);
            }
            samples.push(Sample { time: (offset + j) as f64 * 0.5, text, signals });
        }
        if valorant {
            for (row, label) in reader.rows(&locations, ROW)?.into_iter().enumerate() {
                let term = hud::normalize(&label);
                if !term.is_empty() {
                    samples[offset + row].signals.insert("callout".into(), term.as_str().into());
                    callouts.add(term, 1);
                }
            }
        }
    }
    if valorant {
        for i in (6.min(samples.len() / 2)..samples.len()).step_by(20) {
            cancel.check()?;
            samples[i].signals.insert("minimap".into(), minimap::match_map(&load_frame(&frames[i])?).into());
        }
        cancel.check()?;
        attribute(frames, &mut samples, reader)?;
    }
    Ok((samples, callouts))
}

/// Read names only around awards and deaths, where they settle ownership.
fn attribute(frames: &[PathBuf], samples: &mut [Sample], reader: &Reader) -> Result<()> {
    let banners: BTreeSet<usize> =
        (0..samples.len()).filter(|i| samples[*i].text.iter().any(|line| !hud::award(line).is_empty())).collect();
    let near: BTreeSet<usize> = banners.iter().flat_map(|i| i.saturating_sub(2)..i + 4).collect();
    let events = rules::transitions(samples);
    let deaths = events.iter().filter(|event| event["type"] == "death");
    let deaths = deaths.map(|event| (event["start"].as_f64().unwrap_or(0.0) * 2.0) as usize);
    let reports: BTreeSet<usize> = deaths.flat_map(|i| i + 1..i + 9).collect();
    // A kill without a medal needs proof that no teammate is being watched.
    let watched: BTreeSet<usize> = rules::unproven(samples).into_iter().flat_map(|i| [i + 1, i + 3]).collect();

    let numbers: BTreeSet<usize> = near.iter().chain(&reports).chain(&watched).copied().collect();
    let numbers: Vec<usize> = numbers.into_iter().filter(|i| *i < samples.len()).collect();
    let found = each(&numbers, reader, |i| {
        let image = load_frame(&frames[i])?;
        let mut names = Object::new();
        let mut watching = String::new();
        if near.contains(&i) {
            let owners = if banners.contains(&i) { player_events::valorant_owner(&image, reader)? } else { vec![] };
            let rows = player_events::valorant_feed(&image, reader)?;
            watching = player_events::valorant_spectated(&image, reader)?;
            names.insert("award".into(), json!({"names": owners, "rows": rows, "watching": watching}));
        }
        if watched.contains(&i) {
            if watching.is_empty() {
                watching = player_events::valorant_spectated(&image, reader)?;
            }
            names.insert("watching".into(), watching.into());
        }
        if reports.contains(&i) {
            let agent = player_events::valorant_killer(&image, reader)?;
            if !agent.is_empty() {
                names.insert("cause".into(), json!([agent]));
            }
        }
        Ok(names)
    })?;
    for (i, names) in numbers.into_iter().zip(found) {
        samples[i].signals.extend(names);
    }
    Ok(())
}

/// `hud.scan`: collect, interpret, and keep the lines that were read as `raw`.
/// Python's default interval is 3.
pub fn scan(
    frames: &[PathBuf],
    game: &str,
    cancel: &dyn Cancel,
    segments: &[ClipEvidence],
    interval: f64,
) -> Result<Object> {
    let (samples, callouts) = collect(frames, game, cancel)?;
    let mut facts = hud::analyze(&samples, game, Some(&callouts), segments, interval);
    facts.insert("raw".into(), hud::pack(&samples));
    Ok(facts)
}
