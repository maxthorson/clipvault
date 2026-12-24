"""The player's own kills and deaths, as each game words them and as recorders mark them.

`hud` holds the announcements that many games share. This holds the rest: wordings
that mean something in one game only, notices that name a victim, and the events a
recorder saved with the clip. All of it is general knowledge of the games.
"""
from __future__ import annotations

import re

from clipvault import games, player_events

# Printed in capitals over the game. In another game the word could mean anything.
SOULS = ("elden ring", "dark souls", "demon s souls", "bloodborne", "sekiro", "lies of p")
PRINTED = (
    (("grand theft auto", "gta"), "death", {"wasted"}),
    (("red dead",), "death", {"dead"}),
    (("sekiro",), "death", {"death"}),
    (("escape from tarkov",), "death", {"killed in action"}),
    (("",), "death", {"you are dead", "you're dead"}),
    (("apex legends",), "victory", {"you are the champion", "you are the champions", "you are the apex champion",
                                    "you are the apex champions"}),
    (SOULS, "victory", {"victory achieved", "enemy felled", "great enemy felled", "legend felled", "demigod felled",
                        "god slain", "heir of fire destroyed", "lord of cinder fallen", "prey slaughtered",
                        "nightmare slain", "shinobi execution"}),
    (("fall guys",), "victory", {"winner"}),
    (("call of duty", "battlefield"), "kill", {"enemy killed", "enemy eliminated"}),
)
# These print "ELIMINATED name" for the player alone. Elsewhere it can be feed text.
BARE = ("apex legends", "call of duty", "battlefield", "the finals", "xdefiant", "splitgate")
# Their medals belong to the player. League of Legends announces everyone's.
MEDALS = ("halo", "call of duty", "splitgate")
# These have a reader of their own that counts kills.
READ = ("valorant", "fortnite", "overwatch", "marvel rivals")
# Words that follow the verb in speech, subtitles and misread lines, not in a notice.
SPEECH = set("""a all an and assist assists b be because but bv by 8y each enemies enemy every everybody everyone for
he her him his how i if in it its me my no nobody nothing of on one our she so somebody someone sy team teammate
that the their them then these they this those to two us we what when who why with you your yourself""".split())
VERBS = r"(?:killed|eliminated|slain|fragged|executed|obliterated)"
# A weapon, a distance or a reward can follow the name.
AFTER = r"(?: (?:with|using|from|by headshot)\b.*)?(?: \d+ ?(?:m|xp|pts|points)?)?"
VICTIM = re.compile(rf"you (?:have )?{VERBS} (?P<name>\S+(?: \S+){{0,2}}?){AFTER}")
NAMED = re.compile(rf"{VERBS} (?P<name>\S+(?: \S+){{0,2}}?){AFTER}")
KILLER = re.compile(rf"(?P<name>\S+) {VERBS} you{AFTER}")


def _of(game, names):
    k = games.key(game)
    return any(not n or k == n or k.startswith(n + " ") for n in names)


def _name(match):
    """A name, not the rest of a sentence."""
    words = match["name"].split() if match else []
    return "" if any(w in SPEECH for w in words) or not re.search(r"\w{2}", " ".join(words)) else " ".join(words)


def victim(game, line):
    """Whom a notice says the player killed, if it names them."""
    if _of(game, READ):
        return ""
    return _name(VICTIM.fullmatch(line)) or (_name(NAMED.fullmatch(line)) if _of(game, BARE) else "")


def meaning(game, line, capitals):
    """What a line means in this game: a label, or nothing."""
    if _of(game, READ):
        return ""
    if victim(game, line):
        return "kill"
    if _name(KILLER.fullmatch(line)):
        return "death"
    return next((label for names, label, lines in PRINTED if capitals and line in lines and _of(game, names)), "")


def kills(samples, game, normalize):
    """One kill per victim. Two quick kills print two names, often at once."""
    if _of(game, READ) or games.family(game) in {"racing", "sports"}:
        return []
    named = [{"time": s["time"], "text": [f"you eliminated {name}" for line in sorted({normalize(t) for t in s["text"]})
                                          if (name := victim(game, line))]} for s in samples]
    return player_events.credits(named) if named else []


# The names recorders give their marks. Bare "Eliminated" or "Knocked" could be either side.
MARKS = {
    "kill": r"kills?|enemy (?:killed|eliminated)|elimination|(?:headshot|knife|melee|grenade|final) kill|kill headshot",
    "death": r"deaths?|died|you died|player (?:death|died)",
    "assist": r"assists?|kill assist",
    "double kill": r"double kill|2 kills|double elimination",
    "triple kill": r"triple kill|3 kills|triple elimination",
    "quad kill": r"(?:quad|quadra|quadruple) kill|4 kills|quad elimination",
    "penta kill": r"penta ?kill",
    "ace": r"ace",
    "clutch": r"clutch",
    "goal": r"goal|goal scored",
    "save": r"(?:epic )?save",
    "victory": r"victory|win|won|match (?:won|win|victory)|game won|victory royale|(?P<won>round (?:won|win|victory))",
    "defeat": r"defeat|loss|lost|match (?:lost|loss|defeat)|game lost|(?P<lost>round (?:lost|loss|defeat))",
}
NEAR = 3  # Seconds between a mark and the same event on screen.


def marked(events, markers, normalize):
    """Add what the recorder marked and the picture did not prove.

    The game itself reports these, for the local player only. Each mark confirms
    one event on screen at most, so a third kill beside two that were read stays.
    """
    found, added = [], []
    for marker in markers or ():
        name = normalize(str(marker.get("name", "")))
        match = next(((label, m) for label, pattern in MARKS.items() if (m := re.fullmatch(pattern, name))), None)
        if match:
            found.append((float(marker["start"]), match[0], any(match[1].groupdict().values())))
    for label in dict.fromkeys(label for _, label, _ in found):
        times = sorted({(t, part) for t, kind, part in found if kind == label})
        shown = [e["start"] for e in events if e["type"] == label and (
            e["scope"] == "player" or label in {"victory", "defeat", "ace", "clutch"})]
        near = 12 if label in {"victory", "defeat"} else NEAR
        pairs = sorted((abs(t-s), i, j) for i, (t, _) in enumerate(times) for j, s in enumerate(shown) if abs(t-s) <= near)
        marks, seen = set(), set()
        for _, i, j in pairs:
            if i not in marks and j not in seen:
                marks.add(i)
                seen.add(j)
        # If none of several events meet, the two clocks differ. Trust the picture.
        if len(shown) >= 2 and not marks:
            continue
        for i, (t, part) in enumerate(times):
            if i not in marks:
                result = {"result": "round"} if part else {}
                scope = "match" if label in {"victory", "defeat"} else "player"
                added.append((label, t, scope, result))
    return added
