"""How games are written: spellings, series, words that are not titles, and what games print.

The printed phrases come from general knowledge of these games, not from checked
footage. They never name a game alone. They only support a title that the vision
model gave, so a wrong phrase cannot invent a game.
"""
from __future__ import annotations

import re
import unicodedata

# Other names for one game. Keys are in the form games.key() returns.
ALIASES = {
    "cs2": "Counter-Strike 2", "csgo": "Counter-Strike Global Offensive", "ow2": "Overwatch 2",
    "cs 2": "Counter-Strike 2", "counterstrike 2": "Counter-Strike 2", "cs go": "Counter-Strike Global Offensive",
    "counter strike global offensive": "Counter-Strike Global Offensive",
    "counter strike source 2": "Counter-Strike 2",
    "valorant win64 shipping": "Valorant", "fortniteclient win64 shipping": "Fortnite", "fortnite br": "Fortnite",
    "marvel win64 shipping": "Marvel Rivals", "r5apex": "Apex Legends", "r5apex dx12": "Apex Legends",
    "overwatch2": "Overwatch 2", "rocketleague": "Rocket League", "leagueclient": "League of Legends",
    "league of legends tm client": "League of Legends", "dota2": "Dota 2",
    "rainbowsix": "Rainbow Six Siege", "rainbowsix vulkan": "Rainbow Six Siege", "r6": "Rainbow Six Siege",
    "r6 siege": "Rainbow Six Siege", "r6s": "Rainbow Six Siege", "rainbow 6 siege": "Rainbow Six Siege",
    "tom clancy s rainbow six siege": "Rainbow Six Siege", "tom clancys rainbow six siege": "Rainbow Six Siege",
    "gta5": "GTA V", "gta 5": "GTA V", "gta online": "GTA V", "grand theft auto v": "GTA V",
    "grand theft auto 5": "GTA V", "grand theft auto online": "GTA V",
    "tslgame": "PUBG", "pubg battlegrounds": "PUBG", "playerunknown s battlegrounds": "PUBG",
    "playerunknowns battlegrounds": "PUBG", "robloxplayerbeta": "Roblox", "eldenring": "Elden Ring",
    "deadbydaylight win64 shipping": "Dead By Daylight", "rustclient": "Rust",
}

# What a vision model answers instead of a title.
_UNSURE = re.compile(
    r"^\W*(?:unknown|unclear|unidentif\w+|undetermined|ambiguous|indeterminate|unspecified|none|n/?a\b|null|nothing"
    r"|no (?:video )?(?:game|title|clear|visible|specific|identifiable)|not (?:enough|sure|clear|visible|identif\w+|a "
    r"|applicable|determin\w+|specified|possible|shown|provided)|cannot|can't|could not|unable|insufficient"
    r"|possibly|probably|maybe|perhaps|likely|appears|seems|looks like|similar to|some )\b", re.I)
# A title made only of these words describes a kind of game or a screen.
_GENERIC = frozenset("""a an the of in with and first third person shooter fps tps rpg mmo mmorpg moba rts game games
    gaming gameplay video videogame computer pc online multiplayer singleplayer single player co op action adventure
    racing sports simulator simulation strategy puzzle platformer survival horror sandbox battle royale arena open
    world tactical hero fighting indie casual party generic custom modded unnamed untitled menu main loading screen
    title lobby desktop windows browser web page website application app software interface ui hud overlay stream
    streaming footage clip black blank image images frame frames screenshot tv show movie film animation cartoon anime
    presentation slideshow camera live action real life vlog webcam 2d 3d unknown""".split())
_APPS = frozenset("""google chrome|chrome|microsoft edge|mozilla firefox|firefox|opera gx|safari|youtube|twitch|netflix
    |tiktok|instagram|facebook|twitter|reddit|discord|slack|zoom|microsoft teams|spotify|steam|steam store
    |epic games launcher|epic games store|epic games|battle net|riot client|xbox app|obs studio|obs|vlc media player|vlc
    |file explorer|windows explorer|finder|macos|windows 10|windows 11|microsoft windows|microsoft word|microsoft excel
    |microsoft powerpoint|visual studio code|visual studio|adobe premiere pro|davinci resolve|adobe photoshop
    |photoshop|blender|unity editor|unreal editor|medal|medal tv|steelseries gg|steelseries moments|nvidia app
    |geforce experience|outplayed""".replace("\n    ", "").split("|"))
_EDITION = re.compile(
    r"(?:[\s:,–-]+(?:(?:the )?(?:definitive|deluxe|special|enhanced|complete|legendary|anniversary|standard|ultimate"
    r"|gold|premium|collector'?s|(?:the )?game of the year|goty|java|bedrock|windows 10|console|pc) edition"
    r"|game of the year|goty|remastered|early access|(?:open |closed )?beta|playtest|demo|battle royale|zero build"
    r"|(?:season|chapter|episode|act) \d+|video ?game|pc|gameplay))+\s*$", re.I)
_ROMAN = {r: str(n) for n, r in enumerate("ii iii iv v vi vii viii ix x xi xii xiii xiv xv xvi".split(), 2)}

# Games of one series look alike, so answers that name different ones agree on the series.
SERIES = {
    "counter strike": "Counter-Strike", "forza horizon": "Forza Horizon", "forza motorsport": "Forza Motorsport",
    "call of duty": "Call of Duty", "battlefield": "Battlefield", "halo": "Halo", "far cry": "Far Cry",
    "assassins creed": "Assassin's Creed", "final fantasy": "Final Fantasy", "resident evil": "Resident Evil",
    "legend of zelda": "The Legend Of Zelda", "need for speed": "Need For Speed", "pokemon": "Pokemon",
    "monster hunter": "Monster Hunter", "elder scrolls": "The Elder Scrolls", "nba 2k": "NBA 2K", "fifa": "FIFA",
    "ea sports fc": "EA Sports FC", "f1": "F1", "madden nfl": "Madden NFL", "mario kart": "Mario Kart",
    "assetto corsa": "Assetto Corsa", "gran turismo": "Gran Turismo", "farming simulator": "Farming Simulator",
    "mortal kombat": "Mortal Kombat", "red dead redemption": "Red Dead Redemption", "fortnite": "Fortnite",
}

# Widely played games. They tell a title from other words in a file name, in an answer
# and on the screen. The list is general knowledge, and any game can be named without it.
TITLES = tuple(" ".join(name.split()) for name in """
    Age of Empires II|Age of Empires IV|Alan Wake 2|Among Us|Animal Crossing New Horizons|Apex Legends|ARC Raiders
    |ARK Survival Ascended|ARK Survival Evolved|Arma 3|Arma Reforger|Assetto Corsa Competizione|Astroneer|Baldur's Gate 3
    |Balatro|Battlefield 1|Battlefield 2042|Battlefield 6|Beat Saber|BeamNG.drive|Black Desert|Black Myth Wukong
    |Bloodborne|Bloons TD 6|Borderlands 3|Borderlands 4|Brawl Stars|Brawlhalla|Call of Duty Black Ops 6
    |Call of Duty Modern Warfare II|Call of Duty Modern Warfare III|Call of Duty Warzone|Celeste|Chained Together
    |Cities Skylines|Cities Skylines II|Clair Obscur Expedition 33|Clash Royale|Clone Hero|Content Warning|Cuphead
    |Cyberpunk 2077|Dark Souls III|Dark Souls Remastered|DayZ|Dead by Daylight|Dead Cells|Deep Rock Galactic|Destiny 2
    |Deadlock|Diablo IV|Dying Light 2|Dragon's Dogma 2|EA Sports FC 25|EA Sports FC 26|Elden Ring|Elden Ring Nightreign
    |Enshrouded|Escape from Tarkov|Escape the Backrooms|Euro Truck Simulator 2|Factorio|Fall Guys|Fallout 4|Fallout 76
    |Farming Simulator 25|Final Fantasy XIV|Five Nights at Freddy's|Forza Horizon 4|Forza Horizon 5|Forza Horizon 6
    |Garry's Mod|Genshin Impact|Geometry Dash|Ghost of Tsushima|God of War|Golf It|Golf With Your Friends|Gorilla Tag
    |Grounded|Guilty Gear Strive|Guild Wars 2|Hades|Hades II|Half-Life 2|Halo Infinite|Hearthstone|Heartopia|Helldivers 2
    |Hogwarts Legacy|Hollow Knight|Hollow Knight Silksong|Honkai Star Rail|Human Fall Flat|Hunt Showdown|It Takes Two
    |Jackbox Party Pack|Just Cause 3|Kingdom Come Deliverance II|League of Legends|Left 4 Dead 2|Lethal Company
    |Liar's Bar|Lies of P|Lost Ark|Madden NFL 25|Marathon|Mario Kart 8 Deluxe|Mario Kart World|Marvel's Spider-Man
    |Minecraft Dungeons|Monster Hunter Wilds|Monster Hunter World|Mordhau|Mortal Kombat 1|NBA 2K25|NBA 2K26
    |No Man's Sky|Once Human|Osu|Outer Wilds|Overcooked 2|Palworld|Path of Exile|Path of Exile 2|Payday 2|Payday 3
    |Phasmophobia|Planet Coaster 2|Planet Zoo|Plate Up|Portal 2|Project Zomboid|R.E.P.O.|Raft|Ready or Not
    |Red Dead Redemption 2|Rematch|Resident Evil 4|Risk of Rain 2|Roblox|RuneScape|Rust|Satisfactory|Schedule I
    |Sea of Thieves|Sekiro Shadows Die Twice|Skate|Skyrim|Slay the Spire|Smash Bros Ultimate|Split Fiction|Splatoon 3
    |Splitgate 2|Squad|Star Citizen|Star Wars Battlefront II|Star Wars Jedi Survivor|Stardew Valley|Starfield
    |Street Fighter 6|Stumble Guys|Subnautica|Subnautica Below Zero|Super Smash Bros Ultimate|Supermarket Together
    |Team Fortress 2|Tekken 8|Terraria|The Binding of Isaac|The Crew Motorfest|The Finals|The Forest|The Last of Us
    |The Sims 4|The Witcher 3|Titanfall 2|Total War Warhammer III|Trackmania|Ultrakill|Undertale|Unturned|V Rising
    |Valheim|VRChat|War Thunder|Warframe|Warhammer 40000 Space Marine 2|Wobbly Life|World of Tanks|World of Warcraft
    |World of Warships|Wuthering Waves|XDefiant|Zenless Zone Zero|7 Days to Die""".split("|"))


def _plain(name):
    text = re.sub(r"[™®©]|\((?:tm|r|c)\)", "", str(name), flags=re.I)
    text = "".join(c for c in unicodedata.normalize("NFKD", text) if not unicodedata.combining(c))
    text = text.casefold().replace("&", " and ")
    return re.sub(r"[^a-z0-9]+", " ", re.sub(r"['’`]", "", text)).strip()


def words(name):
    """The words of a title without accents, marks, articles and number styles."""
    found = _plain(name).split()
    if len(found) > 1 and found[0] == "the":
        found = found[1:]
    return [_ROMAN.get(word, word) if i else word for i, word in enumerate(found)]


def spelling(name):
    return " ".join(words(name))


def series(name):
    """The series a title belongs to, and which of its games it names, if it says so."""
    text = spelling(name)
    for base in SERIES:
        if f"{text} ".startswith(base + " "):
            return base, text[len(base):].strip()
    found = text.split()
    if len(found) > 1 and re.fullmatch(r"\d{1,4}", found[-1]):
        return " ".join(found[:-1]), found[-1]
    return text, ""


def alike(a, b):
    return bool(a and b) and spelling(a) == spelling(b)


def single(answer, known):
    """The one title in a vision answer as written, or nothing. A hedge or a genre is not a title."""
    text = " ".join(re.sub(r"\([^()]*\)|[™®©]", " ", str(answer or "")).strip(" \t\n\"'[]{}.").split())
    if not text or _UNSURE.match(text):
        return ""
    # Some titles hold "or" and commas. They only list several games if one part is a known game.
    for divider, sure in ((r"\s*[/|]\s*", True), (r"\s+or\s+|\s*,\s*", False)):
        parts = {spelling(part): part for part in re.split(divider, text) if spelling(part)}
        if len(parts) > 1 and (sure or any(alike(part, name) for part in parts for name in known)):
            return ""
        if len(parts) == 1:
            text = next(iter(parts.values()))
    if spelling(text) in _APPS or all(word in _GENERIC for word in words(text)):
        return ""
    return re.sub(r"\s+[–—-]\s+", ": ", text)


def without_edition(text):
    return _EDITION.sub("", text).strip()


def agree(votes):
    """The leading title, its votes, the votes for other games, and whether it is one game.

    Different games of one series count together, but only the series is named then.
    """
    groups = {}
    for title in votes:
        groups.setdefault(series(title)[0], []).append(title)
    ranked = sorted(groups.items(), key=lambda item: -len(item[1]))
    if not ranked or (len(ranked) > 1 and len(ranked[0][1]) == len(ranked[1][1])):
        return "", 0, len(votes), False
    base, group = ranked[0]
    others = len(votes) - len(group)
    counts = {}
    for title in group:
        counts.setdefault(spelling(title), []).append(title)
    best = sorted(counts.values(), key=lambda same: -len(same))
    if len(best) == 1 or (len(best[0]) > 1 and len(best[0]) > len(best[1])):
        return best[0][0], len(group), others, True
    bare = next((same[0] for text, same in counts.items() if text == base), "")
    name = bare or SERIES.get(base) or group[0].rsplit(" ", 1)[0].rstrip(" :")
    return name, len(group), others, sum(text != base for text in counts) < 2


# Notices and labels that belong to one game. Shared words such as VICTORY are left out.
PHRASES = {
    "Valorant": ("spike planted", "spike defused", "spike carrier", "spike rush", "plant the spike", "defuse the spike"),
    "Counter-Strike 2": ("counter terrorists win", "the bomb has been planted", "the bomb has been defused"),
    "Fortnite": ("victory royale", "storm eye shrinking", "storm eye forming", "battle bus launching", "v bucks"),
    "Overwatch": ("play of the game", "assemble your heroes"),
    "Marvel Rivals": ("team up abilities", "chrono tokens"),
    "Apex Legends": ("apex champions", "champion squad"),
    "Rainbow Six Siege": ("defuser planted", "plant the defuser", "defuser deactivated"),
    "PUBG": ("winner winner chicken dinner",),
    "Call of Duty": ("ricochet anti cheat", "loadout drop", "welcome to the gulag"),
    "League of Legends": ("minions will spawn", "minions have spawned", "welcome to summoners rift"),
    "Dota 2": ("radiant victory", "dire victory", "roshan has fallen"),
    "Rocket League": ("epic save", "aerial goal", "bicycle hit", "turtle goal", "clear ball"),
    "Minecraft": ("has made the advancement", "targeted block"),
    "Among Us": ("impostor among us", "impostors among us", "emergency meeting", "dead body reported"),
    "Destiny 2": ("guardian down",),
    "Elden Ring": ("great enemy felled", "lost grace discovered", "site of grace"),
    "Lethal Company": ("profit quota",),
    "Phasmophobia": ("emf reader", "ghost orb"),
    "GTA V": ("los santos",),
    "Forza Horizon": ("horizon festival", "forzavista"),
}
# Single words that are hardly printed for another reason. "Control" or "Peak" would be.
_DISTINCT = frozenset("""valorant fortnite minecraft overwatch roblox terraria pubg dayz astroneer balatro phasmophobia
    warframe palworld satisfactory factorio subnautica cuphead hades runescape skyrim bloodborne sekiro""".split())
# A desktop or a web page can show the name of any game.
_DESKTOP = re.compile(
    r"google chrome|microsoft edge|mozilla|recycle bin|type here to search|add to cart|wishlist|subscribe|watch later"
    r"|file edit|file explorer|bookmarks|task manager|https?:|www ?\.|\.com\b|recommended for you|community hub", re.I)


def distinct(title):
    """Whether a title on screen is unlikely to be ordinary words."""
    found = words(title)
    return found[0] in _DISTINCT if len(found) == 1 else len("".join(found)) >= 7


def printed(title, pages):
    """Whether a title stands alone on a line, as in a menu, a lobby or a watermark."""
    joined = "".join(words(title))
    return bool(joined) and distinct(title) and any(
        "".join(words(line)) == joined for page in pages if not desktop(page) for line in page)


def desktop(page):
    return any(_DESKTOP.search(line) for line in page)


def on_screen(pages, known):
    """The known games that the text on screen points to."""
    found = set()
    for page in pages:
        if desktop(page):
            continue
        text = [f" {_plain(line)} " for line in page]
        found.update(game for game, phrases in PHRASES.items()
                     if any(f" {phrase} " in line for phrase in phrases for line in text))
    titles = {}
    for name in known:
        if printed(name, pages):
            titles.setdefault(series(name)[0], name)
    bases = {series(game)[0] for game in found}
    return sorted(found | {name for base, name in titles.items() if base not in bases})


def supports(screen, title):
    """Whether the screen text points to this game and to no other. None means it names another."""
    if not screen:
        return False
    bases = {series(name)[0] for name in screen}
    return None if series(title)[0] not in bases else len(bases) == 1


def mentioned(title, text, known):
    """Whether a file or folder name holds this title and no other known one."""
    text = f" {spelling(text)} "
    names = [title, *(alias for alias, name in ALIASES.items() if alike(name, title))]
    others = {series(name)[0] for name in known if distinct(name) and f" {spelling(name)} " in text}
    others |= {series(name)[0] for alias, name in ALIASES.items() if f" {spelling(alias)} " in text}
    return any(f" {spelling(name)} " in text for name in names) and not others - {series(title)[0]}
