//! `game_names.py`: how games are written: spellings, series, words that are not titles, and what games print.
//!
//! The printed phrases come from general knowledge of these games, not from checked
//! footage. They never name a game alone. They only support a title that the vision
//! model gave, so a wrong phrase cannot invent a game.

use std::collections::BTreeSet;

use cv_core::pytext::{self, casefold};
use indexmap::IndexMap;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::games;
use crate::re::{Pattern, re};

/// Other names for one game. Keys are in the form `games::key` returns.
pub const ALIASES: &[(&str, &str)] = &[
    ("cs2", "Counter-Strike 2"),
    ("csgo", "Counter-Strike Global Offensive"),
    ("ow2", "Overwatch 2"),
    ("cs 2", "Counter-Strike 2"),
    ("counterstrike 2", "Counter-Strike 2"),
    ("cs go", "Counter-Strike Global Offensive"),
    ("counter strike global offensive", "Counter-Strike Global Offensive"),
    ("counter strike source 2", "Counter-Strike 2"),
    ("valorant win64 shipping", "Valorant"),
    ("fortniteclient win64 shipping", "Fortnite"),
    ("fortnite br", "Fortnite"),
    ("marvel win64 shipping", "Marvel Rivals"),
    ("r5apex", "Apex Legends"),
    ("r5apex dx12", "Apex Legends"),
    ("overwatch2", "Overwatch 2"),
    ("rocketleague", "Rocket League"),
    ("leagueclient", "League of Legends"),
    ("league of legends tm client", "League of Legends"),
    ("dota2", "Dota 2"),
    ("rainbowsix", "Rainbow Six Siege"),
    ("rainbowsix vulkan", "Rainbow Six Siege"),
    ("r6", "Rainbow Six Siege"),
    ("r6 siege", "Rainbow Six Siege"),
    ("r6s", "Rainbow Six Siege"),
    ("rainbow 6 siege", "Rainbow Six Siege"),
    ("tom clancy s rainbow six siege", "Rainbow Six Siege"),
    ("tom clancys rainbow six siege", "Rainbow Six Siege"),
    ("gta5", "GTA V"),
    ("gta 5", "GTA V"),
    ("gta online", "GTA V"),
    ("grand theft auto v", "GTA V"),
    ("grand theft auto 5", "GTA V"),
    ("grand theft auto online", "GTA V"),
    ("tslgame", "PUBG"),
    ("pubg battlegrounds", "PUBG"),
    ("playerunknown s battlegrounds", "PUBG"),
    ("playerunknowns battlegrounds", "PUBG"),
    ("robloxplayerbeta", "Roblox"),
    ("eldenring", "Elden Ring"),
    ("deadbydaylight win64 shipping", "Dead By Daylight"),
    ("rustclient", "Rust"),
];

/// Widely played games. They tell a title from other words in a file name, in an answer
/// and on the screen. The list is general knowledge, and any game can be named without it.
#[rustfmt::skip]
pub const TITLES: &[&str] = &[
    "Age of Empires II", "Age of Empires IV", "Alan Wake 2", "Among Us", "Animal Crossing New Horizons",
    "Apex Legends", "ARC Raiders", "ARK Survival Ascended", "ARK Survival Evolved", "Arma 3", "Arma Reforger",
    "Assetto Corsa Competizione", "Astroneer", "Baldur's Gate 3", "Balatro", "Battlefield 1", "Battlefield 2042",
    "Battlefield 6", "Beat Saber", "BeamNG.drive", "Black Desert", "Black Myth Wukong", "Bloodborne", "Bloons TD 6",
    "Borderlands 3", "Borderlands 4", "Brawl Stars", "Brawlhalla", "Call of Duty Black Ops 6",
    "Call of Duty Modern Warfare II", "Call of Duty Modern Warfare III", "Call of Duty Warzone", "Celeste",
    "Chained Together", "Cities Skylines", "Cities Skylines II", "Clair Obscur Expedition 33", "Clash Royale",
    "Clone Hero", "Content Warning", "Cuphead", "Cyberpunk 2077", "Dark Souls III", "Dark Souls Remastered", "DayZ",
    "Dead by Daylight", "Dead Cells", "Deep Rock Galactic", "Destiny 2", "Deadlock", "Diablo IV", "Dying Light 2",
    "Dragon's Dogma 2", "EA Sports FC 25", "EA Sports FC 26", "Elden Ring", "Elden Ring Nightreign", "Enshrouded",
    "Escape from Tarkov", "Escape the Backrooms", "Euro Truck Simulator 2", "Factorio", "Fall Guys", "Fallout 4",
    "Fallout 76", "Farming Simulator 25", "Final Fantasy XIV", "Five Nights at Freddy's", "Forza Horizon 4",
    "Forza Horizon 5", "Forza Horizon 6", "Garry's Mod", "Genshin Impact", "Geometry Dash", "Ghost of Tsushima",
    "God of War", "Golf It", "Golf With Your Friends", "Gorilla Tag", "Grounded", "Guilty Gear Strive",
    "Guild Wars 2", "Hades", "Hades II", "Half-Life 2", "Halo Infinite", "Hearthstone", "Heartopia", "Helldivers 2",
    "Hogwarts Legacy", "Hollow Knight", "Hollow Knight Silksong", "Honkai Star Rail", "Human Fall Flat",
    "Hunt Showdown", "It Takes Two", "Jackbox Party Pack", "Just Cause 3", "Kingdom Come Deliverance II",
    "League of Legends", "Left 4 Dead 2", "Lethal Company", "Liar's Bar", "Lies of P", "Lost Ark", "Madden NFL 25",
    "Marathon", "Mario Kart 8 Deluxe", "Mario Kart World", "Marvel's Spider-Man", "Minecraft Dungeons",
    "Monster Hunter Wilds", "Monster Hunter World", "Mordhau", "Mortal Kombat 1", "NBA 2K25", "NBA 2K26",
    "No Man's Sky", "Once Human", "Osu", "Outer Wilds", "Overcooked 2", "Palworld", "Path of Exile",
    "Path of Exile 2", "Payday 2", "Payday 3", "Phasmophobia", "Planet Coaster 2", "Planet Zoo", "Plate Up",
    "Portal 2", "Project Zomboid", "R.E.P.O.", "Raft", "Ready or Not", "Red Dead Redemption 2", "Rematch",
    "Resident Evil 4", "Risk of Rain 2", "Roblox", "RuneScape", "Rust", "Satisfactory", "Schedule I",
    "Sea of Thieves", "Sekiro Shadows Die Twice", "Skate", "Skyrim", "Slay the Spire", "Smash Bros Ultimate",
    "Split Fiction", "Splatoon 3", "Splitgate 2", "Squad", "Star Citizen", "Star Wars Battlefront II",
    "Star Wars Jedi Survivor", "Stardew Valley", "Starfield", "Street Fighter 6", "Stumble Guys", "Subnautica",
    "Subnautica Below Zero", "Super Smash Bros Ultimate", "Supermarket Together", "Team Fortress 2", "Tekken 8",
    "Terraria", "The Binding of Isaac", "The Crew Motorfest", "The Finals", "The Forest", "The Last of Us",
    "The Sims 4", "The Witcher 3", "Titanfall 2", "Total War Warhammer III", "Trackmania", "Ultrakill", "Undertale",
    "Unturned", "V Rising", "Valheim", "VRChat", "War Thunder", "Warframe", "Warhammer 40000 Space Marine 2",
    "Wobbly Life", "World of Tanks", "World of Warcraft", "World of Warships", "Wuthering Waves", "XDefiant",
    "Zenless Zone Zero", "7 Days to Die",
];

/// A title made only of these words describes a kind of game or a screen.
const GENERIC: &[&str] = &[
    "2d",
    "3d",
    "a",
    "action",
    "adventure",
    "an",
    "and",
    "animation",
    "anime",
    "app",
    "application",
    "arena",
    "battle",
    "black",
    "blank",
    "browser",
    "camera",
    "cartoon",
    "casual",
    "clip",
    "co",
    "computer",
    "custom",
    "desktop",
    "fighting",
    "film",
    "first",
    "footage",
    "fps",
    "frame",
    "frames",
    "game",
    "gameplay",
    "games",
    "gaming",
    "generic",
    "hero",
    "horror",
    "hud",
    "image",
    "images",
    "in",
    "indie",
    "interface",
    "life",
    "live",
    "loading",
    "lobby",
    "main",
    "menu",
    "mmo",
    "mmorpg",
    "moba",
    "modded",
    "movie",
    "multiplayer",
    "of",
    "online",
    "op",
    "open",
    "overlay",
    "page",
    "party",
    "pc",
    "person",
    "platformer",
    "player",
    "presentation",
    "puzzle",
    "racing",
    "real",
    "royale",
    "rpg",
    "rts",
    "sandbox",
    "screen",
    "screenshot",
    "shooter",
    "show",
    "simulation",
    "simulator",
    "single",
    "singleplayer",
    "slideshow",
    "software",
    "sports",
    "strategy",
    "stream",
    "streaming",
    "survival",
    "tactical",
    "the",
    "third",
    "title",
    "tps",
    "tv",
    "ui",
    "unknown",
    "unnamed",
    "untitled",
    "video",
    "videogame",
    "vlog",
    "web",
    "webcam",
    "website",
    "windows",
    "with",
    "world",
];
const APPS: &[&str] = &[
    "adobe photoshop",
    "adobe premiere pro",
    "battle net",
    "blender",
    "chrome",
    "davinci resolve",
    "discord",
    "epic games",
    "epic games launcher",
    "epic games store",
    "facebook",
    "file explorer",
    "finder",
    "firefox",
    "geforce experience",
    "google chrome",
    "instagram",
    "macos",
    "medal",
    "medal tv",
    "microsoft edge",
    "microsoft excel",
    "microsoft powerpoint",
    "microsoft teams",
    "microsoft windows",
    "microsoft word",
    "mozilla firefox",
    "netflix",
    "nvidia app",
    "obs",
    "obs studio",
    "opera gx",
    "outplayed",
    "photoshop",
    "reddit",
    "riot client",
    "safari",
    "slack",
    "spotify",
    "steam",
    "steam store",
    "steelseries gg",
    "steelseries moments",
    "tiktok",
    "twitch",
    "twitter",
    "unity editor",
    "unreal editor",
    "visual studio",
    "visual studio code",
    "vlc",
    "vlc media player",
    "windows 10",
    "windows 11",
    "windows explorer",
    "xbox app",
    "youtube",
    "zoom",
];
/// Games of one series look alike, so answers that name different ones agree on the series.
pub const SERIES: &[(&str, &str)] = &[
    ("counter strike", "Counter-Strike"),
    ("forza horizon", "Forza Horizon"),
    ("forza motorsport", "Forza Motorsport"),
    ("call of duty", "Call of Duty"),
    ("battlefield", "Battlefield"),
    ("halo", "Halo"),
    ("far cry", "Far Cry"),
    ("assassins creed", "Assassin's Creed"),
    ("final fantasy", "Final Fantasy"),
    ("resident evil", "Resident Evil"),
    ("legend of zelda", "The Legend Of Zelda"),
    ("need for speed", "Need For Speed"),
    ("pokemon", "Pokemon"),
    ("monster hunter", "Monster Hunter"),
    ("elder scrolls", "The Elder Scrolls"),
    ("nba 2k", "NBA 2K"),
    ("fifa", "FIFA"),
    ("ea sports fc", "EA Sports FC"),
    ("f1", "F1"),
    ("madden nfl", "Madden NFL"),
    ("mario kart", "Mario Kart"),
    ("assetto corsa", "Assetto Corsa"),
    ("gran turismo", "Gran Turismo"),
    ("farming simulator", "Farming Simulator"),
    ("mortal kombat", "Mortal Kombat"),
    ("red dead redemption", "Red Dead Redemption"),
    ("fortnite", "Fortnite"),
];
/// Notices and labels that belong to one game. Shared words such as VICTORY are left out.
pub const PHRASES: &[(&str, &[&str])] = &[
    (
        "Valorant",
        &["spike planted", "spike defused", "spike carrier", "spike rush", "plant the spike", "defuse the spike"],
    ),
    ("Counter-Strike 2", &["counter terrorists win", "the bomb has been planted", "the bomb has been defused"]),
    ("Fortnite", &["victory royale", "storm eye shrinking", "storm eye forming", "battle bus launching", "v bucks"]),
    ("Overwatch", &["play of the game", "assemble your heroes"]),
    ("Marvel Rivals", &["team up abilities", "chrono tokens"]),
    ("Apex Legends", &["apex champions", "champion squad"]),
    ("Rainbow Six Siege", &["defuser planted", "plant the defuser", "defuser deactivated"]),
    ("PUBG", &["winner winner chicken dinner"]),
    ("Call of Duty", &["ricochet anti cheat", "loadout drop", "welcome to the gulag"]),
    ("League of Legends", &["minions will spawn", "minions have spawned", "welcome to summoners rift"]),
    ("Dota 2", &["radiant victory", "dire victory", "roshan has fallen"]),
    ("Rocket League", &["epic save", "aerial goal", "bicycle hit", "turtle goal", "clear ball"]),
    ("Minecraft", &["has made the advancement", "targeted block"]),
    ("Among Us", &["impostor among us", "impostors among us", "emergency meeting", "dead body reported"]),
    ("Destiny 2", &["guardian down"]),
    ("Elden Ring", &["great enemy felled", "lost grace discovered", "site of grace"]),
    ("Lethal Company", &["profit quota"]),
    ("Phasmophobia", &["emf reader", "ghost orb"]),
    ("GTA V", &["los santos"]),
    ("Forza Horizon", &["horizon festival", "forzavista"]),
];
/// Single words that are hardly printed for another reason. "Control" or "Peak" would be.
const DISTINCT: &[&str] = &[
    "astroneer",
    "balatro",
    "bloodborne",
    "cuphead",
    "dayz",
    "factorio",
    "fortnite",
    "hades",
    "minecraft",
    "overwatch",
    "palworld",
    "phasmophobia",
    "pubg",
    "roblox",
    "runescape",
    "satisfactory",
    "sekiro",
    "skyrim",
    "subnautica",
    "terraria",
    "valorant",
    "warframe",
];
const ROMAN: &[&str] =
    &["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv", "xv", "xvi"];

/// What a vision model answers instead of a title.
fn unsure() -> &'static Pattern {
    re!(
        search_any_case,
        concat!(
            r"^\W*(?:unknown|unclear|unidentif\w+|undetermined|ambiguous|indeterminate|unspecified|none|n/?a\b|null|nothing",
            r"|no (?:video )?(?:game|title|clear|visible|specific|identifiable)|not (?:enough|sure|clear|visible|identif\w+|a ",
            r"|applicable|determin\w+|specified|possible|shown|provided)|cannot|can't|could not|unable|insufficient",
            r"|possibly|probably|maybe|perhaps|likely|appears|seems|looks like|similar to|some )\b"
        )
    )
}

fn edition() -> &'static Pattern {
    re!(
        search_any_case,
        concat!(
            r"(?:[\s:,–-]+(?:(?:the )?(?:definitive|deluxe|special|enhanced|complete|legendary|anniversary|standard|ultimate",
            r"|gold|premium|collector'?s|(?:the )?game of the year|goty|java|bedrock|windows 10|console|pc) edition",
            r"|game of the year|goty|remastered|early access|(?:open |closed )?beta|playtest|demo|battle royale|zero build",
            r"|(?:season|chapter|episode|act) \d+|video ?game|pc|gameplay))+\s*$"
        )
    )
}

/// A desktop or a web page can show the name of any game.
fn desktop_text() -> &'static Pattern {
    re!(
        search_any_case,
        concat!(
            r"google chrome|microsoft edge|mozilla|recycle bin|type here to search|add to cart|wishlist|subscribe|watch later",
            r"|file edit|file explorer|bookmarks|task manager|https?:|www ?\.|\.com\b|recommended for you|community hub"
        )
    )
}

fn plain(name: &str) -> String {
    let text = re!(search_any_case, r"[™®©]|\((?:tm|r|c)\)").replace(name, "");
    let text: String = text.nfkd().filter(|c| !combining(*c)).collect();
    let text = casefold(&text).replace('&', " and ").replace(['\'', '’', '`'], "");
    games::plain(&text)
}

/// `unicodedata.combining`, which leaves out marks of class 0.
fn combining(c: char) -> bool {
    is_combining_mark(c) && unicode_normalization::char::canonical_combining_class(c) != 0
}

/// The words of a title without accents, marks, articles and number styles.
pub fn words(name: &str) -> Vec<String> {
    let found = plain(name);
    let mut found: Vec<&str> = found.split(' ').filter(|word| !word.is_empty()).collect();
    if found.len() > 1 && found[0] == "the" {
        found.remove(0);
    }
    let number = |(i, word): (usize, &str)| match ROMAN.iter().position(|roman| *roman == word) {
        Some(n) if i > 0 => (n + 2).to_string(),
        _ => word.into(),
    };
    found.into_iter().enumerate().map(number).collect()
}

pub fn spelling(name: &str) -> String {
    words(name).join(" ")
}

/// The series a title belongs to, and which of its games it names, if it says so.
pub fn series(name: &str) -> (String, String) {
    let text = spelling(name);
    if let Some((base, _)) = SERIES.iter().find(|(base, _)| games::named(&text, base)) {
        return (base.to_string(), text[base.len()..].trim().into());
    }
    match text.rsplit_once(' ') {
        Some((base, last)) if last.len() <= 4 && last.bytes().all(|b| b.is_ascii_digit()) => (base.into(), last.into()),
        _ => (text, String::new()),
    }
}

fn series_of(name: &str) -> String {
    series(name).0
}

/// The series' own title for a spelling, or "".
pub fn series_title(spelling: &str) -> &'static str {
    SERIES.iter().find(|(base, _)| *base == spelling).map_or("", |(_, title)| title)
}

pub fn alike(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && spelling(a) == spelling(b)
}

/// The one title in a vision answer as written, or "". A hedge or a genre is not a title.
pub fn single(answer: &str, known: &[String]) -> String {
    let text = re!(search, r"\([^()]*\)|[™®©]").replace(answer, " ");
    let mut text = pytext::squeeze(text.trim_matches([' ', '\t', '\n', '"', '\'', '[', ']', '{', '}', '.']));
    if text.is_empty() || unsure().matches(&text) {
        return String::new();
    }
    // Some titles hold "or" and commas. They only list several games if one part is a known game.
    for (divider, sure) in [(re!(search, r"\s*[/|]\s*"), true), (re!(search, r"\s+or\s+|\s*,\s*"), false)] {
        let mut parts: IndexMap<String, &str> = IndexMap::new();
        for part in divider.split(&text) {
            let key = spelling(part);
            if !key.is_empty() {
                parts.insert(key, part);
            }
        }
        if parts.len() > 1 && (sure || parts.keys().any(|part| known.iter().any(|name| alike(part, name)))) {
            return String::new();
        }
        if let (1, Some(part)) = (parts.len(), parts.values().next()) {
            text = part.to_string();
        }
    }
    if APPS.contains(&spelling(&text).as_str()) || words(&text).iter().all(|word| GENERIC.contains(&word.as_str())) {
        return String::new();
    }
    re!(search, r"\s+[–—-]\s+").replace(&text, ": ")
}

pub fn without_edition(text: &str) -> String {
    pytext::strip(&edition().replace(text, "")).into()
}

/// What several answers agree on.
#[derive(Debug, Default, PartialEq)]
pub struct Agreement {
    /// The leading title, or "".
    pub title: String,
    pub count: usize,
    /// Votes for other games.
    pub others: usize,
    /// Whether it is one game, not only one series.
    pub one: bool,
}

/// Different games of one series count together, but only the series is named then.
pub fn agree(votes: &[String]) -> Agreement {
    let mut groups: IndexMap<String, Vec<&String>> = IndexMap::new();
    for title in votes {
        groups.entry(series_of(title)).or_default().push(title);
    }
    let mut ranked: Vec<_> = groups.into_iter().collect();
    ranked.sort_by_key(|(_, group)| std::cmp::Reverse(group.len()));
    let undecided = ranked.len() > 1 && ranked[0].1.len() == ranked[1].1.len();
    let Some((base, group)) = ranked.into_iter().next().filter(|_| !undecided) else {
        return Agreement { others: votes.len(), ..Agreement::default() };
    };
    let (count, others) = (group.len(), votes.len() - group.len());
    let mut counts: IndexMap<String, Vec<&String>> = IndexMap::new();
    for title in &group {
        counts.entry(spelling(title)).or_default().push(title);
    }
    let mut best: Vec<_> = counts.values().collect();
    best.sort_by_key(|same| std::cmp::Reverse(same.len()));
    if best.len() == 1 || (best[0].len() > 1 && best[0].len() > best[1].len()) {
        return Agreement { title: best[0][0].clone(), count, others, one: true };
    }
    let title = match (counts.get(&base), series_title(&base)) {
        (Some(bare), _) => bare[0].clone(),
        (None, "") => {
            let first = group[0].rsplit_once(' ').map_or(group[0].as_str(), |(before, _)| before);
            first.trim_end_matches([' ', ':']).into()
        }
        (None, title) => title.into(),
    };
    let one = counts.keys().filter(|text| **text != base).count() < 2;
    Agreement { title, count, others, one }
}

/// Whether a title on screen is unlikely to be ordinary words.
pub fn distinct(title: &str) -> bool {
    match &words(title)[..] {
        [word] => DISTINCT.contains(&word.as_str()),
        found => found.iter().map(String::len).sum::<usize>() >= 7,
    }
}

/// Whether a title stands alone on a line, as in a menu, a lobby or a watermark.
pub fn printed(title: &str, pages: &[Vec<String>]) -> bool {
    let joined = words(title).concat();
    !joined.is_empty()
        && distinct(title)
        && pages.iter().filter(|page| !desktop(page)).flatten().any(|line| words(line).concat() == joined)
}

pub fn desktop(page: &[String]) -> bool {
    page.iter().any(|line| desktop_text().matches(line))
}

/// The known games that the text on screen points to.
pub fn on_screen(pages: &[Vec<String>], known: &[String]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for page in pages.iter().filter(|page| !desktop(page)) {
        let text: Vec<String> = page.iter().map(|line| format!(" {} ", plain(line))).collect();
        let shown = |phrase: &&str| text.iter().any(|line| line.contains(&format!(" {phrase} ")));
        found.extend(PHRASES.iter().filter(|(_, phrases)| phrases.iter().any(shown)).map(|(game, _)| game.to_string()));
    }
    let bases: Vec<String> = found.iter().map(|game| series_of(game)).collect();
    let mut titles: IndexMap<String, &String> = IndexMap::new();
    for name in known.iter().filter(|name| printed(name, pages)) {
        titles.entry(series_of(name)).or_insert(name);
    }
    found.extend(titles.into_iter().filter(|(base, _)| !bases.contains(base)).map(|(_, name)| name.clone()));
    found.into_iter().collect()
}

/// What other evidence says about a title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Yes,
    No,
    /// It names another game.
    Other,
}

impl From<bool> for Support {
    fn from(yes: bool) -> Self {
        if yes { Support::Yes } else { Support::No }
    }
}

/// Whether the screen text points to this game and to no other.
pub fn supports(screen: &[impl AsRef<str>], title: &str) -> Support {
    if screen.is_empty() {
        return Support::No;
    }
    let bases: BTreeSet<String> = screen.iter().map(|name| series_of(name.as_ref())).collect();
    if bases.contains(&series_of(title)) { (bases.len() == 1).into() } else { Support::Other }
}

/// Whether a file or folder name holds this title and no other known one.
pub fn mentioned(title: &str, text: &str, known: &[String]) -> bool {
    let text = format!(" {} ", spelling(text));
    let holds = |name: &str| text.contains(&format!(" {} ", spelling(name)));
    let named = holds(title) || ALIASES.iter().any(|(alias, name)| alike(name, title) && holds(alias));
    let base = series_of(title);
    let others = known.iter().filter(|name| distinct(name) && holds(name)).map(String::as_str);
    let others = others.chain(ALIASES.iter().filter(|(alias, _)| holds(alias)).map(|(_, name)| *name));
    named && others.into_iter().all(|name| series_of(name) == base)
}
