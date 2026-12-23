//! `synthesis.py`: joins the evidence of a clip into what the library stores.

use cv_core::{ClipEvidence, Object};

pub const VISION_PROMPT_VERSION: &str = "game-hud-v7";
pub const VISION_PROMPT: &str = r#"Read the game interface in these ordered frames, not the game world.
Return only compact JSON with exactly these keys in this order:
{"game":"","onscreen_text":[],"locations":[],"notable":[],"scene":"","action":"","characters":[],"tags":[]}
Transcribe exact HUD announcements and results in onscreen_text. In locations include
only a printed map title, never a callout. Use this game's own HUD conventions to
distinguish the recording player's awards from global announcements. In notable,
label a personal award only as "kill|EXACT TEXT", "death|EXACT TEXT", "ace|EXACT TEXT",
"clutch|EXACT TEXT" or "goal|EXACT TEXT" with the exact first-person banner. Never
label a replay, spectator view, chat or feed. When unsure leave notable empty. Don't describe movement,
people, objects, or scenery. Do not infer kills from action, an assist or a death screen.
Do not count kills from a scoreboard or attribute another player's actions to the viewer.
Ignore chat, usernames, performance stats and repeated text. Keep unused fields empty.
Use at most six phrases of at most six words. Omit anything unclear."#;

/// The game a file name starts with, or "Unknown".
pub fn game_from_filename(filename: &str) -> String {
    todo!()
}

pub fn synthesize(
    filename: &str,
    evidence: &ClipEvidence,
    transcript: &str,
    duration: f64,
    thumbnail: &str,
    governed_tags: Option<&[String]>,
) -> Object {
    todo!()
}

/// Combines the parts of a clip in order.
pub fn merge_clip_evidence(parts: &[ClipEvidence]) -> ClipEvidence {
    todo!()
}
