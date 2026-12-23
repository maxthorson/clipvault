"""Short clip titles assembled only from timed evidence and stored facts.

Speech and generated captions never reach this module. A phrase appears only when
an event, a place or a setting on screen supports it. Unknown details are left out.
"""
from __future__ import annotations

import re

from clipvault import games

# A card shows one line of 248 points. Letter widths of its 13 point bold heading.
WIDTH = 244
LETTERS = {c: n for n, group in enumerate((" ", "',./:Iijl·", "ft", "-r", "1svxz", "27EFJLabcdeghknopquy",
                                          "0345689ABKPRSTVXYZ", "CDGHNOQU", "w", "Mm", "W"), 3) for c in group}
# Rounds decide these matches, so a result banner normally closes one round.
ROUND_GAMES = {"valorant", "counter-strike 2", "counter-strike global offensive"}
# True of most clips, or only a menu. Never worth a title.
NOISE = {"buy phase", "round start", "respawn", "match replay", "quick match"}
# Menus and lobbies print these too, so alone they do not say what was played.
MENUS = {"match history", "competitive", "ranked", "unrated", "unranked", "quick match", "quick play"}
PLACEHOLDERS = {"loading", "lobby", "menu"}
AWARDS = ("ace", "clutch", "team ace")
MULTIKILLS = {"penta kill": "Pentakill", "quad kill": "Quad kill",
              "triple kill": "Triple kill", "double kill": "Double kill"}
MEDALS = {"penta kill": 5, "quad kill": 4, "triple kill": 3, "double kill": 2}
RESULTS = {"victory", "defeat"}
PLANTS, DEFUSES = {"spike planted", "bomb planted"}, {"spike defused", "bomb defused"}

# All in seconds. A result this long after the last fight still closes the same
# round, because a new round would show its own banners. A plant lasts 45 seconds.
LINK = 60
FUSE = 45
AFTERMATH = 7
QUICK = 3
TRADE = 2

CREATURES = set("""zombie skeleton creeper spider enderman witch blaze ghast hoglin zoglin piglin drowned husk
stray phantom pillager vindicator evoker ravager vex slime silverfish guardian shulker wolf bee breeze
bogged goat llama""".split()) | {
    "wither skeleton", "cave spider", "magma cube", "piglin brute", "zombified piglin", "elder guardian",
    "zombie villager", "iron golem", "polar bear"}
UNIQUE = {"ender dragon", "wither", "warden"}
CAUSES = {"lava", "fire", "fall damage", "the void", "the storm", "poison", "hunger", "suffocation"}
VERBS = {"fell", "drowned", "burned", "blew", "tried", "hit", "starved", "suffocated", "froze", "went",
         "walked", "withered", "experienced", "discovered"}


def _count(events, one, many):
    return one if len(events) == 1 else f"{len(events)} {many}"


def _article(word):
    return ("an " if word[:1].casefold() in "aeiou" else "a ") + word


def _is(event, kind):
    """An action by the recording player."""
    return event["type"] == kind and event.get("scope", "player") == "player"


def _owner(event):
    if event.get("owner") in {"you", "teammate", "enemy"}:
        return event["owner"]
    return "you" if event.get("scope") == "player" else ""


def level(event):
    """Whether a result closed a match or a round. Empty when nothing says so."""
    if "royale" in str(event.get("title", "")).casefold():
        return "match"
    marks = [v.casefold() for k, v in event.items() if k not in {"scope", "area", "detail", "map"} and isinstance(v, str)]
    if event.get("scope") == "round" or any(m == "round" or m.startswith("round ") for m in marks):
        return "round"
    return "match" if any(m == "match" or re.match(r"match (?:won|lost|win|loss|victory|defeat|result)\b", m)
                          for m in marks) else ""


def _where(events, rounds):
    """Name a place only if every key moment was recorded there."""
    areas = {e.get("area", "") for e in events}
    if "" in areas:
        return ""
    if len(areas) == 1:
        return f" at {areas.pop()}"
    sites = {area.split()[0] for area in areas}
    if rounds and len(sites) == 1 and sites <= {"A", "B", "C", "Mid"}:
        return f" around {sites.pop()}"
    return ""


def _fall(death, areas):
    """The HUD often drops its label as the player falls. Use the last one, loosely."""
    if death.get("area"):
        return f" at {death['area']}"
    recent = [s for s in areas if s["start"] <= death["start"] and s["end"] >= death["start"] - 2]
    if len({s["name"] for s in recent}) == 1:
        return f" near {recent[0]['name']}"
    return ""


def _cause(death):
    """What killed the player, as printed on screen."""
    text = " ".join(str(death.get("detail") or "").split()).rstrip(".!")
    text = re.sub(r"^was [a-z ]+? by ", "", text, flags=re.I)
    words = text.casefold()
    if not 1 < len(text) <= 32 or words.startswith("was "):
        return ""
    if words.split()[0] in VERBS:
        return text[0].upper() + text[1:]
    if words in CAUSES:
        return "Died to " + words
    if words in UNIQUE:
        return "Killed by the " + text
    if words in CREATURES:
        return "Killed by " + _article(text)
    return ""  # Any other name may be a person. Leave them out of the title.


def width(text):
    return sum(LETTERS.get(c, 10) for c in text)


def _fit(choices):
    """The first wording that fits a card, or the shortest one."""
    return next((c for c in choices if width(c) <= WIDTH), min(choices, key=width))


def _compose(leads, where, on, ending=""):
    """Drop the map first, which the card also shows, then the place, then the ending."""
    return _fit([lead + spot + shown + ending for spot in (where, "") for lead in leads for shown in (on, "")]
                + [leads[-1] + on, leads[-1]])


def _setting(game, facts):
    """Context for a title without a map: the mode in play, or else the game."""
    modes = [m for m in facts.get("modes") or [] if m.casefold() not in MENUS]
    if len(modes) == 1 and "Matchmaking" not in (facts.get("activities") or ()):
        if games.key(game).startswith(("overwatch", "marvel rivals")):
            return f" in {_article(modes[0])} match"
        return f" in {modes[0]}"
    return f" in {game}" if game != "Unknown" else ""


def _spans(events, rounds):
    """Split a clip wherever a new round or a new life begins."""
    spans, current, closed, dead = [], [], None, False
    for event in events:
        kind, start = event["type"], event["start"]
        new_round = rounds and (kind in {"buy phase", "round start"}
                                or closed is not None and start - closed > AFTERMATH)
        new_life = dead and (_is(event, "kill") or _is(event, "death"))
        # Match point replaces the buy phase banner at the start of the same round.
        waiting = kind == "buy phase" and all(e["type"] in NOISE | {"match point"} for e in current)
        if current and (new_round and not waiting or new_life):
            spans.append(current)
            current, closed, dead = [], None, False
        current.append(event)
        if closed is None and (kind in RESULTS or kind in AWARDS):
            closed = start
        dead = dead or _is(event, "death")
    return spans + ([current] if current else [])


def _award(award, kills, death, on, rounds, match):
    """An ace or clutch banner names the feat, not always whose it was."""
    kind, owner = award["type"], _owner(award)
    ending = _outcome(match) if match and match["start"] >= award["start"] else ""
    if owner == "you" and kind != "team ace":
        verb = "aced" if kind == "ace" else "clutched"
        if ending == ", match won" and match["start"] - award["start"] <= AFTERMATH * 2:
            return 200, _fit([f"You {verb} to win the match{on}", f"You {verb} to win{on}", f"You {verb} to win the match"])
        leads = [f"You {verb}"]
        if kind == "clutch" and len(kills) > 1:
            leads.insert(0, f"You {verb} with {len(kills)} kills")
        return 200, _compose(leads, _where([award, *kills], rounds), on, ending)
    noun = f"{owner} {kind}" if owner in {"teammate", "enemy"} else kind
    kills = [k for k in kills if k["start"] <= award["start"]]
    if death and death["start"] <= award["start"]:
        if not kills and noun != kind:
            return 60, _compose([f"{noun.capitalize()} after your death"], "", on, ending)
        lead = _count(kills, "Kill", "kills") + " and a death" if kills else "Died"
    elif kills:
        lead = _count(kills, "Kill", "kills")
    elif noun == kind and kind != "team ace" and rounds:
        return 45, _compose([f"{kind.capitalize()} round"], "", on, ending)
    else:
        lead = (noun if noun != kind or kind == "team ace" else _article(kind)).capitalize()
        return 45, _compose([lead], "", on, ending)
    return 60 + 10 * len(kills), _compose([f"{lead}, then {_article(noun)}"], "", on, ending)


def _outcome(result, rounds=False):
    """How a story ended, worded only as strongly as the banner allows."""
    won = result["type"] == "victory"
    if scale := level(result) or ("round" if rounds else ""):
        return f", {scale} {'won' if won else 'lost'}"
    return f", then a {'win' if won else 'loss'}"


def _story(span, on, areas, rounds, match):
    """Describe one round or life as (importance, title)."""
    def first(kinds):
        return next((e for e in span if e["type"] in kinds), None)

    kills = [e for e in span if _is(e, "kill")]
    death = next((e for e in span if _is(e, "death")), None)
    if award := next((e for kind in AWARDS for e in span if e["type"] == kind), None):
        return _award(award, kills, death, on, rounds, match)
    result, plant, defuse = first(RESULTS), first(PLANTS), first(DEFUSES)
    won = bool(result and result["type"] == "victory")

    if kills or death:
        begin, last = (kills or [death])[0]["start"], (death or kills[-1])["start"]
        planted = bool(plant and 0 < begin - plant["start"] <= FUSE)
        ending = ""
        if match and last <= match["start"] + QUICK:
            result = match
        # Banners and kill notices of one moment are often read in either order.
        if result and (result is match or -QUICK <= result["start"] - last <= LINK):
            ending = _outcome(result, rounds)
        elif first({"match point"}):
            ending = ", match point"
        elif defuse and 0 <= defuse["start"] - last <= FUSE:
            ending = ", spike defused" if defuse["type"] == "spike defused" else ", bomb defused"
        after = " after the plant" if planted else ""

    if kills:
        count = _count(kills, "Kill", "kills")
        gaps = [b["start"] - a["start"] for a, b in zip(kills, kills[1:])]
        counts = [f"{len(kills)} quick kills", count] if gaps and max(gaps) <= QUICK else [count]
        where = _where(kills + ([death] if death else []), rounds)
        if death and len(kills) == 1 and last - begin <= TRADE:
            leads = ["Traded kills" + after, "Traded kills"]
        elif death:
            leads = [lead + " before dying" for lead in counts]
            if planted:
                leads.insert(0, count + " after the plant, then died")
        else:
            leads = [lead + tail for tail in dict.fromkeys((after, "")) for lead in counts]
        return 20 + 12 * len(kills) + 4 * won, _compose(leads, where, on, ending)
    if death:
        cause = _cause(death)
        leads = [cause] if cause else [*dict.fromkeys(("Died" + after, "Died"))]
        return 20 if cause else 14, _compose(leads, _fall(death, areas), on, ending)
    if result:
        return _bare_result(result, won, plant, defuse, on, rounds)
    if defuse or plant:
        return 10 if defuse else 6, (defuse or plant)["title"] + on
    return (5, "Match point" + on) if first({"match point"}) else (0, "")


def _bare_result(result, won, plant, defuse, on, rounds):
    scale = level(result)
    if "map" in result:
        on = f" on {result['map']}" if result["map"] else ""
    if scale == "match":
        return 50, ("Match won" if won else "Match lost") + on
    if rounds and won and defuse and 0 <= result["start"] - defuse["start"] <= 4:
        return 16, "Defuse won the round" + on
    # The same words close a round, a control point or a whole match. Call it a
    # round only if the spike was in play or another buy phase follows.
    live = any(e and 0 <= result["start"] - e["start"] <= FUSE for e in (plant, defuse))
    if scale == "round" or rounds and (live or result.get("continues")):
        return 12, ("Round won" if won else "Round lost") + on
    return 12, ("Win" if won else "Loss") + on


def _tally(events, on, ending=""):
    kills, deaths = ([e for e in events if _is(e, kind)] for kind in ("kill", "death"))
    lead = _count(kills, "Kill", "kills")
    return _compose([lead + (f", {_count(deaths, '1 death', 'deaths')}" if deaths else "")], "", on, ending)


def _combat(game, on, events, areas):
    rounds = game.casefold() in ROUND_GAMES
    buys = [e["start"] for e in events if e["type"] == "buy phase"]
    # A death read in the same frame as a kill follows it.
    ordered = sorted((dict(e, continues=any(0 < b - e["start"] <= 20 for b in buys)) for e in events),
                     key=lambda e: (e["start"], _is(e, "death")))
    kills = [e for e in ordered if _is(e, "kill")]
    deaths = [e for e in ordered if _is(e, "death")]
    match = next((e for e in reversed(ordered) if e["type"] in RESULTS and level(e) == "match"), None)
    if match and "royale" in match["title"].casefold() and match["type"] == "victory":
        before = [e for e in ordered if e["start"] <= match["start"] + QUICK and _owner(e) == "you"]
        count = max(sum(_is(e, "kill") for e in before), max((MEDALS.get(e["type"], 0) for e in before), default=0))
        return _compose([f"Victory Royale with {count} kills", "Victory Royale"] if count > 1
                        else ["Victory Royale"], "", on)
    if match and "map" in match:
        # That result closed an earlier match on another map.
        ordered, match = [e for e in ordered if e is not match], None if kills or deaths else match
        if match:
            lead = _bare_result(match, match["type"] == "victory", None, None, on, rounds)[1]
            # The card shows the map being played now, so name both.
            now = on.removeprefix(" on ") if on.startswith(" on ") and match["map"] else ""
            return _fit([f"{lead}, then {now}", lead]) if now and now != match["map"] else lead
    if match and not any(k["start"] <= match["start"] + QUICK for k in kills):
        # Nothing else in the clip outranks the end of the match.
        awards = [e for e in ordered if e["type"] in AWARDS and _owner(e) == "you"]
        if not awards and len(kills) < 3:
            return _bare_result(match, match["type"] == "victory", None, None, on, rounds)[1]
        match = None if not awards else match
    spans = _spans(ordered, rounds)
    weight, title = max((_story(span, on, areas, rounds, match) for span in spans),
                        key=lambda story: story[0], default=(0, ""))
    if weight >= 200:
        return title
    if sum(any(_is(e, "kill") for e in span) for span in spans) > 1:
        # Kills spread over several lives or rounds read better as a tally.
        return _tally(ordered, on, _outcome(match) if match else "")
    if len(deaths) > 1 and weight <= 45:
        if not kills:
            return f"{len(deaths)} deaths{on}" if weight <= 20 else title
        if deaths[-1]["start"] < kills[0]["start"]:
            return _compose([f"{_count(kills, 'Kill', 'kills')} after {len(deaths)} deaths"], "", on,
                            _outcome(match) if match else "")
    return title


def _racing(game, events, facts):
    labels = [e["type"] for e in events]
    race = facts.get("race_name")
    if "first place" in labels or "finish" in labels:
        first = "first place" in labels
        lead = "1st place" if first else "Race finish"
        return _fit([f"{lead} at {race}", f"{'Won' if first else 'Finished'} {race}", lead + " in a race"]) if race else lead
    if "personal best" in labels:
        return "New personal best"
    if "timed challenge" in labels:
        return "Timed run" + (f" · {facts['target']} target" if facts.get("target") else "")
    drifts, misses = labels.count("drift"), labels.count("near miss")
    if drifts and misses:
        return ("Drift" if drifts == 1 else f"{drifts} drifts") + " and " + (
            "a near miss" if misses == 1 else f"{misses} near misses")
    activities = facts.get("activities") or []
    if drifts or misses:
        lead = _count([0] * (drifts or misses), *(("Drift", "drifts") if drifts else ("Near miss", "near misses")))
        return _fit([f"{lead} at {race}"] * bool(race) + [f"{lead} in {game}", lead])
    if "Racing" in activities:
        place = f"Racing in {facts['race_position']} place" if facts.get("race_position") else "Racing"
        return _fit([f"{place} at {race}", f"Racing at {race}", race]) if race else place
    if race or activities:
        return _fit([f"{race or activities[0]} in {game}", race or activities[0]])
    return ""


def _days(facts):
    days = sorted({int(d) for d in facts.get("days", []) if str(d).isdigit()})
    if not days:
        return ""
    return f"Day {days[0]}" if len(days) == 1 else f"Days {days[0]} to {days[-1]}"


def _sandbox_death(deaths, on):
    if cause := next(filter(None, (_cause(d) for d in deaths)), ""):
        return _fit([cause + on, cause])
    if len(deaths) > 1:
        return f"{len(deaths)} deaths{on}"
    return f"Died{on}" if on else "You died"


def _medal(events, on, rounds):
    """A multikill medal may lead only if it covers every kill in the clip."""
    medal = next((e for kind in MULTIKILLS for e in events if e["type"] == kind), None)
    kills = [e for e in events if _is(e, "kill")]
    if not medal or any(e["type"] in AWARDS or level(e) == "match" for e in events) \
            or kills and _owner(medal) in {"teammate", "enemy"}:
        return ""
    result = next((e for e in events if e["type"] in RESULTS and 0 <= e["start"] - medal["start"] + QUICK <= LINK), None)
    ending = _outcome(result, rounds) if result else ""
    if len(kills) <= MEDALS[medal["type"]]:
        return _compose([_single([medal], "", MULTIKILLS)], "", on, ending)
    if medal["type"] in {"quad kill", "penta kill"} and _owner(medal) == "you":
        return _compose([f"{len(kills)} kills with a {MULTIKILLS[medal['type']].casefold()}"], "", on, ending)
    return ""


def _single(events, on, kinds):
    for kind in kinds:
        found = [e for e in events if e["type"] == kind]
        own = [e for e in found if _is(e, kind)]
        # A combat report keeps showing one assist, so those are not counted.
        if len(own) > 1 and kind in {"goal", "save"}:
            return f"{len(own)} {kind}s{on}"
        if not found:
            continue
        detail = " ".join(str(found[0].get("detail") or "").split())
        if kind in {"advancement", "achievement"} and detail:
            return _fit([f"{found[0]['title']}: {detail}", found[0]["title"] + on])
        if kind in MULTIKILLS:
            owner = found[0].get("owner")
            phrase = MULTIKILLS[kind]
            return (f"{owner.capitalize()} {phrase.casefold()}" if owner in {"teammate", "enemy"} else phrase) + on
        return _fit([found[0]["title"] + on, found[0]["title"]])
    return ""


def _around(areas, on):
    """Where an uneventful clip spends its time. A spawn says nothing about it."""
    dwell = {}
    for span in areas:
        if not re.search(r"\bspawn\b", span["name"], re.I):
            dwell[span["name"]] = dwell.get(span["name"], 0) + span["end"] - span["start"]
    ranked = sorted(dwell, key=lambda place: (-dwell[place], place))
    if not ranked:
        return ""
    choices = [f"Around {ranked[0]}{on}", f"Around {ranked[0]}"]
    if len(ranked) > 1 and dwell[ranked[1]] * 2 >= dwell[ranked[0]]:
        choices.insert(0, f"Around {ranked[0]} and {ranked[1]}{on}")
    return _fit(choices)


def clip_title(game, name, when, events, facts):
    """Say what happened, then where and how it ended, as far as evidence allows."""
    family = games.family(game)
    place = f" on {name}" if name else ""
    on = place or _setting(game, facts)
    days, areas = _days(facts), facts.get("areas") or []
    title = ""
    if family == "racing":
        title = _racing(game, events, facts)
    elif family == "sandbox":
        if deaths := [e for e in events if _is(e, "death")]:
            title = _sandbox_death(deaths, f" on {days}" if days else on)
    # Outside a competitive shooter a lone "ace" is usually an item or a name.
    if family not in {"shooter", "arena"}:
        events = [e for e in events if e["type"] not in AWARDS or _owner(e)]
    title = (title or _medal(events, on, game.casefold() in ROUND_GAMES) or _single(events, on, ("goal", "save"))
             or _combat(game, on, events, areas)
             or _single(events, on, MULTIKILLS)
             or _single(events, on, ("assist", "objective captured", "advancement", "achievement", "overtime"))
             or _single(events, on, dict.fromkeys(e["type"] for e in events if e["type"] not in NOISE)))
    if title:
        return title
    if facts.get("objectives"):
        return _fit([facts["objectives"][0] + place, facts["objectives"][0]])
    if days:
        return f"{game} · {days}"
    # Several modes at once are a menu, not the mode being played.
    modes = [m for m in facts.get("modes") or [] if m.casefold() != "match history"]
    if "Matchmaking" in (facts.get("activities") or ()) and not name:
        return "In queue for " + (modes[0] if len(modes) == 1 else game)
    if len(modes) == 1 and (name or modes[0].casefold() not in MENUS):
        return _fit([modes[0] + (place or f" in {game}"), modes[0]])
    if around := _around(areas, on):
        return around
    if facts.get("island_code") and not name:
        return "Creative island " + facts["island_code"]
    if facts.get("progress"):
        return _fit([facts["progress"] + place, facts["progress"]]) if name else f"{game} · {facts['progress']}"
    # The time tells clips of one day apart, but the day matters more on a full line.
    date, shown = when[:19].replace("T", " "), game if game != "Unknown" else "Gameplay"
    return _fit([" · ".join(filter(None, [shown, extra])) for extra in ([name] if name else [date, date[:16], date[:10]])])
