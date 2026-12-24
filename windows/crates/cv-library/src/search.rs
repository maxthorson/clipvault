//! `search.py`: keyword and meaning search in one ranked list.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use cv_core::pytext::{self, casefold};
use cv_core::{EmbeddingProvider, Object, Result};
use cv_rules::data::text;
use regex::Regex;

use crate::Storage;
use crate::filters::filtered;

const FILLER: &[&str] = &[
    "a", "an", "the", "this", "that", "show", "me", "find", "my", "clip", "clips", "of", "for", "in", "on", "to", "at",
    "and", "with", "then", "where", "which", "from", "it", "is",
];
const FIELDS: [&str; 9] =
    ["game", "filename", "tags", "onscreen_text", "notable", "transcript", "summary", "characters", "locations"];

/// `sum(values)` as Python adds floats since 3.12, with the lost digits carried along.
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut lost) = (0.0_f64, 0.0_f64);
    for value in values {
        let next = total + value;
        lost += if total.abs() >= value.abs() { (total - next) + value } else { (value - next) + total };
        total = next;
    }
    if lost != 0.0 && lost.is_finite() { total + lost } else { total }
}

fn cosine(left: &[f64], right: &[f64]) -> f64 {
    if left.len() != right.len() || left.is_empty() {
        return -1.0;
    }
    let numerator = sum(left.iter().zip(right).map(|(a, b)| a * b));
    let norm = |values: &[f64]| sum(values.iter().map(|value| value * value)).sqrt();
    let (left, right) = (norm(left), norm(right));
    if left != 0.0 && right != 0.0 { numerator / (left * right) } else { -1.0 }
}

fn words(text: &str) -> Vec<String> {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("a valid pattern"));
    WORDS.find_iter(&casefold(text)).map(|word| word.as_str().to_string()).collect()
}

fn has_phrase(text: &str, phrase: &str) -> bool {
    format!(" {} ", words(text).join(" ")).contains(&format!(" {phrase} "))
}

/// The clips, and a warning if only keywords could be used. Python keeps the warning in
/// `SearchService.warning`. Its default limit is 30.
pub fn search(
    storage: &Storage,
    embeddings: Option<&dyn EmbeddingProvider>,
    query: &str,
    limit: usize,
) -> Result<(Vec<Object>, String)> {
    let mut warning = String::new();
    let query = pytext::strip(query);
    let words_ = words(query);
    if words_.is_empty() || limit == 0 {
        return Ok((vec![], warning));
    }
    let phrase = words_.join(" ");
    let ends = (query.chars().next(), query.chars().next_back());
    let quoted = matches!(ends, (Some('"'), Some('"')) | (Some('“'), Some('”')));
    let exact = quoted && query.chars().count() > 1;
    if !exact && let Some(found) = filtered(storage, query, limit)? {
        return Ok((found, warning));
    }
    let mut terms: Vec<&str> = pytext::unique(words_.iter().map(String::as_str).filter(|word| !FILLER.contains(word)));
    if terms.is_empty() {
        terms = words_.iter().map(String::as_str).collect();
    }
    // Quoted phrases are literal, including common words in spoken dialogue.
    let wanted = if exact { phrase.clone() } else { terms[..terms.len().min(48)].join(" ") };
    let hits = storage.fts_search(&wanted, limit.max(100) as i64, exact)?;
    let id = |row: &Object| row["id"].as_i64().unwrap_or_default();
    let lexical: HashMap<i64, usize> = hits.iter().enumerate().map(|(rank, row)| (id(row), rank)).collect();
    let mut nearest: Vec<(i64, f64)> = vec![];
    if let Some(provider) = embeddings.filter(|_| !exact) {
        match provider.embed(&[query.to_string()]) {
            Ok(batch) => {
                let vector = batch.vectors.first().map_or(&[][..], Vec::as_slice);
                nearest =
                    storage.embeddings()?.into_iter().map(|(clip, other)| (clip, cosine(vector, &other))).collect();
            }
            // Keep the full-text index usable on machines without a fitting graphics card.
            Err(error) if ["ImportError", "RuntimeError", "OSError", "ValueError"].iter().any(|c| error.is(c)) => {
                warning = format!("Keyword search only. {}", error.message);
            }
            Err(error) => return Err(error),
        }
    }
    let similarities: HashMap<i64, f64> = nearest.iter().copied().collect();
    // A nearest neighbour always exists, even for nonsense. Require strong
    // independent evidence before adding a semantic-only match.
    let mut extra: Vec<i64> = vec![];
    if terms.len() > 1 {
        let least = if terms.len() == 2 { 0.66 } else { 0.60 };
        nearest.sort_by(|a, b| b.1.total_cmp(&a.1));
        let near = nearest.iter().filter(|(clip, score)| !lexical.contains_key(clip) && *score >= least);
        extra = near.map(|(clip, _)| *clip).take(limit.max(50)).collect();
    }
    let mut results: Vec<(f64, Object)> = vec![];
    for mut row in hits.into_iter().chain(storage.clips_by_ids(&extra)?) {
        let key = id(&row);
        let sources = FIELDS.map(|field| text(&row, field));
        let tokens: HashSet<String> = words(&sources.join(" ")).into_iter().collect();
        let coverage = terms.iter().filter(|term| tokens.contains(**term)).count() as f64 / terms.len() as f64;
        let spoken = has_phrase(text(&row, "transcript"), &phrase);
        let literal = spoken || sources.iter().any(|field| has_phrase(field, &phrase));
        if exact && !literal {
            continue;
        }
        let similarity = similarities.get(&key).copied();
        if !literal && terms.len() > 1 && coverage < 0.5 && similarity.is_some_and(|score| score < 0.56) {
            continue;
        }
        let mut score = 0.0;
        let mut matched = vec![];
        if let Some(rank) = lexical.get(&key) {
            matched.push("keyword");
            score += 0.18 / (1.0 + *rank as f64 / 8.0) + 0.11 * coverage;
            if literal {
                score += if spoken && words_.len() > 1 { 0.5 } else { 0.35 };
            }
        }
        if let Some(similarity) = similarity {
            matched.push("semantic");
            score += 3.0 * (similarity - 0.49).max(0.0);
        }
        // Prefer explicit UI labels and confirmed event tags over incidental words.
        let evidence = ["notable", "tags", "onscreen_text"].map(|field| text(&row, field)).join(" ");
        let evidence: HashSet<String> = words(&evidence).into_iter().collect();
        score += 0.08 * terms.iter().filter(|term| evidence.contains(**term)).count() as f64;
        row.insert("search_score".into(), score.into());
        row.insert("matched_by".into(), matched.into());
        row.insert("matched_speech".into(), spoken.into());
        results.push((score, row));
    }
    results.sort_by(|a, b| b.0.total_cmp(&a.0));
    let found = storage.with_highlights(results.into_iter().take(limit).map(|(_, row)| row).collect())?;
    Ok((found, warning))
}
