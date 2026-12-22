"""Folders that fill themselves. Membership is a rule over stored facts, so a clip
joins as soon as it is indexed and nothing has to be filed or kept in step."""
from __future__ import annotations

import json
import re
from collections import Counter
from functools import lru_cache

from clipvault import games

COLORS = ("", "mint", "blue", "violet", "coral", "amber", "pink", "sky", "lime", "slate")
GAME_COLORS = ("mint", "violet", "amber", "sky", "coral", "lime", "blue", "pink", "slate")
# rule, name, icon, color
MOMENTS = (
    ("moment:wins", "Wins", "trophy", "amber"),
    ("moment:aces", "Aces and clutches", "medal", "violet"),
    ("moment:multikills", "Multikills", "bolt", "coral"),
)
GAME_MINIMUM, MOMENT_MINIMUM = 3, 2
MULTIKILLS = {"double kill", "triple kill", "quad kill", "penta kill"}
STREAK, STREAK_SECONDS = 3, 10
# Checked in order, before the broader families in games.py.
ICONS = (
    ("figure.fall", ("fortnite", "pubg", "apex legends", "call of duty warzone", "warzone", "naraka bladepoint")),
    ("person.3", ("among us", "goose goose duck", "town of salem", "project winter", "dread hunger", "deceit")),
    ("cube", ("dayz", "vein", "rust", "valheim", "ark", "palworld", "subnautica", "satisfactory", "7 days to die",
              "the forest", "sons of the forest", "grounded", "raft", "project zomboid", "lego fortnite")),
    ("scope", ("the finals", "team fortress", "splitgate", "xdefiant", "spectre divide", "paladins", "escape from tarkov")),
)
FAMILY_ICONS = {"shooter": "scope", "racing": "car.side", "sandbox": "cube"}
# The same banner closes a round and a match in these games.
ROUND_GAMES = ("valorant", "counter strike", "rainbow six", "spectre divide", "xdefiant")


def _named(key, names):
    return any(key == name or key.startswith(name + " ") for name in names)


def game_icon(game):
    key = games.key(game)
    return next((icon for icon, names in ICONS if _named(key, names)),
                FAMILY_ICONS.get(games.family(game), "gamecontroller"))


def match_won(event, game):
    """Whether an event says the match was won, and not only one of its rounds.

    A "result" or "level" field settles it. Otherwise any descriptive field may name the
    level. A bare "victory" in a game played in rounds is ambiguous, because
    older facts used it for rounds.
    """
    if event.get("owner") == "enemy":
        return False
    stated = event.get("result") or event.get("level")
    if stated in ("match", "round"):
        return stated == "match" and "victory" in {event.get("type"), event.get("kind")}
    return _won(games.key(game), event.get("scope", "player") == "player",
                *(str(event.get(k) or "") for k in ("type", "kind", "scope", "label", "title", "result")))


@lru_cache(4096)
def _won(game, mine, *words):
    said = " | ".join(map(games.key, words))
    if re.search(r"\b(?:rounds?|lost|lose|loss|defeat)\b", said):
        return False
    if re.search(r"\b(?:first place|1st place)\b", said):
        return mine
    if re.search(r"\bvictory royale\b|\b(?:match|game) (?:won|win|victory)\b|\bwon (?:the )?(?:match|game)\b", said):
        return True
    if not re.search(r"\b(?:victory|won|win)\b", said):
        return False
    return "match result" in said or not _named(game, ROUND_GAMES)


def _yours(event):
    return event["owner"] == "you" if event.get("owner") else event.get("scope") == "player"


def rules(game, events):
    """Every automatic folder a finished clip belongs to."""
    found = set()
    key = games.key(game or "")
    if key and key not in games.IGNORED:
        found.add("game:" + key)
    events = [e for e in events or () if isinstance(e, dict)]
    if any(match_won(e, key) for e in events):
        found.add("moment:wins")
    mine = [e for e in events if _yours(e)]
    kinds = {str(e.get(k)) for e in mine for k in ("type", "kind")}
    if kinds & {"ace", "clutch"}:
        found.add("moment:aces")
    kills = sorted(e["start"] for e in mine
                   if e.get("type") == "kill" and isinstance(e.get("start"), (int, float)))
    if kinds & MULTIKILLS or any(last - first <= STREAK_SECONDS
                                 for first, last in zip(kills, kills[STREAK - 1:])):
        found.add("moment:multikills")
    return found


@lru_cache(4096)
def _stored_rules(game, events):
    # Facts rarely change between two looks at the sidebar.
    return frozenset(rules(game, json.loads(events) if events else ()))


def finished(db):
    """(clip id, game, rules) for every finished clip, in one pass over the facts."""
    return [(clip_id, game, _stored_rules(game, events))
            for clip_id, game, events in db.execute("""
                SELECT c.id,c.game,json_extract(h.facts,'$.events') FROM clips c
                JOIN jobs j ON j.clip_id=c.id AND j.state='complete'
                LEFT JOIN highlights h ON h.clip_id=c.id""")]


def _free_name(name, taken):
    choices = (name, f"{name} (auto)", *(f"{name} (auto {n})" for n in range(2, 1000)))
    return next(choice for choice in choices if choice.casefold() not in taken)


def _next_color(used):
    counts = Counter(used)
    return min((c for c in GAME_COLORS if not used or c != used[-1]),
               key=lambda c: (counts[c], GAME_COLORS.index(c)))


def generate(storage):
    """Create the automatic folders this library is missing. Returns their ids."""
    created = []
    with storage.connect() as db:
        db.execute("BEGIN IMMEDIATE")
        clips = finished(db)
        folders = db.execute("SELECT name,color,rule,position FROM folders ORDER BY position,id").fetchall()
        present = {row["rule"] for row in folders if row["rule"]}
        taken = {row["name"].casefold() for row in folders}
        used = [row["color"] for row in folders if row["rule"].startswith("game:")]
        position = max((row["position"] for row in folders), default=-1)
        counts = Counter(rule for _, _, found in clips for rule in found)
        spellings = {}
        for _, game, _ in clips:
            spellings.setdefault("game:" + games.key(game), Counter())[game] += 1
        wanted = [(rule, spellings[rule].most_common(1)[0][0], None, None)
                  for rule, n in sorted(counts.items(), key=lambda item: (-item[1], item[0]))
                  if rule.startswith("game:") and n >= GAME_MINIMUM]
        wanted += [moment for moment in MOMENTS if counts[moment[0]] >= MOMENT_MINIMUM]
        for rule, name, icon, color in wanted:
            if rule in present:
                continue
            if color is None:
                icon, color = game_icon(name), _next_color(used)
                used.append(color)
            name = _free_name(name, taken)
            taken.add(name.casefold())
            position += 1
            created.append(db.execute(
                "INSERT INTO folders(name,position,icon,color,kind,rule) VALUES(?,?,?,?,'auto',?)",
                (name, position, icon, color, rule)).lastrowid)
    return created
