//! `player_events.py`, the parts that look at pictures. First-person signals only.
//! What repeated signals prove is in `cv_rules::player_events`.

use std::sync::LazyLock;

use cv_core::pytext::{WORD, casefold, ratio, strip};
use cv_core::{Object, Result};
use cv_rules::player_events::{AGENTS, clean_name, closest};
use regex::Regex;
use serde_json::json;

use crate::ocr::Ocr;
use crate::pillow::{Filter, Img, affine_bicubic, blank, crop, expand, gaussian_blur_l, resize, rotate_bicubic, to_l};
use crate::pixels::{Mask, argmax, colors, highest, lowest, median, places, runs};

/// `re.findall(r"\w+", text)`, or longer words only.
fn words(text: &str, least: usize) -> Vec<&str> {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("{WORD}+")).unwrap());
    WORDS.find_iter(text).map(|m| m.as_str()).filter(|word| word.chars().count() >= least).collect()
}

/// `re.sub(r"[^a-z]", "", text.casefold())`
pub fn letters(text: &str) -> String {
    casefold(text).chars().filter(char::is_ascii_lowercase).collect()
}

/// The best likeness of a word to any part of a text as long as itself. The text is ASCII.
fn within(word: &str, text: &str) -> f64 {
    let last = text.len().saturating_sub(word.len());
    (0..=last).map(|i| ratio(word, &text[i..text.len().min(i + word.len())])).fold(0.0, f64::max)
}

fn larger(im: &Img, times: usize, filter: Filter) -> Img {
    resize(im, im.w * times, im.h * times, filter)
}

/// White lettering as black on white.
pub fn ink(image: &Img, minimum: i32, size: Option<(usize, usize)>) -> Img {
    let page = Mask::new(image, |p| lowest(p) > minimum).page();
    match size {
        Some((w, h)) => resize(&page, w, h, Filter::Lanczos),
        None => page,
    }
}

/// Undo the italic slant that Tesseract misreads in display lettering.
fn upright(image: &Img) -> Img {
    affine_bicubic(image, [1.0, -0.2, 0.1 * image.h as f64, 0.0, 1.0, 0.0], 255)
}

/// Whether a crop can hold white lettering. It saves an OCR process.
fn lettered(image: &Img, minimum: i32, low: f64) -> bool {
    let share = colors(image).filter(|p| lowest(*p) > minimum).count() as f64 / (image.w * image.h) as f64;
    low < share && share < 0.5
}

fn padded(image: &Img) -> Img {
    expand(image, 24)
}

/// The red, teal and gold of Valorant's kill feed.
fn feed_colors(panel: &Img) -> [Mask; 3] {
    [
        Mask::new(panel, |[r, g, b]| r - g > 55 && r - b > 45 && r > 139 && (g - b).abs() < 50),
        Mask::new(panel, |[r, g, b]| g - r > 39 && b - r > 28 && g > 128 && (g - b).abs() < 52),
        Mask::new(panel, |[r, g, b]| r > 183 && g > 160 && r - b > 45 && g - b > 42 && (r - g).abs() < 38),
    ]
}

/// Length of the longest nearly unbroken run of set columns.
fn longest(flags: &[bool]) -> usize {
    let set = places(flags, |v| *v);
    let lengths = runs(&set, 6).filter_map(|run| {
        let length = run[run.len() - 1] - run[0] + 1;
        (run.len() as f64 > 0.6 * length as f64).then_some(length)
    });
    lengths.max().unwrap_or(0)
}

/// The share of items equal to `value`.
fn share_of<T: PartialEq>(items: &[T], value: T) -> f64 {
    items.iter().filter(|v| **v == value).count() as f64 / items.len() as f64
}

/// Local rows of the kill feed as [index, seam, sure], and the kill medal.
///
/// The game draws a yellow outline around the local player's side of a row. The
/// seam between the two colors depends on the victim's name, so it tells rows
/// apart. A small outlined portrait before a row is only an assist.
pub fn valorant(image: &Img) -> Object {
    let panel = crop(image, 1300, 90, 1910, 330);
    let (warm, level): (Vec<bool>, Vec<i32>) = colors(&panel)
        .map(|[r, g, b]| {
            let low = r.min(g);
            (low > 120 && (r - g).abs() < 48, low - b)
        })
        .unzip();
    let masks = feed_colors(&panel);
    let (mut kills, mut deaths) = (vec![], vec![]);
    for i in 0..6 {
        let y = 6 + 39 * i;
        let [red, teal, gold] = masks.each_ref().map(|mask| mask.columns(y, y + 33));
        if red.iter().sum::<i32>().min(teal.iter().sum()) < 400 {
            continue;
        }
        let side: Vec<i32> = red.iter().zip(&teal).take(604).map(|(red, teal)| side(*red, *teal)).collect();
        for (sign, found) in [(1, &mut kills), (-1, &mut deaths)] {
            // Weigh 100 columns before the seam and all after it.
            let mut sum = 0;
            let total: Vec<i32> = side.iter().map(|v| (sum += sign * v, sum).1).collect();
            let balance = total[100..].iter().zip(&total).map(|(here, before)| 2 * here - before);
            let seam = argmax(balance).map_or(0, |(at, _)| at) + 100;
            if !(151..560).contains(&seam)
                || share_of(&side[seam.saturating_sub(80)..seam - 4], sign) < 0.6
                || share_of(&side[seam + 12..604.min(seam + 60)], -sign) < 0.6
                || share_of(&side[seam + 12..], sign) > 0.3
            {
                continue;
            }
            // Both edges have to be yellower than the scenery just outside them.
            let edge = |rows: std::ops::Range<usize>, out: usize, x: usize| {
                let outside = (level[out * 610 + x] + 12).max(4);
                rows.into_iter().any(|y| warm[y * 610 + x] && level[y * 610 + x] > outside)
            };
            let part = if sign > 0 { 0..seam } else { seam..606 };
            let outline: Vec<bool> = (part.clone())
                .map(|x| edge(y - 1..y + 3, y - 4, x) && edge(y + 30..y + 35, 239.min(y + 37), x))
                .collect();
            let outline = longest(&outline);
            let trim = gold[part].iter().copied().max().unwrap_or(0);
            let sure = outline >= 36 || (outline >= 10 && trim >= 22);
            if sure || trim >= 24 {
                found.push(json!([i, seam, i32::from(sure)]));
            }
        }
    }
    let medal = !kills.is_empty() && medal(&crop(image, 875, 774, 1045, 944));
    [("kills", kills.into()), ("deaths", deaths.into()), ("medal", medal.into())]
        .map(|(key, value)| (key.to_string(), value))
        .into_iter()
        .collect()
}

/// 1 for a teal column, -1 for a red one.
fn side(red: i32, teal: i32) -> i32 {
    if red.max(teal) < 9 {
        0
    } else if teal > red {
        1
    } else {
        -1
    }
}

/// Whether a bright ring of any size surrounds the center.
fn medal(patch: &Img) -> bool {
    let bright = Mask::new(patch, |p| lowest(p) > 188);
    // Pixels and bright ones by distance, for rings that are 4 wide and begin at 43, 45, ... 79.
    let mut counts = [[0u32; 2]; 19];
    for y in 0..170i32 {
        for x in 0..170i32 {
            let far = (x - 85) * (x - 85) + (y - 85) * (y - 85);
            let on = bright.row(y as usize)[x as usize];
            for (ring, count) in counts.iter_mut().enumerate() {
                let from = 43 + 2 * ring as i32;
                if (from * from..(from + 4) * (from + 4)).contains(&far) {
                    count[0] += 1;
                    count[1] += u32::from(on);
                }
            }
        }
    }
    counts.iter().any(|[all, on]| f64::from(*on) / f64::from(*all) >= 0.16)
}

/// Keep only text-height groups, not the portrait, weapon or medal icons.
fn lettering(page: &Img) -> Img {
    let dark = |x: usize, y: usize| page.px[y * page.w + x] < 128;
    let used: Vec<usize> = (0..page.w).filter(|x| (0..page.h).any(|y| dark(*x, y))).collect();
    let mut kept = blank(page.w, page.h);
    for group in runs(&used, 30) {
        let columns = group[0]..group[group.len() - 1] + 1;
        let tall: Vec<usize> = (0..page.h).filter(|y| columns.clone().any(|x| dark(x, *y))).collect();
        if (28..=74).contains(&(tall[tall.len() - 1] - tall[0] + 1)) {
            for y in 0..page.h {
                columns.clone().filter(|x| dark(*x, y)).for_each(|x| kept.px[y * page.w + x] = 0);
            }
        }
    }
    kept
}

/// Killer side and name for each feed row. A gold trim marks the local player.
pub fn valorant_feed(image: &Img, ocr: &dyn Ocr) -> Result<Vec<[String; 2]>> {
    let masks = feed_colors(&crop(image, 1300, 90, 1910, 290));
    let mut rows = vec![];
    for i in 0..5 {
        let y = 6 + 39 * i;
        let [red, teal, gold] = masks.each_ref().map(|mask| mask.columns(y, y + 33));
        if red.iter().sum::<i32>().min(teal.iter().sum()) < 400 {
            continue;
        }
        let columns: Vec<usize> = (0..610).filter(|x| red[*x] + teal[*x] > 12).collect();
        if columns.len() < 120 {
            continue;
        }
        let enemy: Vec<bool> = columns.iter().map(|x| red[*x] > teal[*x]).collect();
        let first = share_of(&enemy[..60], true) > 0.5;
        let mut sum = 0;
        let same = enemy.iter().map(|v| (sum += if *v == first { 1 } else { -1 }, sum).1);
        let end = argmax(same).map_or(0, |(at, _)| at);
        let (mut start, cut) = (columns[0], columns[end]);
        let after = &enemy[end + 1..];
        if cut < start + 90 || (!after.is_empty() && share_of(after, first) > 0.3) {
            continue;
        }
        let gold = &gold[..380];
        let own = !first && gold.iter().any(|v| *v >= 24);
        if own {
            start = start.min(gold.iter().position(|v| *v >= 2).unwrap_or(start));
        }
        let side = if first {
            "enemy"
        } else if own {
            "you"
        } else {
            "teammate"
        };
        let top = 97 + 39 * i as i64;
        let half = larger(&crop(image, 1300 + start as i64, top, 1300 + cut as i64, top + 31), 4, Filter::Lanczos);
        let text = ocr.read(&padded(&lettering(&ink(&half, 200, None))), 7)?.join(" ");
        rows.push([side.to_string(), words(&text, 1).join(" ")]);
    }
    Ok(rows)
}

/// The name strip under an Ace or Clutch banner.
pub fn valorant_owner(image: &Img, ocr: &dyn Ocr) -> Result<Vec<String>> {
    let strip = larger(&to_l(&crop(image, 790, 298, 1130, 327)), 3, Filter::Lanczos);
    // The strip is translucent. Subtract the local background, not a fixed level.
    let background = gaussian_blur_l(&strip, 14.0);
    let name = |level: i32| {
        let mut page = strip.clone();
        for (p, behind) in page.px.iter_mut().zip(&background.px) {
            *p = 255 - ((i32::from(*p) - i32::from(*behind) - level) * 8).clamp(0, 255) as u8;
        }
        Ok(words(&ocr.read(&padded(&page), 7)?.join(" "), 1).join(" "))
    };
    [12, 25].into_iter().map(name).collect()
}

/// Name of the teammate being watched, only with the switch prompt below it.
pub fn valorant_spectated(image: &Img, ocr: &dyn Ocr) -> Result<String> {
    static LONG: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z]{8,}").unwrap());
    let corner = crop(image, 112, 812, 420, 885);
    let lines = ocr.read(&ink(&corner, 170, Some((924, 219))), 6)?;
    let lines: Vec<&String> = lines.iter().filter(|line| !strip(line).is_empty()).collect();
    for pair in lines.windows(2) {
        let prompt = words(&casefold(pair[1]), 1).concat();
        if LONG.find_iter(&prompt).any(|word| ratio(word.as_str(), "switchplayer") >= 0.75) {
            return Ok(words(pair[0], 1).join(" "));
        }
    }
    Ok(String::new())
}

/// The combat report names the agent. Repair it only to a known agent.
pub fn valorant_killer(image: &Img, ocr: &dyn Ocr) -> Result<String> {
    static KILLED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("(?i)killed by ((?:{WORD}|/){{3,10}})")).unwrap());
    for line in ocr.read(&crop(image, 1505, 245, 1905, 415), 11)? {
        if let Some(found) = KILLED.captures(&line) {
            return Ok(closest(&found[1], AGENTS, 0.75).to_string());
        }
    }
    Ok(String::new())
}

/// The centered award has a white heading over a dark nameplate with red caps.
/// Use all four regions, then require persistence across frames.
fn fortnite_medal(image: &Img) -> bool {
    let patch = crop(image, 840, 778, 1080, 858);
    let red = Mask::new(&patch, |[r, g, b]| r > 124 && r - g > 58 && r - b > 41);
    // Bright scenery washes out the caps. The heading then has to be clearer.
    let caps = red.share(8, 30, 44, 80).min(red.share(196, 30, 232, 80));
    let heading = Mask::new(&patch, |p| lowest(p) > 185).share(20, 0, 220, 26);
    ((caps > 0.26 && heading > 0.09) || (caps > 0.2 && heading > 0.2))
        && Mask::new(&patch, |[r, g, b]| r + g + b < 3 * 105).share(48, 35, 184, 80) > 0.42
}

/// The solo health bar: "alive", "empty", or nothing when it isn't drawn.
pub fn fortnite_health(image: &Img) -> &'static str {
    let a = crop(image, 20, 950, 410, 1000);
    let at = |x: usize, y: usize| -> [i32; 3] { std::array::from_fn(|c| i32::from(a.px[(y * a.w + x) * 3 + c])) };
    // The upright of the white cross.
    if (24..36).any(|y| (28..32).any(|x| lowest(at(x, y)) < 150)) {
        return "";
    }
    let green = Mask::new(&a, |[r, g, b]| g > 150 && g - b > 70 && g - r > 60);
    if green.share(52, 18, 64, 42) > 0.8 {
        return "alive";
    }
    // An empty bar darkens and reddens the scenery. Compare the gap above it.
    let red = |x: usize, y: usize| at(x, y)[0] - at(x, y)[1];
    let mean = |x: usize, y: usize| f64::from(red(x, y) + red(x, y + 1) + red(x, y + 2)) / 3.0;
    let bar = 52..376;
    let count = |test: &dyn Fn(usize) -> bool| bar.clone().filter(|x| test(*x)).count() as f64 / bar.len() as f64;
    let step = count(&|x| mean(x, 18) - mean(x, 11) > 6.0);
    let dark = Mask::new(&a, |[r, g, _]| r < 135 && g < 75 && r >= g).share(52, 18, 376, 42);
    // Over bright red or orange ground the bar only darkens, above and below alike.
    let green = |x: usize, y: usize| at(x, y)[1];
    let edge = count(&|x| {
        let outside = [11, 12, 47, 48, 49].map(|y| green(x, y)).into_iter().min().unwrap_or(0);
        f64::from(outside) - median((18..42).map(|y| green(x, y)).collect()) > 45.0
    });
    if dark > 0.98 && edge > 0.95 {
        return "empty";
    }
    let reddish: i32 = (18..42).flat_map(|y| bar.clone().map(move |x| (x, y))).map(|(x, y)| red(x, y)).sum();
    if dark > 0.88 && step > 0.75 && f64::from(reddish) / (24 * bar.len()) as f64 > 7.0 { "empty" } else { "" }
}

/// Feed lines that start with the local player, in green, and hold a red victim.
/// Each is [line, left and right edge of the victim's name].
pub fn fortnite_feed(image: &Img) -> Vec<[usize; 3]> {
    let a = crop(image, 20, 560, 620, 800);
    let green = Mask::new(&a, |[r, g, b]| g > 135 && g - r > 72 && g - b > 16 && b - r > 20);
    let red = Mask::new(&a, |[r, g, b]| r > 150 && r - g > 80 && r - b > 75 && (g - b).abs() < 45);
    let rows: Vec<usize> = (0..a.h).filter(|y| green.count(0, *y, 110, y + 1) > 3).collect();
    let mut found = vec![];
    for part in runs(&rows, 3) {
        let (top, end) = (part[0], part[part.len() - 1] + 1);
        let x = places(&green.columns(top, end), |n| *n > 1);
        let name = places(&red.columns(top, end), |n| *n > 1);
        if !(5..=24).contains(&(end - top)) || x.len() < 40 || !(4..=12).contains(&x[0]) {
            continue;
        }
        let middle = median(x.iter().map(|x| *x as i64).collect());
        let mut after = runs(&name, 9).filter(|part| part.len() > 20 && part[0] as f64 > middle + 40.0);
        if let Some(victim) = after.next() {
            found.push([top, victim[0], victim[victim.len() - 1]]);
        }
    }
    found
}

/// The line under the crosshair, a white verb and a colored name.
///
/// KNOCKED DOWN with a yellow name comes first on some islands. Bright scenery
/// defeats OCR of the whole line, so read only the verb, up to the column where
/// white lettering turns into color.
fn notice(image: &Img, ocr: &dyn Ocr) -> Result<String> {
    let line = crop(image, 740, 656, 1300, 692);
    let light = Mask::new(&line, |p| lowest(p) > 200);
    let white = light.columns(0, 36);
    let red = Mask::new(&line, |[r, g, b]| r > 150 && r - g > 90 && r - b > 70);
    let yellow = Mask::new(&line, |[r, g, b]| r > 170 && g > 130 && r - b > 90 && g - b > 60);
    for (verb, width, mask) in [("eliminated", 150, red), ("knockeddown", 200, yellow)] {
        let mut step = vec![0];
        for (color, white) in mask.columns(0, 36).iter().zip(&white) {
            step.push(step[step.len() - 1] + i32::from(*color > 3) - i32::from(*white > 4));
        }
        let turns = (0..step.len() - 120).map(|i| step[i + 120] - 2 * step[i + 60] + step[i]);
        let Some((cut, turn)) = argmax(turns).map(|(at, turn)| (at + 60, turn)) else { continue };
        // Lettering fills part of its line. Solid scenery fills all or none.
        let between = |value: f64, high: f64| 0.12 < value && value < high;
        if turn < 50
            || cut < width - 30
            || !between(light.share(cut - 120, 0, cut, 36), 0.55)
            || !between(mask.share(cut, 0, (cut + 60).min(560), 36), 0.85)
        {
            continue;
        }
        let left = cut.saturating_sub(width);
        let part = crop(&line, left as i64, 0, cut as i64, 36);
        for level in [215, 235] {
            let page = ink(&part, level, Some(((cut - left) * 3, 108)));
            if within(verb, &letters(&ocr.read(&upright(&padded(&page)), 7)?.join(" "))) < 0.8 {
                continue;
            }
            if verb == "knockeddown" {
                return Ok("you knocked down".into());
            }
            let page = crop(&mask.page(), cut as i64 - 6, 0, 560, 36);
            let page = resize(&page, page.w * 3, 108, Filter::Lanczos);
            let name = ocr.read(&upright(&padded(&page)), 7)?.join(" ");
            let mut said = vec!["you eliminated"];
            said.extend(words(&name, 3).first());
            return Ok(said.join(" "));
        }
    }
    Ok(String::new())
}

/// The player's own notices sit in fixed places, away from the kill feed.
pub fn fortnite(image: &Img, ocr: &dyn Ocr) -> Result<Vec<String>> {
    static SMALL: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z]+").unwrap());
    static BANNER: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z]{4,9}").unwrap());
    static ROYAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^ro{WORD}{{3}}")).unwrap());
    let mut lines = vec![];
    if fortnite_medal(image) {
        lines.push("you eliminated".to_string());
    }
    // Headings above the medal nameplate. The nameplate itself is another player.
    let heading = crop(image, 850, 725, 1170, 832);
    if lettered(&heading, 180, 0.006) {
        for line in ocr.read(&upright(&ink(&heading, 180, Some((960, 321)))), 6)? {
            let folded = casefold(&line);
            let text = SMALL.find_iter(&folded).map(|m| m.as_str()).collect::<Vec<_>>().join(" ");
            for phrase in ["double elim", "triple elim", "quad elim", "enemy team wiped", "elimination"] {
                if ratio(&text, phrase) >= 0.8 {
                    lines.push(if phrase == "elimination" { "you eliminated" } else { phrase }.to_string());
                }
            }
        }
    }
    let notice = notice(image, ocr)?;
    if !notice.is_empty() {
        lines.push(notice);
    }
    // The slanted royale banner. Require both of its words in the same frame.
    let banner = rotate_bicubic(&crop(image, 580, 80, 1340, 360), -6.0);
    if lettered(&banner, 195, 0.02) {
        let page = casefold(&ocr.read(&upright(&ink(&banner, 195, Some((608, 224)))), 6)?.join(" "));
        let words: Vec<&str> = BANNER.find_iter(&page).map(|m| m.as_str()).collect();
        let best = |wanted: &str| words.iter().map(|word| ratio(word, wanted)).fold(0.0, f64::max);
        // A bright sky eats into the second word, so a clear first word may carry it.
        let (victory, royale) = (best("victory"), best("royale"));
        if (victory >= 0.6 && royale >= 0.6)
            || (victory >= 0.85 && words.iter().any(|word| ROYAL.is_match(word) && ratio(word, "royale") >= 0.5))
        {
            lines.push("victory royale".into());
        }
    }
    Ok(lines)
}

/// Read a killer's name at two levels. `cause` weighs every reading.
fn panel_name(image: &Img, [x0, y0, x1, y1]: [i64; 4], ocr: &dyn Ocr) -> Result<Vec<String>> {
    let area = larger(&crop(image, x0, y0, x1, y1), 4, Filter::Lanczos);
    let mut names = vec![];
    for level in [150, 185] {
        let name = clean_name(&ocr.read(&padded(&ink(&area, level, None)), 7)?.join(" "));
        if !name.is_empty() {
            names.push(name);
        }
    }
    Ok(names)
}

/// Names of the killer on the player's own death panel. None without the panel.
pub fn fortnite_killer(image: &Img, ocr: &dyn Ocr) -> Result<Option<Vec<String>>> {
    // Only the header's own red. The scenery moves behind it for seconds.
    let red = Mask::new(&crop(image, 820, 395, 1100, 455), |[r, g, b]| r > 150 && r - g > 90 && r - b > 70);
    if !(2001..8000).contains(&red.total()) {
        return Ok(None);
    }
    let page = resize(&red.page(), 840, 180, Filter::Lanczos);
    if ratio(&letters(&ocr.read(&page, 7)?.join(" ")), "eliminatedby") < 0.66 {
        return Ok(None);
    }
    panel_name(image, [885, 468, 1300, 520], ocr).map(Some)
}

/// Centered solid boxes of notice height, as left, right, top and bottom.
/// A gap ends a row at the scenery.
fn credit_boxes(mask: &Mask, gap: usize) -> Vec<[usize; 4]> {
    let spans: Vec<Option<(usize, usize)>> = (0..mask.h)
        .map(|y| {
            let x = places(mask.row(y), |v| *v);
            let part = runs(&x, gap).find(|part| part[0] < 260 && 260 < part[part.len() - 1])?;
            let (left, right) = (part[0], part[part.len() - 1]);
            (right - left >= 70 && part.len() as f64 > 0.25 * (right - left + 1) as f64).then_some((left, right))
        })
        .collect();
    let (mut found, mut y) = (vec![], 0);
    while y < spans.len() {
        let mut end = y;
        if let Some((left, right)) = spans[y] {
            let near = |(l, r): (usize, usize)| l.abs_diff(left).max(r.abs_diff(right)) <= 4;
            while spans.get(end + 1).copied().flatten().is_some_and(near) {
                end += 1;
            }
            if (24..=38).contains(&(end - y + 1)) && ((left + right) as f64 / 2.0 - 260.0).abs() < 45.0 {
                found.push([left, right, y, end]);
            }
        }
        y = end + 1;
    }
    found
}

/// Red notices below the crosshair are the player's own credits.
///
/// A white one names the player's killer, seconds before the kill cam does.
pub fn overwatch(image: &Img, ocr: &dyn Ocr) -> Result<Vec<String>> {
    let a = crop(image, 700, 740, 1220, 840);
    let is_red = |[r, g, b]: [i32; 3]| r > 150 && r - g > 75 && r - b > 45 && g < 150;
    // Orange ground is as red as the box, but holds far less blue than green.
    let mut boxes = credit_boxes(&Mask::new(&a, |p| is_red(p) && p[2] > p[1] - 25), 40);
    let mut wide = credit_boxes(&Mask::new(&a, is_red), 520);
    wide.retain(|found| boxes.iter().all(|other| found[2] > other[3] || found[3] < other[2]));
    boxes.extend(wide);
    boxes.sort_by_key(|found| found[2]);
    let part = |[left, right, y, end]: [usize; 4], from: i64, to: i64| {
        crop(image, from + left as i64, 742 + y as i64, to + right as i64, 739 + end as i64)
    };
    let mut lines = vec![];
    for found in boxes {
        let area = part(found, 732, 700);
        let text = ocr.read(&padded(&ink(&area, 165, Some((area.w * 4, area.h * 4)))), 7)?.join(" ");
        let words = words(&text, 1);
        if words.first().is_some_and(|word| ratio(&casefold(word), "assist") >= 0.8) {
            lines.push(format!("you assisted {}", words[1..].join(" ")));
        } else if words.iter().any(|word| word.chars().count() >= 3) {
            lines.push(format!("you eliminated {}", words.join(" ")));
        }
    }
    let light = Mask::new(&a, |p| lowest(p) > 205 && highest(p) - lowest(p) < 40);
    for found in credit_boxes(&light, 40) {
        if found[1] - found[0] < 200 {
            continue;
        }
        let area = larger(&to_l(&part(found, 735, 698)), 4, Filter::Bicubic);
        let text = letters(&ocr.read(&padded(&area), 7)?.join(" "));
        if ratio(&text[..text.len().min(20)], "youwereeliminatedby") >= 0.8 {
            lines.push("you died".into());
        }
    }
    Ok(lines)
}

pub fn overwatch_killer(image: &Img, ocr: &dyn Ocr) -> Result<Option<Vec<String>>> {
    static HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!("(?i)^{WORD}?.?.?iminated by(?: |$)")).unwrap());
    let header = resize(&crop(image, 20, 30, 700, 95), 1360, 130, Filter::Bicubic);
    let header = ocr.read(&header, 7)?.join(" ");
    if !HEADER.is_match(&words(&header, 1).join(" ")) {
        return Ok(None);
    }
    // The label is orange and the name is white.
    panel_name(image, [180, 30, 700, 80], ocr).map(Some)
}

/// Knockouts by the local player, as the left edge of each such feed row.
///
/// Only the player's own rows are white. A knockout has the dark blue ally name
/// first and the red enemy name after it. The other order is the player's death.
pub fn rivals_feed(image: &Img) -> Vec<usize> {
    let a = crop(image, 1400, 20, 1880, 200);
    let light = Mask::new(&a, |p| lowest(p) > 140 && highest(p) - lowest(p) < 55);
    let mut found = vec![];
    for y in (18..150).step_by(38) {
        // Two of three lines at both the top and the bottom of the row.
        let (top, bottom) = (light.columns(y + 1, y + 4), light.columns(y + 20, y + 23));
        let x: Vec<usize> = (0..a.w).filter(|x| top[*x] >= 2 && bottom[*x] >= 2).collect();
        let Some(part) = runs(&x, 40).filter(|part| part.len() > 170).last() else { continue };
        if light.share(0, y - 5, a.w, y - 2).max(light.share(0, y + 27, a.w, y + 30)) > 0.25 {
            continue;
        }
        let (left, right) = (part[0], part[part.len() - 1]);
        let (mut ally, mut enemy) = (vec![], vec![]);
        for y in y + 4..y + 20 {
            for x in left..right {
                let p: [i32; 3] = std::array::from_fn(|c| i32::from(a.px[(y * a.w + x) * 3 + c]));
                if lowest(p) >= 125 {
                    continue;
                }
                match p[2] - p[0] {
                    16.. => ally.push((x - left) as i64),
                    ..-40 => enemy.push((x - left) as i64),
                    _ => {}
                }
            }
        }
        if ally.len().min(enemy.len()) > 60 && median(ally) + 60.0 < median(enemy) {
            found.push(left);
        }
    }
    found
}

pub fn rivals_killer(image: &Img, ocr: &dyn Ocr) -> Result<Option<Vec<String>>> {
    let header = ocr.read(&crop(image, 1360, 735, 1915, 790), 7)?.join(" ");
    if ratio(&letters(&header), "defeatedby") < 0.85 {
        return Ok(None);
    }
    panel_name(image, [1392, 872, 1640, 905], ocr).map(Some)
}
