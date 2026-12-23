//! Python's text and number behaviour, where Rust's own differs.
//!
//! Safe as they are in Rust: `str::to_lowercase`, `f64::round_ties_even`, and
//! `format!("{:.1}")`, which rounds halves like Python.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::Hash;

use icu_casemap::CaseMapper;
use indexmap::IndexMap;
use unicode_general_category::{GeneralCategory as Category, get_general_category as category};

use crate::Json;

/// Python's `\w` for use in a pattern. The regex crate's `\w` also takes combining marks.
/// Its `\b` follows its own `\w`, so the two differ next to a mark.
pub const WORD: &str = r"[\p{L}\p{N}_]";
pub const NOT_WORD: &str = r"[^\p{L}\p{N}_]";
/// Python's `\s`, which also takes the separators U+001C to U+001F.
pub const SPACE: &str = r"[\s\x1c-\x1f]";

// Case

pub fn casefold(text: &str) -> String {
    CaseMapper::new().fold_string(text).into_owned()
}

/// `text.upper()`. Rust's newer Unicode has capitals for a few letters that Python 3.14 leaves alone.
pub fn upper(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if without_capital(c) { out.push(c) } else { out.extend(c.to_uppercase()) }
    }
    out
}

fn without_capital(c: char) -> bool {
    matches!(c, '\u{277}' | '\u{27c}' | '\u{a7d3}' | '\u{a7d5}' | '\u{ab4b}' | '\u{ab4c}')
}

pub fn title(text: &str) -> String {
    recase(text, |cased_before| !cased_before)
}

pub fn capitalize(text: &str) -> String {
    let mut first = true;
    recase(text, |_| std::mem::take(&mut first))
}

/// Capitals where `rises` says so, given whether the character before was a letter with case.
fn recase(text: &str, mut rises: impl FnMut(bool) -> bool) -> String {
    let mut out = String::new();
    let mut cased_before = false;
    for (at, c) in text.char_indices() {
        if rises(cased_before) {
            push_title(c, &mut out);
        } else if c == 'Σ' {
            // Small sigma has another shape at the end of a word, which depends on the
            // whole text. Both shapes take two bytes, so its place there is known.
            let start = text[..at].to_lowercase().len();
            out.extend(text.to_lowercase()[start..].chars().next());
        } else {
            out.extend(c.to_lowercase());
        }
        cased_before = is_cased(c);
    }
    out
}

fn push_title(c: char, out: &mut String) {
    match TITLE.binary_search_by_key(&c, |(from, _)| *from) {
        Ok(i) => out.push_str(TITLE[i].1),
        // Georgian letters have capitals that titles do not use.
        Err(_) if without_capital(c) || matches!(c, 'ა'..='ჺ' | 'ჽ'..='ჿ') => out.push(c),
        Err(_) => out.extend(c.to_uppercase()),
    }
}

fn is_cased(c: char) -> bool {
    c.is_lowercase() || c.is_uppercase() || category(c) == Category::TitlecaseLetter
}

// Character classes. All but `is_space` ask about the whole text and are false when it is empty.

pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

pub fn is_alpha(text: &str) -> bool {
    every(text, letter)
}

pub fn is_alnum(text: &str) -> bool {
    every(text, |c| {
        letter(c) || matches!(category(c), Category::DecimalNumber | Category::LetterNumber | Category::OtherNumber)
    })
}

pub fn is_digit(text: &str) -> bool {
    every(text, |c| digit(c).is_some() || other_digit(c))
}

pub fn is_upper(text: &str) -> bool {
    text.chars().any(char::is_uppercase)
        && !text.chars().any(|c| c.is_lowercase() || category(c) == Category::TitlecaseLetter)
}

fn every(text: &str, test: impl Fn(char) -> bool) -> bool {
    !text.is_empty() && text.chars().all(test)
}

fn letter(c: char) -> bool {
    use Category::*;
    matches!(category(c), UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter)
}

/// The value of a decimal digit in any script.
fn digit(c: char) -> Option<u32> {
    let decimal = |c: char| category(c) == Category::DecimalNumber;
    if c.is_ascii_digit() || !decimal(c) {
        return c.to_digit(10);
    }
    // Every script lists its digits from zero to nine without a gap.
    let before = (1..).take_while(|n| char::from_u32(c as u32 - n).is_some_and(decimal)).count();
    Some(before as u32 % 10)
}

/// Superscript, circled and similar digits. `isdigit` takes them and `int` does not.
fn other_digit(c: char) -> bool {
    OTHER_DIGITS.iter().any(|(first, last)| (first..=last).contains(&&c))
}

// Splitting

/// `text.split()`
pub fn split(text: &str) -> Vec<&str> {
    text.split(is_space).filter(|part| !part.is_empty()).collect()
}

/// `" ".join(text.split())`
pub fn squeeze(text: &str) -> String {
    split(text).join(" ")
}

pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

pub fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

pub fn splitlines(text: &str) -> Vec<&str> {
    let ends = |c| matches!(c, '\n'..='\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let mut lines = vec![];
    let mut rest = text;
    while let Some(at) = rest.find(ends) {
        let end = if rest[at..].starts_with("\r\n") { 2 } else { rest[at..].chars().next().unwrap().len_utf8() };
        lines.push(&rest[..at]);
        rest = &rest[at + end..];
    }
    if !rest.is_empty() {
        lines.push(rest);
    }
    lines
}

// Numbers

/// `round(value, digits)`
pub fn round(value: f64, digits: usize) -> f64 {
    if value.is_finite() { format!("{value:.digits$}").parse().unwrap() } else { value }
}

/// `round(value)`
pub fn round_int(value: f64) -> i64 {
    value.round_ties_even() as i64
}

/// `str(value)` and `repr(value)`: `1.0`, `1e-05`, `1e+16`
pub fn float(value: f64) -> String {
    if !value.is_finite() {
        return special(value);
    }
    let shortest = format!("{value:e}");
    let (digits, power) = shortest.split_once('e').unwrap();
    match power.parse().unwrap() {
        -4..=15 => {
            let plain = format!("{value}");
            if plain.contains('.') { plain } else { plain + ".0" }
        }
        power => scientific(digits, power),
    }
}

/// `f"{value:g}"`
pub fn general(value: f64) -> String {
    if !value.is_finite() {
        return special(value);
    }
    let rounded = format!("{value:.5e}");
    let (digits, power) = rounded.split_once('e').unwrap();
    let trim = |text: &str| text.trim_end_matches('0').trim_end_matches('.').to_string();
    match power.parse().unwrap() {
        power @ -4..=5 => {
            let places = (5 - power) as usize;
            let text = format!("{value:.places$}");
            if places > 0 { trim(&text) } else { text }
        }
        power => scientific(&trim(digits), power),
    }
}

fn scientific(digits: &str, power: i32) -> String {
    format!("{digits}e{}{:02}", if power < 0 { '-' } else { '+' }, power.abs())
}

fn special(value: f64) -> String {
    if value.is_nan() {
        "nan"
    } else if value > 0.0 {
        "inf"
    } else {
        "-inf"
    }
    .into()
}

/// `f"{value:,}"`
pub fn commas(value: i64) -> String {
    group(&value.to_string())
}

/// `f"{value:,.3f}"` with `digits` 3
pub fn commas_fixed(value: f64, digits: usize) -> String {
    group(&format!("{value:.digits$}"))
}

fn group(number: &str) -> String {
    let (sign, rest) = number.strip_prefix('-').map_or(("", number), |rest| ("-", rest));
    let whole = rest.find('.').unwrap_or(rest.len());
    let mut out = sign.to_string();
    for (i, c) in rest.char_indices() {
        if i > 0 && i < whole && (whole - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `int(text)`, or None where Python raises ValueError. Takes digits of any script.
pub fn int(text: &str) -> Option<i64> {
    // Unlike strip(), int() refuses the ASCII separators.
    let text = text.trim_matches(|c| is_space(c) && !('\u{1c}'..='\u{1f}').contains(&c));
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let digits: Option<String> =
        digits.chars().filter(|c| *c != '_').map(|c| digit(c).and_then(|d| char::from_digit(d, 10))).collect();
    format!("{sign}{}", digits?).parse().ok()
}

// Values

/// `bool(value)`
pub fn truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(v) => *v,
        Json::Number(v) => v.as_f64() != Some(0.0),
        Json::String(v) => !v.is_empty(),
        Json::Array(v) => !v.is_empty(),
        Json::Object(v) => !v.is_empty(),
    }
}

/// `str(value)`
pub fn str(value: &Json) -> String {
    match value {
        Json::String(v) => v.clone(),
        _ => repr_value(value),
    }
}

/// `repr(value)`
pub fn repr_value(value: &Json) -> String {
    let all = |parts: Vec<String>| parts.join(", ");
    match value {
        Json::Null => "None".into(),
        Json::Bool(v) => if *v { "True" } else { "False" }.into(),
        Json::Number(v) => crate::pyjson::number(v),
        Json::String(v) => repr(v),
        Json::Array(v) => format!("[{}]", all(v.iter().map(repr_value).collect())),
        Json::Object(v) => {
            format!("{{{}}}", all(v.iter().map(|(k, v)| format!("{}: {}", repr(k), repr_value(v))).collect()))
        }
    }
}

/// `repr(text)`
pub fn repr(text: &str) -> String {
    let mark = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::from(mark);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if c == mark => out.extend(['\\', c]),
            _ if printable(c) => out.push(c),
            _ => out.push_str(&match c as u32 {
                code @ 0..=0xff => format!("\\x{code:02x}"),
                code @ 0x100..=0xffff => format!("\\u{code:04x}"),
                code => format!("\\U{code:08x}"),
            }),
        }
    }
    out.push(mark);
    out
}

fn printable(c: char) -> bool {
    use Category::*;
    c == ' '
        || !matches!(
            category(c),
            Control
                | Format
                | Surrogate
                | PrivateUse
                | Unassigned
                | LineSeparator
                | ParagraphSeparator
                | SpaceSeparator
        )
}

/// `type(value).__name__`
pub fn type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "NoneType",
        Json::Bool(_) => "bool",
        Json::Number(v) => {
            if v.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Json::String(_) => "str",
        Json::Array(_) => "list",
        Json::Object(_) => "dict",
    }
}

// Counting and choosing

/// `collections.Counter`: keys stay in the order they were first seen, and ties keep it.
#[derive(Clone, Debug)]
pub struct Counter<K: Hash + Eq>(IndexMap<K, i64>);

impl<K: Hash + Eq> Default for Counter<K> {
    fn default() -> Self {
        Self(IndexMap::new())
    }
}

impl<K: Hash + Eq> Counter<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// `counter[key] += amount`
    pub fn add(&mut self, key: K, amount: i64) {
        *self.0.entry(key).or_insert(0) += amount;
    }

    /// `counter[key] = value`
    pub fn set(&mut self, key: K, value: i64) {
        self.0.insert(key, value);
    }

    /// `counter[key]`, 0 when it was never counted.
    pub fn get<Q>(&self, key: &Q) -> i64
    where
        Q: ?Sized + Hash + indexmap::Equivalent<K>,
    {
        self.0.get(key).copied().unwrap_or(0)
    }

    /// `counter.most_common()`. Take the first n for `most_common(n)`.
    pub fn most_common(&self) -> Vec<(&K, i64)> {
        let mut all: Vec<_> = self.iter().collect();
        all.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        all
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, i64)> {
        self.0.iter().map(|(key, count)| (key, *count))
    }

    /// `sum(counter.values())`
    pub fn total(&self) -> i64 {
        self.0.values().sum()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<K: Hash + Eq> FromIterator<K> for Counter<K> {
    fn from_iter<I: IntoIterator<Item = K>>(keys: I) -> Self {
        let mut counter = Self::new();
        counter.extend(keys);
        counter
    }
}

impl<K: Hash + Eq> Extend<K> for Counter<K> {
    fn extend<I: IntoIterator<Item = K>>(&mut self, keys: I) {
        keys.into_iter().for_each(|key| self.add(key, 1));
    }
}

/// `max(items, key=key)`: the first of equals. Rust's `max_by_key` returns the last.
/// Rust's `min_by_key` already returns the first, like Python.
pub fn first_max<T, K: PartialOrd>(items: impl IntoIterator<Item = T>, key: impl Fn(&T) -> K) -> Option<T> {
    items
        .into_iter()
        .map(|item| (key(&item), item))
        .reduce(|best, next| if next.0.partial_cmp(&best.0) == Some(Ordering::Greater) { next } else { best })
        .map(|(_, item)| item)
}

/// `list(dict.fromkeys(items))`
pub fn unique<T: Hash + Eq>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    items.into_iter().collect::<indexmap::IndexSet<_>>().into_iter().collect()
}

/// `difflib.SequenceMatcher(None, a, b).ratio()`. The order of the two matters.
pub fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let mut places: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, c) in b.iter().enumerate() {
        places.entry(*c).or_default().push(i);
    }
    if b.len() >= 200 {
        // Autojunk: characters that fill more than 1% of a long text cannot start a match.
        let most = b.len() / 100 + 1;
        places.retain(|_, found| found.len() <= most);
    }
    let mut queue = vec![(0, a.len(), 0, b.len())];
    let mut hits = 0;
    while let Some((a_low, a_high, b_low, b_high)) = queue.pop() {
        let (mut i, mut j, mut size) = (a_low, b_low, 0);
        // Length of the match that ends at each position of b, for the character of a before.
        let mut lengths: HashMap<usize, usize> = HashMap::new();
        #[allow(clippy::needless_range_loop)] // As in difflib.
        for x in a_low..a_high {
            let mut next = HashMap::new();
            for &y in places.get(&a[x]).into_iter().flatten() {
                if y < b_low {
                    continue;
                }
                if y >= b_high {
                    break;
                }
                let length = 1 + if y == 0 { 0 } else { lengths.get(&(y - 1)).copied().unwrap_or(0) };
                next.insert(y, length);
                if length > size {
                    (i, j, size) = (x + 1 - length, y + 1 - length, length);
                }
            }
            lengths = next;
        }
        // Extend over the characters autojunk left out.
        while i > a_low && j > b_low && a[i - 1] == b[j - 1] {
            (i, j, size) = (i - 1, j - 1, size + 1);
        }
        while i + size < a_high && j + size < b_high && a[i + size] == b[j + size] {
            size += 1;
        }
        if size > 0 {
            hits += size;
            queue.push((a_low, i, b_low, j));
            queue.push((i + size, a_high, j + size, b_high));
        }
    }
    2.0 * hits as f64 / total as f64
}

/// Characters `isdigit` accepts that are not decimal digits, as ranges.
const OTHER_DIGITS: &[(char, char)] = &[
    ('\u{b2}', '\u{b3}'),
    ('\u{b9}', '\u{b9}'),
    ('\u{1369}', '\u{1371}'),
    ('\u{19da}', '\u{19da}'),
    ('\u{2070}', '\u{2070}'),
    ('\u{2074}', '\u{2079}'),
    ('\u{2080}', '\u{2089}'),
    ('\u{2460}', '\u{2468}'),
    ('\u{2474}', '\u{247c}'),
    ('\u{2488}', '\u{2490}'),
    ('\u{24ea}', '\u{24ea}'),
    ('\u{24f5}', '\u{24fd}'),
    ('\u{24ff}', '\u{24ff}'),
    ('\u{2776}', '\u{277e}'),
    ('\u{2780}', '\u{2788}'),
    ('\u{278a}', '\u{2792}'),
    ('\u{10a40}', '\u{10a43}'),
    ('\u{10e60}', '\u{10e68}'),
    ('\u{11052}', '\u{1105a}'),
    ('\u{1f100}', '\u{1f10a}'),
];

/// Characters whose title form is not their upper case form, other than Georgian ones.
const TITLE: &[(char, &str)] = &[
    ('\u{df}', "\u{53}\u{73}"),
    ('\u{1c4}', "\u{1c5}"),
    ('\u{1c5}', "\u{1c5}"),
    ('\u{1c6}', "\u{1c5}"),
    ('\u{1c7}', "\u{1c8}"),
    ('\u{1c8}', "\u{1c8}"),
    ('\u{1c9}', "\u{1c8}"),
    ('\u{1ca}', "\u{1cb}"),
    ('\u{1cb}', "\u{1cb}"),
    ('\u{1cc}', "\u{1cb}"),
    ('\u{1f1}', "\u{1f2}"),
    ('\u{1f2}', "\u{1f2}"),
    ('\u{1f3}', "\u{1f2}"),
    ('\u{587}', "\u{535}\u{582}"),
    ('\u{1f80}', "\u{1f88}"),
    ('\u{1f81}', "\u{1f89}"),
    ('\u{1f82}', "\u{1f8a}"),
    ('\u{1f83}', "\u{1f8b}"),
    ('\u{1f84}', "\u{1f8c}"),
    ('\u{1f85}', "\u{1f8d}"),
    ('\u{1f86}', "\u{1f8e}"),
    ('\u{1f87}', "\u{1f8f}"),
    ('\u{1f88}', "\u{1f88}"),
    ('\u{1f89}', "\u{1f89}"),
    ('\u{1f8a}', "\u{1f8a}"),
    ('\u{1f8b}', "\u{1f8b}"),
    ('\u{1f8c}', "\u{1f8c}"),
    ('\u{1f8d}', "\u{1f8d}"),
    ('\u{1f8e}', "\u{1f8e}"),
    ('\u{1f8f}', "\u{1f8f}"),
    ('\u{1f90}', "\u{1f98}"),
    ('\u{1f91}', "\u{1f99}"),
    ('\u{1f92}', "\u{1f9a}"),
    ('\u{1f93}', "\u{1f9b}"),
    ('\u{1f94}', "\u{1f9c}"),
    ('\u{1f95}', "\u{1f9d}"),
    ('\u{1f96}', "\u{1f9e}"),
    ('\u{1f97}', "\u{1f9f}"),
    ('\u{1f98}', "\u{1f98}"),
    ('\u{1f99}', "\u{1f99}"),
    ('\u{1f9a}', "\u{1f9a}"),
    ('\u{1f9b}', "\u{1f9b}"),
    ('\u{1f9c}', "\u{1f9c}"),
    ('\u{1f9d}', "\u{1f9d}"),
    ('\u{1f9e}', "\u{1f9e}"),
    ('\u{1f9f}', "\u{1f9f}"),
    ('\u{1fa0}', "\u{1fa8}"),
    ('\u{1fa1}', "\u{1fa9}"),
    ('\u{1fa2}', "\u{1faa}"),
    ('\u{1fa3}', "\u{1fab}"),
    ('\u{1fa4}', "\u{1fac}"),
    ('\u{1fa5}', "\u{1fad}"),
    ('\u{1fa6}', "\u{1fae}"),
    ('\u{1fa7}', "\u{1faf}"),
    ('\u{1fa8}', "\u{1fa8}"),
    ('\u{1fa9}', "\u{1fa9}"),
    ('\u{1faa}', "\u{1faa}"),
    ('\u{1fab}', "\u{1fab}"),
    ('\u{1fac}', "\u{1fac}"),
    ('\u{1fad}', "\u{1fad}"),
    ('\u{1fae}', "\u{1fae}"),
    ('\u{1faf}', "\u{1faf}"),
    ('\u{1fb2}', "\u{1fba}\u{345}"),
    ('\u{1fb3}', "\u{1fbc}"),
    ('\u{1fb4}', "\u{386}\u{345}"),
    ('\u{1fb7}', "\u{391}\u{342}\u{345}"),
    ('\u{1fbc}', "\u{1fbc}"),
    ('\u{1fc2}', "\u{1fca}\u{345}"),
    ('\u{1fc3}', "\u{1fcc}"),
    ('\u{1fc4}', "\u{389}\u{345}"),
    ('\u{1fc7}', "\u{397}\u{342}\u{345}"),
    ('\u{1fcc}', "\u{1fcc}"),
    ('\u{1ff2}', "\u{1ffa}\u{345}"),
    ('\u{1ff3}', "\u{1ffc}"),
    ('\u{1ff4}', "\u{38f}\u{345}"),
    ('\u{1ff7}', "\u{3a9}\u{342}\u{345}"),
    ('\u{1ffc}', "\u{1ffc}"),
    ('\u{fb00}', "\u{46}\u{66}"),
    ('\u{fb01}', "\u{46}\u{69}"),
    ('\u{fb02}', "\u{46}\u{6c}"),
    ('\u{fb03}', "\u{46}\u{66}\u{69}"),
    ('\u{fb04}', "\u{46}\u{66}\u{6c}"),
    ('\u{fb05}', "\u{53}\u{74}"),
    ('\u{fb06}', "\u{53}\u{74}"),
    ('\u{fb13}', "\u{544}\u{576}"),
    ('\u{fb14}', "\u{544}\u{565}"),
    ('\u{fb15}', "\u{544}\u{56b}"),
    ('\u{fb16}', "\u{54e}\u{576}"),
    ('\u{fb17}', "\u{544}\u{56d}"),
];
