//! Asks Rust. See `parity::check`.

use std::sync::LazyLock;

use cv_core::pyjson::{self, Style};
use cv_core::pytext::{self, Counter};
use serde_json::{Value, json};

#[test]
fn matches_python() {
    parity::check("cv-core", answer);
}

fn answer(kind: &str, input: &Value) -> Value {
    let text = || input.as_str().unwrap();
    let pair = |i: usize| input[i].as_str().unwrap();
    match kind {
        "changes" => changes(text()),
        "class" => class(text()),
        "digits" => known()
            .filter(|c| pytext::is_digit(&c.to_string()))
            .filter_map(|c| pytext::int(&c.to_string()).map(|v| json!([c as u32, v])))
            .collect(),
        // The other characters cases read this one.
        "known" => json!(*KNOWN),
        "text" => text_facts(text()),
        "number" => number_facts(input.as_f64().unwrap()),
        "commas" => pytext::commas(input.as_i64().unwrap()).into(),
        "dumps" => json!({
            "plain": pyjson::dumps(input, pyjson::PLAIN),
            "sorted": pyjson::dumps(input, pyjson::SORTED),
            "compact": pyjson::dumps(input, pyjson::COMPACT),
            "sorted compact": pyjson::dumps(input, pyjson::SORTED_COMPACT),
            "pretty": pyjson::dumps(input, pyjson::PRETTY),
            "unicode": pyjson::dumps(input, Style { ascii: false, ..pyjson::PLAIN }),
        }),
        "value" => json!({"str": pytext::str(input), "true": pytext::truthy(input), "type": pytext::type_name(input)}),
        "loads" => match pyjson::loads(text()) {
            Ok(value) => json!([pyjson::dumps(&value, pyjson::PLAIN)]),
            Err(error) => error.message.into(),
        },
        "decode" => {
            let (text, start) = (pair(0), input[1].as_u64().unwrap() as usize);
            let start = text.char_indices().nth(start).unwrap().0;
            match pyjson::raw_decode(text, start) {
                Ok((value, end)) => json!([pyjson::dumps(&value, pyjson::PLAIN), text[..end].chars().count()]),
                Err(error) => error.message.into(),
            }
        }
        "again" => pyjson::dumps(&pyjson::loads(text()).unwrap(), pyjson::PLAIN).into(),
        "sorted" => pyjson::dumps(&pyjson::loads(text()).unwrap(), pyjson::SORTED).into(),
        "ratio" => pytext::ratio(pair(0), pair(1)).into(),
        "count" => count(input),
        _ => panic!("no answer for {kind}"),
    }
}

/// The characters Python's Unicode version has, as ranges. Rust's version is newer.
static KNOWN: LazyLock<Vec<(u32, u32)>> = LazyLock::new(|| {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/cv-core/golden/characters.jsonl");
    let text = std::fs::read_to_string(file).unwrap();
    let line = text.lines().find(|line| line.starts_with(r#"{"kind":"known""#)).unwrap();
    serde_json::from_value(serde_json::from_str::<Value>(line).unwrap()["output"].take()).unwrap()
});

fn known() -> impl Iterator<Item = char> {
    KNOWN.iter().flat_map(|(first, last)| (*first..=*last).filter_map(char::from_u32))
}

fn changes(name: &str) -> Value {
    let change = match name {
        "casefold" => pytext::casefold,
        "title" => pytext::title,
        "capitalize" => pytext::capitalize,
        "lower" => str::to_lowercase,
        "upper" => pytext::upper,
        _ => panic!("no answer for {name}"),
    };
    known()
        .map(|c| (c, c.to_string()))
        .filter(|(_, from)| change(from) != *from)
        .map(|(c, from)| json!([c as u32, change(&from)]))
        .collect()
}

fn class(name: &str) -> Value {
    let test: fn(&str) -> bool = match name {
        "space" => |c| c.chars().all(pytext::is_space),
        "alpha" => pytext::is_alpha,
        "alnum" => pytext::is_alnum,
        "digit" => pytext::is_digit,
        "upper only" => pytext::is_upper,
        "printable" => |c| pytext::repr(c) == format!("'{c}'") || matches!(c, "'" | "\\"),
        _ => panic!("no answer for {name}"),
    };
    ranges(known().map(|c| (c, test(&c.to_string()))))
}

/// First and last of each run. Characters Python does not know do not end a run.
fn ranges(all: impl Iterator<Item = (char, bool)>) -> Value {
    let mut found: Vec<[u32; 2]> = vec![];
    let mut running = false;
    for (c, wanted) in all {
        match (wanted, running) {
            (true, true) => found.last_mut().unwrap()[1] = c as u32,
            (true, false) => found.push([c as u32; 2]),
            _ => {}
        }
        running = wanted;
    }
    json!(found)
}

fn text_facts(text: &str) -> Value {
    json!({
        "casefold": pytext::casefold(text), "title": pytext::title(text), "capitalize": pytext::capitalize(text),
        "lower": text.to_lowercase(), "upper": pytext::upper(text), "split": pytext::split(text),
        "strip": pytext::strip(text), "lstrip": pytext::lstrip(text), "rstrip": pytext::rstrip(text),
        "splitlines": pytext::splitlines(text), "repr": pytext::repr(text), "alpha": pytext::is_alpha(text),
        "alnum": pytext::is_alnum(text), "digit": pytext::is_digit(text), "upper only": pytext::is_upper(text),
        "int": pytext::int(text),
    })
}

fn number_facts(number: f64) -> Value {
    json!({
        "repr": pytext::float(number), "general": pytext::general(number), "commas": pytext::commas_fixed(number, 3),
        "fixed": (0..4).map(|n| format!("{number:.n$}")).collect::<Vec<_>>(),
        "round": (1..5).map(|n| pytext::float(pytext::round(number, n))).collect::<Vec<_>>(),
        "whole": (number.abs() < 1e15).then(|| pytext::round_int(number)),
    })
}

fn count(input: &Value) -> Value {
    let items: Vec<&str> = input.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    let counted: Counter<&str> = items.iter().copied().collect();
    let common = counted.most_common();
    json!({
        "common": common, "two": common.iter().take(2).collect::<Vec<_>>(),
        "best": pytext::first_max(counted.iter(), |(_, n)| *n).unwrap().0,
        "longest": pytext::first_max(items.iter(), |word| word.chars().count()),
        "unique": pytext::unique(items.iter()),
    })
}
