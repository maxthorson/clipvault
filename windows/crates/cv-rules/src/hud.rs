//! `hud.py`: turns what was read from the frames into events and facts.

use cv_core::pytext::Counter;
use cv_core::{ClipEvidence, Json, Object, Sample};

/// Part of the stored result's version. It changes whenever the answers may.
pub const VERSION: &str = "hud-9";

/// (announcement, pattern for the whole normalized line). Search uses the names too.
pub const BANNERS: &[(&str, &str)] = &[
    ("ace", "(?:you scored an |flawless )?ace"),
    ("penta kill", "penta ?kill"),
    ("team ace", "team ace"),
    ("clutch", "clutch(?: victory)?|you clutched"),
    (
        "kill",
        r"you (?:killed|eliminated|have slain(?: an enemy)?)(?: [\w-]{2,24})?|eliminated (?!(?:[b8e]y?|sy|bv)\b)[\w-]{2,24}",
    ),
    ("double kill", "double kill|doublekill|double elim(?:ination)?"),
    ("triple kill", "triple kill|triplekill|triple elim(?:ination)?"),
    ("quad kill", "quad(?:ra)? ?kill|quad elim(?:ination)?"),
    ("team wipe", "enemy team wiped"),
    ("victory", "victory(?: royale)?|(?:round |match )?won|you win|winner winner chicken dinner"),
    ("defeat", "defeat|(?:round |match )?lost|you lose"),
    ("death", r"(?:you (?:died|were eliminated|have been slain|were killed)|killed by|eliminated by)(?: [\w-]{2,24})?"),
    ("match point", "match point"),
    ("quick match", "quick match[ -]+(?:convergence|convoy|domination|conquest|clash|resource rumble)"),
    ("timed challenge", "timed challenge|time trial"),
    ("first place", "finished 1(?:st)?|1st place|first place"),
    ("finish", r"finished (?:[2-9]|[1-9]\d)(?:st|nd|rd|th)?|race complete"),
    ("personal best", "personal best|new personal best|new best time"),
    ("drift", r"(?:great |awesome |ultimate )?drift(?: \d+)?"),
    ("near miss", r"(?:great |awesome |ultimate )?near miss(?: \d+)?"),
    ("goal", r"(?:you scored|goal)(?: \d+)?"),
    ("save", r"(?:epic )?save \d+"),
    ("assist", r"assist \d+|you assisted(?: [\w-]{2,24})?"),
    ("advancement", "advancement made"),
    ("achievement", "achievement unlocked"),
    ("level up", "level up|levelled up"),
    ("objective captured", "objective captured|point captured"),
    ("buy phase", "buy phase|press b to buy|p?repare to (?:attack|defend)(?: [a-c])?"),
    ("spike planted", "spike planted"),
    ("spike defused", "spike defused"),
    ("bomb planted", "(?:the )?bomb (?:has been )?planted"),
    ("bomb defused", "(?:the )?bomb (?:has been )?defused"),
    ("match replay", "match replay"),
    ("overtime", "overtime"),
    ("round start", "round start"),
    ("respawn", r"respawning|respawn in \d+"),
    ("knockdown", r"(?:knocked down|knockdown)(?: [\w-]{2,24})?"),
];

pub fn normalize(text: &str) -> String {
    todo!()
}

/// The announcement a line is, tried in the order of `BANNERS`.
pub fn classify(text: &str) -> Option<&'static str> {
    todo!()
}

/// `_award`: the award a line in capitals announces, or "".
pub fn award(raw: &str) -> &'static str {
    todo!()
}

/// All of a clip's facts. Without `callouts` they are counted from the samples, as when
/// a stored result is read again. Python's default interval is 3.
pub fn analyze(
    samples: &[Sample],
    game: &str,
    callouts: Option<&Counter<String>>,
    segments: &[ClipEvidence],
    interval: f64,
) -> Object {
    todo!()
}

/// Every distinct line once, with the samples that showed it.
pub fn pack(samples: &[Sample]) -> Json {
    todo!()
}

/// The samples of a stored result. Python's default interval is 0.5.
pub fn unpack(raw: &Object, interval: f64) -> Vec<Sample> {
    todo!()
}

/// Adds announcements that the frames and the vision model agree on.
pub fn corroborate(hud: &Object, segments: &[ClipEvidence], seconds_per_segment: f64) -> Object {
    todo!()
}

/// Adds the title, events, map and tags to the synthesis result.
pub fn describe(metadata: &Object, game: &str, recording: &Object, hud: &Object, duration: f64) -> Object {
    todo!()
}

#[cfg(test)]
mod tests {
    #[test]
    fn patterns_compile() {
        for (name, pattern) in super::BANNERS {
            assert!(fancy_regex::Regex::new(&format!("^(?:{pattern})$")).is_ok(), "{name}");
        }
    }
}
