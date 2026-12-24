//! The tolerant reader of `providers/mlx.py` for what a vision model writes.

use cv_core::{ClipEvidence, EngineError, Json, Object, Result, pyjson, pytext};

/// Reads a model's answer, repairing one that was cut off. ValueError if it holds no object.
pub fn parse_evidence(raw: &str) -> Result<ClipEvidence> {
    let parsed = json_object(raw)?;
    let words = |key: &str| clean_list(parsed.get(key));
    let sentence = |key: &str| match parsed.get(key) {
        Some(Json::Array(_)) => words(key).join(", "),
        Some(value) if pytext::truthy(value) => pytext::str(value),
        _ => String::new(),
    };
    Ok(ClipEvidence {
        game: parsed.get("game").map_or("Unknown".into(), pytext::str),
        scene: sentence("scene"),
        action: sentence("action"),
        characters: words("characters"),
        locations: words("locations"),
        onscreen_text: words("onscreen_text"),
        notable: words("notable"),
        tags: words("tags"),
        raw: raw.into(),
    })
}

fn clean_list(value: Option<&Json>) -> Vec<String> {
    let items: Vec<String> = match value {
        Some(Json::String(text)) => text.split(',').map(String::from).collect(),
        Some(Json::Array(items)) => items.iter().map(pytext::str).collect(),
        _ => vec![],
    };
    let items = items.iter().map(|item| pytext::strip(item).to_string()).filter(|item| !item.is_empty());
    pytext::unique(items)
}

/// Accepts plain JSON or the fenced JSON that chat-tuned models may return.
fn json_object(text: &str) -> Result<Object> {
    let mut candidate = pytext::strip(text);
    if candidate.starts_with("```") {
        candidate = candidate.split_once('\n').map_or(candidate, |(_, rest)| rest);
        candidate = pytext::strip(candidate.rsplit_once("```").map_or(candidate, |(before, _)| before));
    }
    for (start, _) in candidate.match_indices('{') {
        if let Ok((Json::Object(found), _)) = pyjson::raw_decode(candidate, start) {
            return Ok(found);
        }
        // If generation hit its token limit inside the final field, keep only the complete
        // top-level fields. This cannot invent data. Do this before looking further in, where
        // a nested object would pass for the whole answer.
        for boundary in boundaries(candidate, start).into_iter().rev() {
            let complete = format!("{}}}", pytext::rstrip(&candidate[start..boundary]));
            if let Ok(Json::Object(found)) = pyjson::loads(&complete) {
                return Ok(found);
            }
        }
    }
    Err(EngineError::value("vision model did not return a valid JSON object"))
}

/// The commas between fields of the object that begins at `start`.
fn boundaries(text: &str, start: usize) -> Vec<usize> {
    let (mut open, mut found) = (vec![], vec![]);
    let (mut in_string, mut escaped) = (false, false);
    for (at, byte) in text.bytes().enumerate().skip(start) {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => open.push(byte),
            b']' | b'}' => {
                if open.last() != Some(if byte == b']' { &b'[' } else { &b'{' }) {
                    break;
                }
                open.pop();
            }
            b',' if open == *b"{" => found.push(at),
            _ => {}
        }
    }
    found
}
