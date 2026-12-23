//! Reads and writes JSON the way Python's `json` module does. Stored text and
//! checkpoint hashes depend on every byte, so never store `serde_json::to_string`.
//!
//! Three things have no place in `serde_json::Value`. NaN, Infinity and numbers too
//! large for a float read as null. Whole numbers beyond 64 bits read as floats. Half
//! of a surrogate pair reads as U+FFFD.

use serde_json::Number;

use crate::{EngineError, Json, Object, Result, pytext};

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub sort_keys: bool,
    /// `separators=(",", ":")`
    pub compact: bool,
    /// `ensure_ascii`, on by default.
    pub ascii: bool,
    pub indent: Option<usize>,
}

/// `json.dumps(value)`: stored facts, artifacts and settings.
pub const PLAIN: Style = Style { sort_keys: false, compact: false, ascii: true, indent: None };
/// `sort_keys=True`: the synthesis checkpoint and stored tag lists.
pub const SORTED: Style = Style { sort_keys: true, ..PLAIN };
/// `separators=(",", ":")`: every line the engine writes to the app.
pub const COMPACT: Style = Style { compact: true, ..PLAIN };
/// Both: the tag list checkpoint.
pub const SORTED_COMPACT: Style = Style { sort_keys: true, compact: true, ..PLAIN };
/// `indent=2, sort_keys=True`: the command line tool.
pub const PRETTY: Style = Style { sort_keys: true, indent: Some(2), ..PLAIN };

pub fn dumps(value: &Json, style: Style) -> String {
    let mut out = String::new();
    write(value, style, 0, &mut out);
    out
}

fn write(value: &Json, style: Style, depth: usize, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
        Json::Number(v) => out.push_str(&number(v)),
        Json::String(v) => quote(v, style.ascii, out),
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                separate(i, style, depth + 1, out);
                write(item, style, depth + 1, out);
            }
            close(items.is_empty(), ']', style, depth, out);
        }
        Json::Object(items) => {
            let mut items: Vec<_> = items.iter().collect();
            if style.sort_keys {
                items.sort_by_key(|(key, _)| *key);
            }
            out.push('{');
            for (i, (key, item)) in items.iter().enumerate() {
                separate(i, style, depth + 1, out);
                quote(key, style.ascii, out);
                out.push_str(if style.compact { ":" } else { ": " });
                write(item, style, depth + 1, out);
            }
            close(items.is_empty(), '}', style, depth, out);
        }
    }
}

fn separate(index: usize, style: Style, depth: usize, out: &mut String) {
    if index > 0 {
        out.push(',');
    }
    if style.indent.is_some() {
        line(style, depth, out);
    } else if index > 0 && !style.compact {
        out.push(' ');
    }
}

fn close(empty: bool, bracket: char, style: Style, depth: usize, out: &mut String) {
    if !empty {
        line(style, depth, out);
    }
    out.push(bracket);
}

fn line(style: Style, depth: usize, out: &mut String) {
    if let Some(indent) = style.indent {
        out.push('\n');
        out.push_str(&" ".repeat(indent * depth));
    }
}

/// `repr` of an int or a float.
pub(crate) fn number(value: &Number) -> String {
    if value.is_f64() { pytext::float(value.as_f64().unwrap()) } else { value.to_string() }
}

fn quote(text: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ if ascii || c < ' ' => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

/// `json.loads`. The error is a JSONDecodeError with Python's own message.
pub fn loads(text: &str) -> Result<Json> {
    if text.starts_with('\u{feff}') {
        return Err(failure(text, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let (value, end) = raw_decode(text, space(text, 0))?;
    let end = space(text, end);
    if end < text.len() { Err(failure(text, "Extra data", end)) } else { Ok(value) }
}

/// `json.loads` for text that must hold an object, such as a stored payload.
pub fn loads_object(text: &str) -> Result<Object> {
    match loads(text)? {
        Json::Object(found) => Ok(found),
        other => Err(EngineError::new("TypeError", format!("expected an object, found {}", pytext::type_name(&other)))),
    }
}

/// `JSONDecoder().raw_decode(text, start)`: one value, and where it ends. Text after it
/// is allowed and leading space is not. Both positions count bytes.
pub fn raw_decode(text: &str, start: usize) -> Result<(Json, usize)> {
    let mut reader = Reader { text, at: start };
    let value = reader.value(0)?;
    Ok((value, reader.at))
}

/// Python gives up at its recursion limit. This is far below what overflows a thread here.
const DEEPEST: usize = 200;

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn fail<T>(&self, message: &str, at: usize) -> Result<T> {
        Err(failure(self.text, message, at))
    }

    fn space(&mut self) {
        self.at = space(self.text, self.at);
    }

    fn value(&mut self, depth: usize) -> Result<Json> {
        if depth > DEEPEST {
            return Err(EngineError::new("RecursionError", "maximum recursion depth exceeded"));
        }
        let words = [
            ("null", Json::Null),
            ("true", true.into()),
            ("false", false.into()),
            ("NaN", Json::Null),
            ("Infinity", Json::Null),
            ("-Infinity", Json::Null),
        ];
        match self.peek() {
            Some(b'"') => {
                self.at += 1;
                self.string().map(Json::String)
            }
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            _ => {
                for (word, value) in words {
                    if self.text[self.at..].starts_with(word) {
                        self.at += word.len();
                        return Ok(value);
                    }
                }
                self.number()
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json> {
        let mut found = Object::new();
        self.at += 1;
        self.space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(found.into());
        }
        loop {
            if self.peek() != Some(b'"') {
                return self.fail("Expecting property name enclosed in double quotes", self.at);
            }
            self.at += 1;
            let key = self.string()?;
            self.space();
            if self.peek() != Some(b':') {
                return self.fail("Expecting ':' delimiter", self.at);
            }
            self.at += 1;
            self.space();
            let value = self.value(depth + 1)?;
            found.insert(key, value);
            if self.ends(b'}', "object")? {
                return Ok(found.into());
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json> {
        let mut found = vec![];
        self.at += 1;
        self.space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(found.into());
        }
        loop {
            found.push(self.value(depth + 1)?);
            if self.ends(b']', "array")? {
                return Ok(found.into());
            }
        }
    }

    /// After a value: true at the closing bracket, false after a comma.
    fn ends(&mut self, bracket: u8, kind: &str) -> Result<bool> {
        self.space();
        if self.peek() == Some(bracket) {
            self.at += 1;
            return Ok(true);
        }
        let comma = self.at;
        if self.peek() != Some(b',') {
            return self.fail("Expecting ',' delimiter", comma);
        }
        self.at += 1;
        self.space();
        if self.peek() == Some(bracket) {
            return self.fail(&format!("Illegal trailing comma before end of {kind}"), comma);
        }
        Ok(false)
    }

    fn string(&mut self) -> Result<String> {
        let opening = self.at - 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let Some(stop) = rest.find(|c| c == '"' || c == '\\' || c < ' ') else {
                return self.fail("Unterminated string starting at", opening);
            };
            out.push_str(&rest[..stop]);
            self.at += stop;
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {}
                _ => return self.fail("Invalid control character at", self.at),
            }
            let slash = self.at;
            self.at += 2;
            out.push(match self.text.as_bytes().get(slash + 1) {
                None => return self.fail("Unterminated string starting at", opening),
                Some(b'"') => '"',
                Some(b'\\') => '\\',
                Some(b'/') => '/',
                Some(b'b') => '\u{8}',
                Some(b'f') => '\u{c}',
                Some(b'n') => '\n',
                Some(b'r') => '\r',
                Some(b't') => '\t',
                Some(b'u') => self.escaped(slash)?,
                Some(_) => return self.fail("Invalid \\escape", slash),
            });
        }
    }

    /// `\uXXXX`, joined with the next one when the two make one character.
    fn escaped(&mut self, slash: usize) -> Result<char> {
        let Some(high) = self.unit(slash) else {
            return self.fail("Invalid \\uXXXX escape", slash + 1);
        };
        self.at = slash + 6;
        if (0xd800..0xdc00).contains(&high)
            && self.text[self.at..].starts_with("\\u")
            && let Some(low @ 0xdc00..0xe000) = self.unit(self.at)
        {
            self.at += 6;
            return Ok(char::from_u32(0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)).unwrap());
        }
        Ok(char::from_u32(high).unwrap_or('\u{fffd}'))
    }

    /// The four hex digits after a `\u`, which Python wants to be followed by something.
    fn unit(&self, slash: usize) -> Option<u32> {
        let digits = self.text.as_bytes().get(slash + 2..slash + 6)?;
        let known = slash + 6 < self.text.len() && digits.iter().all(u8::is_ascii_hexdigit);
        known.then(|| digits.iter().fold(0, |sum, d| sum * 16 + (*d as char).to_digit(16).unwrap()))
    }

    fn number(&mut self) -> Result<Json> {
        let bytes = self.text.as_bytes();
        let digits = |from: usize| bytes[from.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
        let begin = self.at + usize::from(self.peek() == Some(b'-'));
        let whole = match bytes.get(begin) {
            Some(b'0') => begin + 1,
            Some(b'1'..=b'9') => begin + digits(begin),
            _ => return self.fail("Expecting value", self.at),
        };
        let mut end = whole;
        if bytes.get(end) == Some(&b'.') && digits(end + 1) > 0 {
            end += 1 + digits(end + 1);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let power = digits(end + 1 + sign);
            if power > 0 {
                end += 1 + sign + power;
            }
        }
        let text = &self.text[self.at..end];
        self.at = end;
        if end == whole {
            if let Ok(v) = text.parse::<i64>() {
                return Ok(v.into());
            }
            if let Ok(v) = text.parse::<u64>() {
                return Ok(v.into());
            }
        }
        Ok(text.parse::<f64>().unwrap().into())
    }
}

fn space(text: &str, at: usize) -> usize {
    at + text.as_bytes()[at..].iter().take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r')).count()
}

fn failure(text: &str, message: &str, at: usize) -> EngineError {
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let column = before[start..].chars().count() + 1;
    let at = before.chars().count();
    EngineError::new("JSONDecodeError", format!("{message}: line {line} column {column} (char {at})"))
}
