//! `pixelfont.py`: numbers drawn in Minecraft's fixed bitmap font.

use std::collections::VecDeque;
use std::sync::LazyLock;

use cv_core::pytext;
use regex::Regex;

use crate::pillow::{Filter, Img, crop, resize_f, to_l};
use crate::pixels::{Marks, argmax, compare};

/// Each glyph is seven rows of five font pixels. A comma and its space fill the
/// same six-pixel advance as a digit, so a coordinate line sits on one grid.
pub const GLYPHS: [(char, [u8; 7]); 12] = [
    ('0', [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e]),
    ('1', [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x1f]),
    ('2', [0x0e, 0x11, 0x01, 0x06, 0x08, 0x11, 0x1f]),
    ('3', [0x0e, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0e]),
    ('4', [0x03, 0x05, 0x09, 0x11, 0x1f, 0x01, 0x01]),
    ('5', [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e]),
    ('6', [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e]),
    ('7', [0x1f, 0x11, 0x01, 0x02, 0x04, 0x04, 0x04]),
    ('8', [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e]),
    ('9', [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c]),
    ('-', [0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00]),
    (',', [0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x10]),
];
const MINUS: usize = 10;
/// The least likeness of the best digit, and of every other one.
const FLOOR: f32 = 0.6;
const WEAK: f32 = 0.42;

/// The two sizes Minecraft draws at.
#[derive(Clone, Copy)]
pub enum Size {
    /// 3.75 pixels for each font pixel
    Large,
    /// 1.5
    Small,
}

fn templates(scale: f64) -> Marks {
    let (w, h) = (pytext::round_int(6.0 * scale) as usize, pytext::round_int(8.0 * scale) as usize);
    let glyphs = GLYPHS.iter().map(|(_, rows)| {
        let mut cell = [0f32; 48];
        for (y, row) in rows.iter().enumerate() {
            for x in (0..5).filter(|x| row >> (4 - x) & 1 == 1) {
                cell[(y + 1) * 6 + x + 1] = -0.6; // the drop shadow
            }
        }
        for (y, row) in rows.iter().enumerate() {
            for x in (0..5).filter(|x| row >> (4 - x) & 1 == 1) {
                cell[y * 6 + x] = 1.0;
            }
        }
        resize_f(&cell, 6, 8, w, h, Filter::Bilinear)
    });
    Marks::normalized(w, h, glyphs)
}

/// The one line of digits, commas and minus signs in this strip. Minecraft draws at two sizes.
pub fn read(image: &Img, [left, top, right, bottom]: [i64; 4], size: Size) -> String {
    static MARKS: LazyLock<[Marks; 2]> = LazyLock::new(|| [templates(3.75), templates(1.5)]);
    let (marks, scale) = match size {
        Size::Large => (&MARKS[0], 3.75),
        Size::Small => (&MARKS[1], 1.5),
    };
    let strip = to_l(&crop(image, left, top, right, bottom));
    let score = &compare(&strip, marks, |product, length| product / (length + 40.0));
    let digits = &score.v[..10 * score.w * score.h];
    let Some((at, best)) = argmax(digits.iter().copied()) else { return String::new() };
    if best < FLOOR {
        return String::new();
    }
    // The first place of the best digit, by row and column before the digit itself.
    let place = (0..score.w * score.h).find(|i| (0..10).any(|k| digits[k * score.w * score.h + i] == best));
    let place = place.unwrap_or(at);
    let (y, x) = (place / score.w, place % score.w);

    let cell = |center: f64| -> (Option<char>, f64) {
        if center < -1.0 || center > score.w as f64 {
            return (None, center);
        }
        let near = pytext::round_int(center);
        let (left, right) = ((near - 1).max(0) as usize, ((near + 2).max(0) as usize).min(score.w));
        let (top, bottom) = (y.saturating_sub(1), (y + 2).min(score.h));
        let window = (0..GLYPHS.len())
            .flat_map(|k| (top..bottom).flat_map(move |y| (left..right).map(move |x| (k, x, score.at(k, y, x)))));
        let Some((k, x, best)) = window.reduce(|best, next| if next.2 > best.2 { next } else { best }) else {
            return (None, center);
        };
        if best < WEAK {
            // A faint minus must not silently change the sign of a number.
            return ((k == MINUS && best > 0.3).then_some('?'), center);
        }
        (Some(GLYPHS[k].0), x as f64)
    };

    let mut text: VecDeque<char> = cell(x as f64).0.into_iter().collect();
    let mut length = 1;
    for direction in [-1.0, 1.0] {
        let mut at = x as f64;
        while length < 26 {
            let (mark, next) = cell(at + direction * 6.0 * scale);
            let Some(mark) = mark else { break };
            at = next;
            length += 1;
            if direction < 0.0 { text.push_front(mark) } else { text.push_back(mark) }
        }
    }
    text.into_iter().collect()
}

/// `x, y, z` if the text is a position in the world, or "".
pub fn position(text: &str) -> String {
    static LINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^,?(-?[0-9]{1,6}),(-?[0-9]{1,3}),(-?[0-9]{1,6}),?$").unwrap());
    let Some(found) = LINE.captures(text) else { return String::new() };
    match found[2].parse() {
        Ok(-64..=320) => format!("{}, {}, {}", &found[1], &found[2], &found[3]),
        _ => String::new(),
    }
}
