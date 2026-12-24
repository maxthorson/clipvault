//! `screen.py`, the part that looks at pictures. `interpret` is in `cv_rules::screen`.
//!
//! Each game prints its context in known spots, so small targeted crops are both faster and
//! more precise than reading the whole frame.

use std::sync::LazyLock;

use cv_core::pytext::{NOT_WORD, WORD, casefold, round_int, strip};
use cv_core::{Json, Object, Result};
use regex::Regex;
use serde_json::json;

use crate::npz;
use crate::ocr::Ocr;
use crate::pillow::{Filter, Img, affine_bicubic, blank, crop, paste, point, resize, to_l};
use crate::pixelfont::{self, Size};
use crate::pixels::{Marks, Mask, argmax, colors, compare, deviation, highest, lowest, median};

type Rect = [i64; 4];
/// Lines and other signals.
type Found = (Vec<String>, Object);

fn cut(image: &Img, [x0, y0, x1, y1]: Rect) -> Img {
    crop(image, x0, y0, x1, y1)
}

/// Dark text on white. A level keeps only bright lettering, and 0 keeps all of it.
fn dark_on_white(gray: Img, level: u8) -> Img {
    point(gray, |p| {
        if level == 0 {
            255 - p
        } else if p > level {
            0
        } else {
            255
        }
    })
}

fn ink_at(image: &Img, rect: Rect, level: u8, scale: f64, filter: Filter) -> Img {
    let page = dark_on_white(to_l(&cut(image, rect)), level);
    let size = |v: usize| round_int(v as f64 * scale) as usize;
    resize(&page, size(page.w), size(page.h), filter)
}

/// `_ink` at double size.
fn ink(image: &Img, rect: Rect, level: u8) -> Img {
    ink_at(image, rect, level, 2.0, Filter::Bicubic)
}

fn larger(im: &Img, times: usize) -> Img {
    resize(im, im.w * times, im.h * times, Filter::Bicubic)
}

/// Lettering of any color on a flat panel, as dark text on white.
fn contrast(image: &Img, rect: Rect) -> Img {
    let a = cut(image, rect);
    let middle: [f64; 3] = std::array::from_fn(|c| median(colors(&a).map(|p| p[c]).collect()));
    let page = colors(&a).map(|p| {
        let gap = (0..3).map(|c| (f64::from(p[c]) - middle[c]).abs()).fold(0.0, f64::max);
        (255.0 - (gap * 1.6).clamp(0.0, 255.0)) as u8
    });
    larger(&Img { w: a.w, h: a.h, c: 1, px: page.collect() }, 2)
}

fn side_by_side(panels: &[Img]) -> Img {
    const GAP: usize = 60;
    let height = panels.iter().map(|p| p.h).max().unwrap_or(0) + 40;
    let mut sheet = blank(panels.iter().map(|p| p.w + GAP).sum::<usize>() + GAP, height);
    let mut x = GAP;
    for panel in panels {
        paste(&mut sheet, panel, x, 20);
        x += panel.w + GAP;
    }
    sheet
}

// Shapes of the Overwatch HUD, drawn here instead of copied from it.

/// The mark on a captured Hybrid point: a line 13 wide through (40, 66), (56, 82) and (90, 46).
/// First and last column of its strokes in each row from 42 on, as Pillow draws them.
const CHECK: [&[(usize, usize)]; 45] = [
    &[(86, 86)],
    &[(85, 87)],
    &[(84, 88)],
    &[(83, 89)],
    &[(82, 90)],
    &[(81, 91)],
    &[(80, 92)],
    &[(79, 93)],
    &[(78, 94)],
    &[(78, 93)],
    &[(77, 92)],
    &[(76, 91)],
    &[(75, 90)],
    &[(74, 89)],
    &[(73, 88)],
    &[(72, 87)],
    &[(71, 86)],
    &[(70, 85)],
    &[(69, 85)],
    &[(68, 84)],
    &[(44, 44), (67, 83)],
    &[(43, 45), (66, 82)],
    &[(42, 46), (65, 81)],
    &[(41, 47), (64, 80)],
    &[(40, 48), (63, 79)],
    &[(39, 49), (62, 78)],
    &[(38, 50), (61, 77)],
    &[(37, 51), (61, 76)],
    &[(36, 52), (60, 75)],
    &[(37, 53), (59, 74)],
    &[(38, 54), (58, 73)],
    &[(39, 55), (57, 72)],
    &[(40, 71)],
    &[(41, 70)],
    &[(42, 69)],
    &[(43, 68)],
    &[(44, 68)],
    &[(45, 67)],
    &[(46, 66)],
    &[(47, 65)],
    &[(48, 64)],
    &[(49, 55), (57, 63)],
    &[(50, 54), (58, 62)],
    &[(51, 53), (59, 61)],
    &[(52, 52), (60, 60)],
];

/// Round counters are circles around (80, 80) with a rim 11 wide. Half their width in
/// each row away from the center, for the circle and for the hole, as Pillow draws them.
const OUTER: [usize; 67] = [
    66, 66, 66, 66, 66, 66, 66, 66, 66, 65, 65, 65, 65, 65, 64, 64, 64, 64, 63, 63, 63, 63, 62, 62, 61, 61, 61, 60, 60,
    59, 59, 58, 58, 57, 57, 56, 55, 55, 54, 53, 52, 52, 51, 50, 49, 48, 47, 46, 45, 44, 43, 42, 41, 39, 38, 37, 35, 34,
    32, 30, 28, 26, 23, 21, 17, 13, 8,
];
const INNER: [usize; 56] = [
    55, 55, 55, 55, 55, 55, 55, 55, 54, 54, 54, 54, 54, 53, 53, 53, 53, 52, 52, 52, 51, 51, 50, 50, 50, 49, 49, 48, 47,
    47, 46, 46, 45, 44, 43, 43, 42, 41, 40, 39, 38, 37, 36, 35, 33, 32, 31, 29, 27, 26, 24, 21, 19, 16, 12, 7,
];

/// Shrinks a drawing to the size it has on screen.
fn mark(size: usize, inked: impl Fn(usize, usize) -> bool) -> Vec<f32> {
    let px = (0..size * size).map(|i| if inked(i % size, i / size) { 255 } else { 0 }).collect();
    let drawn = resize(&Img { w: size, h: size, c: 1, px }, size / 4, size / 4, Filter::Bicubic);
    drawn.px.into_iter().map(f32::from).collect()
}

pub static CHECK_MARK: LazyLock<Marks> = LazyLock::new(|| {
    let inked = |x: usize, y: usize| {
        let row = y.checked_sub(42).and_then(|row| CHECK.get(row));
        row.is_some_and(|strokes| strokes.iter().any(|(from, to)| (*from..=*to).contains(&x)))
    };
    Marks::normalized(32, 32, [mark(128, inked)])
});

/// An open and a filled round counter.
pub static COUNTERS: LazyLock<Marks> = LazyLock::new(|| {
    let inside = |half: &[usize], x: usize, y: usize| half.get(y.abs_diff(80)).is_some_and(|w| x.abs_diff(80) <= *w);
    let open = mark(160, |x, y| inside(&OUTER, x, y) && !inside(&INNER, x, y));
    Marks::normalized(40, 40, [open, mark(160, |x, y| inside(&OUTER, x, y))])
});

/// Best normalized correlation of any mark at any position in the panel.
fn likeness(panel: &Img, marks: &Marks, floor: f32) -> f32 {
    let score = |product: f32, length: f32| if length > floor { product / length.max(1.0) } else { 0.0 };
    compare(panel, marks, score).v.into_iter().fold(0.0, f32::max)
}

fn one_channel(image: &Img, rect: Rect, value: fn([i32; 3]) -> i32) -> Img {
    let a = cut(image, rect);
    Img { w: a.w, h: a.h, c: 1, px: colors(&a).map(|p| value(p) as u8).collect() }
}

fn has_check(image: &Img) -> f32 {
    likeness(&one_channel(image, [696, 92, 740, 136], lowest), &CHECK_MARK, 400.0)
}

fn counters(image: &Img, center: i64) -> f32 {
    likeness(&one_channel(image, [center - 24, 59, center + 24, 107], highest), &COUNTERS, 150.0)
}

/// Straighten italic titles, which Tesseract otherwise misreads.
fn upright(image: &Img, rect: Rect) -> Img {
    const SLANT: f64 = 0.2;
    let gray = to_l(&cut(image, rect));
    let straight = affine_bicubic(&gray, [1.0, -SLANT, SLANT * gray.h as f64 / 2.0, 0.0, 1.0, 0.0], 0);
    larger(&dark_on_white(straight, 0), 2)
}

/// Whether a line holds a letter, a digit or an underscore.
fn has_word(line: &str) -> bool {
    static ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(WORD).unwrap());
    ANY.is_match(line)
}

fn tag(name: &str, lines: Vec<String>) -> impl Iterator<Item = String> {
    lines.into_iter().filter(|line| has_word(line)).map(move |line| format!("{name}: {}", strip(&line)))
}

fn signal(key: &str, value: impl Into<Json>) -> (String, Json) {
    (key.to_string(), value.into())
}

fn overwatch(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    static SHARES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"^{NOT_WORD}*\d{{1,3}} ?%{NOT_WORD}+\d{{1,3}} ?%{NOT_WORD}*$")).unwrap());
    let mut lines = ocr.read(&ink(image, [822, 28, 1100, 68], 0), 7)?;
    let share = [[838, 64, 905, 104], [1024, 64, 1092, 104]].map(|rect| contrast(image, rect));
    let share = ocr.read(&side_by_side(&share), 7)?;
    let mut signals = Object::from_iter([signal("point_taken", f64::from(has_check(image)))]);
    if share.iter().any(|line| SHARES.is_match(line)) {
        // Control needs two rounds and Flashpoint three, so the row of round
        // counters tells the two apart.
        let lit = |left: i64, right: i64| counters(image, left).max(counters(image, right)) > 0.7;
        let count = if lit(704, 1215) {
            3
        } else if lit(748, 1171) {
            2
        } else {
            1
        };
        signals.extend([signal("shares", count)]);
    }
    let bar = cut(image, [420, 20, 1380, 70]);
    let flat = (0..3).all(|c| deviation(colors(&bar).map(|p| p[c])) < 4.0);
    if flat && median(bar.px.iter().map(|p| i64::from(*p)).collect()) < 60.0 {
        // The scoreboard names mode and map.
        lines.extend(tag("header", ocr.read(&ink(image, [1400, 22, 1782, 66], 120), 7)?));
    }
    lines.extend(tag("title", ocr.read(&upright(image, [1560, 44, 1890, 82]), 7)?));
    lines.extend(tag("mode", ocr.read(&ink(image, [1640, 82, 1880, 112], 0), 7)?));
    Ok((lines, signals))
}

fn rivals(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    let mut lines = ocr.read(&ink(image, [22, 32, 640, 95], 190), 6)?;
    lines.extend(tag("result", ocr.read(&ink(image, [1560, 18, 1900, 92], 0), 6)?));
    lines.extend(tag("button", ocr.read(&ink(image, [1440, 770, 1900, 925], 0), 6)?));
    Ok((lines, Object::new()))
}

fn fortnite(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    static CAPITALS: LazyLock<Regex> = LazyLock::new(|| Regex::new("[A-Z]{4}").unwrap());
    let mut lines: Vec<String> = tag("pill", ocr.read(&ink(image, [640, 0, 1290, 62], 150), 6)?).collect();
    lines.extend(tag("ready", ocr.read(&ink(image, [700, 62, 1230, 215], 0), 6)?));
    let round = [[1590, 8, 1800, 42], [1590, 345, 1900, 395]].map(|rect| ink(image, rect, 200));
    lines.extend(tag("round", ocr.read(&side_by_side(&round), 11)?));
    let mut place = ocr.read(&ink(image, [1100, 225, 1625, 285], 200), 6)?;
    if place.iter().any(|line| CAPITALS.is_match(line)) {
        // Its slanted heading.
        let heading = ocr.read(&upright(image, [1440, 224, 1628, 252]), 7)?;
        place.splice(0..0, heading);
    }
    lines.extend(tag("place", place));
    Ok((lines, Object::new()))
}

fn minecraft(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]{1,6}$").unwrap());
    let mut signals = Object::new();
    // Bedrock draws coordinates at the left. The Java minimap centers them below itself.
    let mut spot = pixelfont::position(&pixelfont::read(image, [168, 205, 440, 255], Size::Large));
    if spot.is_empty() {
        spot = pixelfont::position(&pixelfont::read(image, [1640, 284, 1912, 326], Size::Small));
    }
    if !spot.is_empty() {
        signals.extend([signal("position", spot)]);
    }
    let day = pixelfont::read(image, [250, 252, 440, 300], Size::Large);
    if NUMBER.is_match(&day) {
        signals.extend([signal("day", day)]);
    }
    let mut lines: Vec<String> = tag("hud", ocr.read(&ink(image, [0, 100, 560, 290], 175), 6)?).collect();
    let toast = cut(image, [1660, 9, 1880, 15]);
    let middle = median(toast.px.iter().map(|p| i64::from(*p)).collect());
    // The flat panel of an advancement.
    if deviation(toast.px.iter().map(|p| i32::from(*p))) < 6.0 && 24.0 < middle && middle < 44.0 {
        // Tesseract swaps letters of the bitmap font, so two sizes must agree.
        let read = |scale, filter| ocr.read(&ink_at(image, [1620, 10, 1912, 70], 0, scale, filter), 6);
        let (first, second) = (read(1.33, Filter::Bilinear)?, read(2.0, Filter::Bicubic)?);
        if first == second {
            lines.extend(tag("toast", first));
        }
    }
    Ok((lines, signals))
}

fn racing(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    let mut lines = ocr.read(&ink(image, [40, 40, 700, 250], 200), 6)?;
    lines.extend(tag("panel", ocr.read(&ink(image, [800, 905, 1130, 1020], 185), 6)?));
    if cut(image, [1000, 8, 1400, 60]).px.iter().all(|p| *p < 24) {
        // The letterboxed introduction of an event.
        lines.extend(tag("event", ocr.read(&ink_at(image, [60, 192, 760, 272], 225, 1.0, Filter::Bicubic), 7)?));
        lines.extend(tag("car", ocr.read(&ink(image, [40, 48, 1000, 78], 150), 7)?));
    }
    // The player's own leaderboard row is yellow and its rank is its position.
    let yellow = Mask::new(&cut(image, [1830, 48, 1878, 528]), |[r, g, b]| r > 200 && g > 180 && b < 110);
    let shares: Vec<f64> = (0..12).map(|row| yellow.share(0, 40 * row, 48, 40 * row + 40)).collect();
    let rows: Vec<usize> = (0..12).filter(|row| shares[*row] > 0.09).collect();
    let mut signals = Object::new();
    if let [row] = rows[..]
        && shares[row] < 0.5
    {
        signals.extend([signal("rank", row + 1)]);
    }
    Ok((lines, signals))
}

fn marathon(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    // Only the area name is green, which separates it from any background.
    let green = |[r, g, b]: [i32; 3]| 255 - ((r.min(g) - b - 30) * 4).clamp(0, 255);
    let panel = one_channel(image, [820, 84, 1100, 118], green);
    Ok((tag("place", ocr.read(&larger(&panel, 3), 7)?).collect(), Object::new()))
}

fn among(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    Ok((tag("place", ocr.read(&ink(image, [700, 962, 1220, 1020], 225), 7)?).collect(), Object::new()))
}

static DIGITS: LazyLock<Marks> = LazyLock::new(|| {
    let file = npz::read(include_bytes!("../../../../src/clipvault/score_digits.npz")).expect("shipped file");
    let digits = npz::find(&file, "digits").expect("shipped file").floats();
    Marks::centered(16, 24, digits.as_chunks::<{ 16 * 24 }>().0.iter().map(|digit| digit.to_vec()))
});

/// Read one of the two round totals beside the Valorant timer.
fn score(image: &Img, center: i64) -> Option<i64> {
    let panel = to_l(&cut(image, [center - 24, 35, center + 24, 64]));
    let scores = compare(&panel, &DIGITS, |product, length| product / (length + 90.0));
    let digit = |x: usize| {
        let best = |digit: usize| (0..scores.h).map(|y| scores.at(digit, y, x)).fold(f32::MIN, f32::max);
        argmax((0..10).map(best)).expect("ten digits")
    };
    let digits: Vec<(usize, f32)> = (0..scores.w).map(digit).collect();
    let mut best: Vec<f32> = digits.iter().map(|(_, score)| *score).collect();
    let mut found = vec![];
    while let Some((x, 0.7..)) = argmax(best.iter().copied()) {
        found.push((x, digits[x].0));
        let end = best.len().min(x + 7);
        best[x.saturating_sub(6)..end].fill(0.0);
    }
    found.sort_unstable();
    // Portraits and scores of other layouts never sit exactly on the center.
    let centered = |sum: usize| (sum as f64 / found.len() as f64 - 17.0).abs() <= 3.0;
    if found.is_empty() || !centered(found.iter().map(|(x, _)| x).sum()) {
        return None;
    }
    match found[..] {
        [(_, digit)] => Some(digit as i64),
        [(left, tens), (right, ones)] if tens != 0 && (8..=16).contains(&(right - left)) => {
            Some((10 * tens + ones) as i64)
        }
        _ => None,
    }
}

fn valorant(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    let (own, other) = (score(image, 822), score(image, 1097));
    let mut signals = Object::new();
    if let (Some(own), Some(other)) = (own, other) {
        signals.extend([signal("score", json!([own, other]))]);
    }
    if own.unwrap_or(0) != 0 || other.unwrap_or(0) != 0 {
        return Ok((vec![], signals));
    }
    // The practice range names itself and keeps an unused 0 to 0 total.
    Ok((tag("panel", ocr.read(&ink(image, [20, 300, 262, 338], 170), 7)?).collect(), signals))
}

fn gamble(image: &Img, ocr: &dyn Ocr) -> Result<Found> {
    let page = ink_at(image, [1770, 30, 1908, 62], 190, 3.0, Filter::Bicubic);
    Ok((tag("counter", ocr.read(&page, 7)?).collect(), Object::new()))
}

/// Extra signals from one 1920 by 1080 frame. Empty for games without a reader.
pub fn observe(image: &Img, game: &str, ocr: &dyn Ocr) -> Result<Object> {
    let game = casefold(game);
    let reader = match game.as_str() {
        "overwatch" | "overwatch 2" => overwatch,
        "marvel rivals" => rivals,
        "fortnite" => fortnite,
        "minecraft" => minecraft,
        "marathon" => marathon,
        "among us" => among,
        "valorant" => valorant,
        "gamble with your friends" => gamble,
        _ if game.starts_with("forza") => racing,
        _ => return Ok(Object::new()),
    };
    let (lines, mut signals) = reader(image, ocr)?;
    let lines: Vec<&str> = lines.iter().filter(|line| has_word(line)).map(|line| strip(line)).collect();
    if !lines.is_empty() {
        signals.extend([signal("context", json!(lines))]);
    }
    Ok(signals)
}
