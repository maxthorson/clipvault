//! Python's `re` patterns, copied as they are, on top of `fancy_regex`.
//!
//! Rust reads `\w`, `\b`, `\s` and `$` a little differently, and ignores the case of
//! fewer letters. The patterns are rewritten once, so they can stay equal to the Python source.

use cv_core::pytext::{NOT_WORD, WORD};
use fancy_regex::{Regex, RegexBuilder};

pub type Captures<'t> = fancy_regex::Captures<'t, str>;

pub struct Pattern(Regex);

impl Pattern {
    pub fn matches(&self, text: &str) -> bool {
        self.0.is_match(text).expect("no backtracking limit")
    }

    pub fn find<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.0.captures(text).expect("no backtracking limit")
    }

    /// `re.findall` for a pattern without groups.
    pub fn all<'t>(&self, text: &'t str) -> Vec<&'t str> {
        self.0.find_iter(text).map(|found| found.expect("no backtracking limit").as_str()).collect()
    }

    /// `re.split` for a pattern without groups.
    pub fn split<'t>(&self, text: &'t str) -> Vec<&'t str> {
        self.0.split(text).map(|part| part.expect("no backtracking limit")).collect()
    }

    /// `re.sub`
    pub fn replace(&self, text: &str, with: &str) -> String {
        self.0.replace_all(text, fancy_regex::NoExpand(with)).into_owned()
    }

    /// `re.sub` with a function
    pub fn replace_with(&self, text: &str, with: impl Fn(&Captures<'_>) -> String) -> String {
        self.0.replace_all(text, |found: &Captures<'_>| with(found)).into_owned()
    }
}

/// Group `index`, or "" if it took no part in the match.
pub fn group<'t>(found: &Captures<'t>, index: usize) -> &'t str {
    found.get(index).map_or("", |part| part.as_str())
}

/// `re.search`
pub fn search(pattern: &str) -> Pattern {
    compile(&rewrite(pattern, false))
}

/// `re.match`
pub fn start(pattern: &str) -> Pattern {
    compile(&format!(r"\A(?:{})", rewrite(pattern, false)))
}

/// `re.fullmatch`
pub fn full(pattern: &str) -> Pattern {
    compile(&format!(r"\A(?:{})\z", rewrite(pattern, false)))
}

/// `re.search` with `re.I`
pub fn search_any_case(pattern: &str) -> Pattern {
    compile(&format!("(?i){}", rewrite(pattern, true)))
}

/// `re.fullmatch` with `re.I`
pub fn full_any_case(pattern: &str) -> Pattern {
    compile(&format!(r"(?i)\A(?:{})\z", rewrite(pattern, true)))
}

fn compile(pattern: &str) -> Pattern {
    Pattern(RegexBuilder::new(pattern).backtrack_limit(usize::MAX).build().expect("valid pattern"))
}

fn rewrite(pattern: &str, any_case: bool) -> String {
    let mut out = String::new();
    let mut inside = false; // of [brackets]
    let mut rest = pattern.chars();
    while let Some(c) = rest.next() {
        match c {
            '\\' => match (rest.next().expect("complete escape"), inside) {
                ('w', false) => out.push_str(WORD),
                ('w', true) => out.push_str(r"\p{L}\p{N}_"),
                ('W', false) => out.push_str(NOT_WORD),
                ('s', false) => out.push_str(r"[\s\x1c-\x1f]"),
                ('S', false) => out.push_str(r"[^\s\x1c-\x1f]"),
                ('b', false) => out.push_str(&format!("(?:(?<={WORD})(?!{WORD})|(?<!{WORD})(?={WORD}))")),
                ('s', true) => out.push_str(r"\s\x1c-\x1f"),
                ('W' | 'S', true) => unreachable!("not used in brackets"),
                (other, _) => out.extend(['\\', other]),
            },
            '$' if !inside => out.push_str(r"(?=\n?\z)"),
            // Python also takes the dotted capital and the dotless small letter for an i.
            'i' if any_case && !inside => out.push_str("[iİı]"),
            '[' => {
                inside = true;
                out.push(c);
            }
            ']' => {
                if any_case && out[out.rfind('[').unwrap()..].contains("a-z") {
                    out.push_str("İı");
                }
                inside = false;
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// A pattern that is compiled on first use: `re!(full, r"\d+")`
macro_rules! re {
    ($kind:ident, $pattern:expr) => {{
        static PATTERN: std::sync::LazyLock<$crate::re::Pattern> =
            std::sync::LazyLock::new(|| $crate::re::$kind($pattern));
        &*PATTERN
    }};
}
pub(crate) use re;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_python() {
        assert!(search(r"a\b").matches("a\u{301}"));
        assert!(!full(r"\w").matches("\u{301}"));
        assert!(full(r"a\sb").matches("a\u{1c}b"));
        assert!(full(r"a[,\s]b").matches("a\u{1c}b") && search(r"\s*,\s*").split("a , b,c") == ["a", "b", "c"]);
        assert!(search("a$").matches("a\n") && !search("a$").matches("a\n\n"));
        assert!(full_any_case("[a-z ]+ kill").matches("İı KıLL") && !full_any_case("[0-9]").matches("ı"));
        assert_eq!(group(&full("(a)?b").find("b").unwrap(), 1), "");
    }
}
