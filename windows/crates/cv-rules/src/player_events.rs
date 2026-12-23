//! `player_events.py`, without the parts that look at pictures.

use cv_core::{Json, Sample};

/// `alike`: difflib's ratio.
pub use cv_core::pytext::ratio as alike;

/// Awards that need an owner.
pub const AWARDS: &[&str] = &["ace", "clutch"];
/// Valorant agents.
pub const AGENTS: &[&str] = &[
    "Astra",
    "Breach",
    "Brimstone",
    "Chamber",
    "Clove",
    "Cypher",
    "Deadlock",
    "Fade",
    "Gekko",
    "Harbor",
    "Iso",
    "Jett",
    "KAY/O",
    "Killjoy",
    "Miks",
    "Neon",
    "Omen",
    "Phoenix",
    "Raze",
    "Reyna",
    "Sage",
    "Skye",
    "Sova",
    "Tejo",
    "Veto",
    "Viper",
    "Vyse",
    "Waylay",
    "Yoru",
];
/// Minecraft mobs that can kill.
pub const MOBS: &[&str] = &[
    "Blaze",
    "Bogged",
    "Breeze",
    "Cave Spider",
    "Creaking",
    "Creeper",
    "Drowned",
    "Elder Guardian",
    "Ender Dragon",
    "Enderman",
    "Endermite",
    "Evoker",
    "Ghast",
    "Guardian",
    "Hoglin",
    "Husk",
    "Iron Golem",
    "Magma Cube",
    "Phantom",
    "Piglin",
    "Piglin Brute",
    "Pillager",
    "Ravager",
    "Shulker",
    "Silverfish",
    "Skeleton",
    "Slime",
    "Spider",
    "Stray",
    "Vex",
    "Vindicator",
    "Warden",
    "Witch",
    "Wither",
    "Wither Skeleton",
    "Wolf",
    "Zoglin",
    "Zombie",
    "Zombie Villager",
    "Zombified Piglin",
];
/// Minecraft deaths without a killer.
pub const FALLS: &[&str] = &[
    "fell from a high place",
    "hit the ground too hard",
    "fell out of the world",
    "tried to swim in lava",
    "burned to death",
    "went up in flames",
    "drowned",
    "starved to death",
    "suffocated in a wall",
    "froze to death",
    "withered away",
    "was pricked to death",
    "was struck by lightning",
    "discovered the floor was lava",
    "experienced kinetic energy",
    "was squashed by a falling anvil",
];

/// The one name an OCR reading is close to, or "". Python's default minimum is 0.8.
pub fn closest<'a>(text: &str, names: &[&'a str], minimum: f64) -> &'a str {
    todo!()
}

/// Whether an OCR line holds a name.
pub fn named(name: &str, text: &str) -> bool {
    todo!()
}

/// A name of one word, or "".
pub fn clean_name(text: &str) -> String {
    todo!()
}

/// The cause on a Minecraft death screen: None without the heading, "" if it cannot be read.
pub fn minecraft_death(lines: &[String]) -> Option<String> {
    todo!()
}

/// Valorant kills and deaths. `cv_vision::hud::collect` reads names around the deaths.
pub fn transitions(samples: &[Sample]) -> Vec<Json> {
    todo!()
}

/// Samples in which a kill row without a medal begins.
pub fn unproven(samples: &[Sample]) -> Vec<usize> {
    todo!()
}
