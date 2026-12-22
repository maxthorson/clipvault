"""Offline map vocabulary and callout model. Never feed speech into this module."""
from __future__ import annotations

import json
import re
from collections import Counter, defaultdict
from pathlib import Path
from unicodedata import normalize

from clipvault import minimap, screen

CORPUS = json.loads(Path(__file__).with_name("places.json").read_text())
MODEL = json.loads(Path(__file__).with_name("map_context.json").read_text())
MAPS = {game: tuple(data) for game, data in CORPUS["maps"].items()}
MAPS["overwatch 2"] = MAPS["overwatch"]


def key(value):
    text = normalize("NFKD", value.casefold())
    text = "".join(c for c in text if c.isascii())
    return " ".join(re.sub("[^a-z0-9]+", " ", text.replace("'", "")).split())


def game_key(game):
    return "overwatch" if game.casefold() == "overwatch 2" else game.casefold()


TERMS = {key(term): term for term in MODEL["terms"]}
LANDMARKS = {game: {key(n): n for n in names} for game, names in CORPUS["places"].items()}
TITLES = {game: {key(n): n for n in names} for game, names in MAPS.items()}
MODES = {
    "marvel rivals": {"convergence", "domination", "convoy", "competitive", "quick match"},
    "valorant": {"competitive", "unrated", "swiftplay", "team deathmatch", "deathmatch", "spike rush"},
    "overwatch": {"control", "escort", "hybrid", "push", "flashpoint", "clash", "competitive", "quick play"},
    "fortnite": {"battle royale", "zero build", "ranked", "reload"},
}
PLAYED = {"convergence", "domination", "convoy", "control", "escort", "hybrid", "push", "flashpoint", "clash",
          "quick match"}


# Optional facts that only some games print. They are left out when unknown.
FACTS = ("dimension", "death_places", "advancements", "activities", "progress", "scores", "race_position", "car")


NETHER = {"Nether Wastes", "Soul Sand Valley", "Crimson Forest", "Warped Forest", "Basalt Deltas"}
END = {"The End", "End Highlands", "End Midlands", "End Barrens", "Small End Islands"}
PANEL = re.compile(r"\b(?:inventory|storage|container|backpack|crafting|equipment|loot|loading|please wait|"
                   r"settings|options|main menu|lobby|matchmaking)\b")


def titled(game, place, segments):
    """Accept a printed heading of an uncataloged game as its map.

    A locker, a crafting bench and a loading screen print headings too, so a
    name that ever shares its view with such a panel is an object, not a map.
    Without a known game only a map that some catalog holds is accepted.
    """
    if PANEL.search(key(place)):
        return False
    if game == "unknown":
        return any(key(place) in names for names in TITLES.values())
    return not any(key(place) in map(key, part.locations) and PANEL.search(key(" ".join(part.onscreen_text)))
                   for part in segments)


def labels(row):
    """Every stored context value a search may name, spelled as people type it."""
    words = [row.get("setting"), row.get("dimension"), row.get("progress"), row.get("car"), *row.get("modes", []),
             *row.get("activities", []), *row.get("advancements", []),
             *(score.replace("–", "-") for score in row.get("scores", [])),
             *(f"Day {day}" for day in row.get("days", []))]
    if row.get("dimension", "").startswith("The "):
        words.append(row["dimension"][4:])
    if row.get("race_position") not in (None, "1st"):  # "1st place" already means a finish
        words.append(row["race_position"] + " place")
    return [word for word in words if word]


def _island(codes):
    """The island code of a clip, allowing for a digit or two that OCR confuses."""
    codes = {code: n for code, n in codes.items() if n >= 3}
    known = [code for code in codes if code in CORPUS["islands"]]
    best = known[0] if len(known) == 1 else max(codes, key=codes.get, default="")
    for code, n in codes.items():
        same = sum(a != b for a, b in zip(code, best)) <= 2 and (best in known or n * 3 <= codes[best])
        if code != best and not same:
            return ""
    return best


def infer(callouts):
    """Require an unambiguous set of repeated, discriminative labels as well as model agreement."""
    heard = {TERMS[key(term)] for term, count in callouts.items() if count >= 2 and key(term) in TERMS}
    evidence = {n for n in heard if not n.endswith((" Spawn", " Site"))}
    if len(evidence) < 2:
        return "", []
    scores = [sum(row[i] for term, row in zip(MODEL["terms"], MODEL["weights"]) if term in heard
                  and not term.endswith(" Spawn")) for i in range(len(MODEL["maps"]))]
    ranked = sorted(range(len(scores)), key=scores.__getitem__, reverse=True)
    best = MODEL["maps"][ranked[0]]
    possible = sorted(name for name, labels in CORPUS["callouts"].items() if evidence.issubset(labels))
    if possible != [best] or scores[ranked[0]] - scores[ranked[1]] < .06:
        return "", possible if 1 < len(possible) <= 3 else []
    return best, []


def _sightings(rows):
    """Join adjacent sightings, leaving longer gaps and one-frame errors out."""
    by_place = defaultdict(list)
    for name, t in rows:
        spans = by_place[name]
        if not spans or t - spans[-1]["end"] > 1.5:
            spans.append(dict(name=name, start=t, end=t))
        else:
            spans[-1]["end"] = t
    return sorted((s for spans in by_place.values() for s in spans if s["end"] > s["start"]),
                  key=lambda s: (s["start"], s["name"]))


def _callout(term, anchors):
    if term in TERMS:
        return TERMS[term]
    # Repair a single OCR substitution only for a label independently read
    # twice in this clip. Keep the site prefix intact and reject ties.
    choices = [word for word in anchors if len(term) >= 6 and len(word) == len(term)
               and term.partition(" ")[0] == word.partition(" ")[0]
               and sum(a != b for a, b in zip(term, word)) == 1]
    return TERMS[choices[0]] if len(choices) == 1 else ""


def read(game, samples, counts):
    game = game_key(game)
    names = TITLES.get(game, {})
    places = LANDMARKS.get(game, {})
    modes, maps, rows, islands = Counter(), Counter(), [], Counter()
    objectives, tasks, days, coordinates = Counter(), Counter(), Counter(), Counter()
    anchors = {key(term) for term, n in counts.items() if n >= 2 and key(term) in TERMS}
    for sample in samples:
        lines = {key(line) for line in sample["text"]}
        found = set()
        if game == "valorant":
            term = key(sample.get("callout", ""))
            if term.startswith("mid skirmish ") and term[4:] in names:
                maps[names[term[4:]]] += 1
            if name := _callout(term, anchors):
                found.add(name)
        if game == "minecraft":
            for line in lines:
                if day := re.fullmatch(r"days played (\d{1,7})", line):
                    days[day[1]] += 1
            for line in set(sample["text"]):
                if pos := re.fullmatch(r"Position:\s*(-?\d{1,8}),\s*(-?\d{1,4}),\s*(-?\d{1,8})", line, re.I):
                    coordinates[", ".join(pos.groups())] += 1
        if game == "overwatch":
            for task in ("escort the payload", "stop the payload", "capture the objective", "defend the objective"):
                if task in lines:
                    tasks[task.capitalize()] += 1
        if game == "fortnite":
            islands.update({code for text in sample["text"]
                            for code in re.findall(r"(?<!\d)\d{4}-\d{4}-\d{4}(?!\d)", text)})
        titles = set()
        for line in lines:
            name = names.get(line.removeprefix("map "))
            if name:
                titles.add(name)
            if game == "minecraft":
                if not line.startswith("biome "):
                    continue
                line = line.removeprefix("biome ").removeprefix("minecraft ")
            if line in places:
                found.add(places[line])
        if game == "marvel rivals":
            for arena, areas in CORPUS["objectives"].items():
                for place in areas:
                    if any(re.search(r"\b(?:capture|defend|control|head to) (?:the )?" + key(place) + r"\b", line)
                           for line in lines):
                        objectives[arena] += 1
                        found.add(place)
            if any("ratatoskr from being rescued" in line for line in lines):
                objectives["Central Park"] += 1
        if game == "valorant":
            if any("match history act rank" in line for line in lines):
                modes["match history"] += 1
            for line in lines:
                result = re.fullmatch(r"map ([a-z]+) \d+ (?:defeat|victory)", line)
                if result and result[1] in names:
                    titles.add(names[result[1]])
                if line == "shooting range":
                    titles.add("The Range")
        maps.update(titles)
        rows.extend((name, sample["time"]) for name in found)
        for mode in MODES.get(game, ()):
            if any(line == mode or (line.startswith("quick match ") and line.endswith(" " + mode))
                   for line in lines):
                modes[mode] += 1
    extra = screen.interpret(game, samples, CORPUS)
    islands.update(extra.get("codes", {}))
    rows.extend(extra.get("areas", []))
    spans = _sightings(rows)
    if game == "minecraft" and spans:
        # Each biome generates in exactly one dimension.
        worlds = {"The Nether" if s["name"] in NETHER else "The End" if s["name"] in END else "Overworld" for s in spans}
        extra["dimension"] = worlds.pop() if len(worlds) == 1 else ""
    direct = [name for name, count in maps.items() if count >= 2]
    name, candidates, source = "", [], ""
    if len(direct) == 1:
        name, source = direct[0], "HUD"
    elif not direct and game == "valorant":
        name, candidates = infer(counts)
        source = "callouts" if name else ""
    elif 1 < len(direct) <= 3:
        candidates = sorted(direct)
    if game == "valorant":
        layout = minimap.consensus(samples)
        if layout:
            if (name and layout != name) or (candidates and layout not in candidates):
                candidates = sorted({layout, name, *candidates} - {""})
                name, source = "", ""
            else:
                source = "minimap + callouts" if source == "callouts" or candidates else "minimap"
                name, candidates = layout, []
    if not direct and game == "marvel rivals":
        inferred = [arena for arena,n in objectives.items() if n >= 3]
        if len(inferred) == 1:
            name, source = inferred[0], "objective"
    printed = extra.get("map", "")
    if game == "marvel rivals" and printed and (set(direct) | {name}) - {"", printed}:
        # The last result screen and the next loading screen name two matches.
        extra["candidates"] = {printed, name, *direct} - {""}
    if extra.get("candidates"):
        name, source, candidates = "", "", sorted(extra["candidates"])
    elif printed:
        name, source, candidates = printed, extra["source"], []
    code = _island(islands)
    if code in CORPUS["islands"]:
        name, source = CORPUS["islands"][code], "island code"
    seen = {m for m, n in modes.items() if n >= 2}
    if extra.get("modes") or extra.get("activities"):
        # A vote or a menu lists several modes. The game in progress has one.
        seen = seen - PLAYED | set(extra.get("modes", []))
    # The targeted reader already settled which side of a kill cam counts.
    tasks = extra.get("objectives") or [task for task, n in tasks.items() if n >= 3]
    facts = {name: extra[name] for name in FACTS if extra.get(name)}
    return dict(map=name, map_source=source, map_candidates=candidates, areas=spans,
                objectives=tasks,
                days=extra.get("days") or [day for day,n in days.items() if n>=3],
                positions=extra.get("positions") or [pos for pos,n in coordinates.items() if n>=2][:5],
                island_code=code,
                modes=sorted(m.title() for m in seen), race_name=extra.get("race_name", ""), **facts)


def describe(game, name, info):
    g = game_key(game)
    row = CORPUS["maps"].get(g, {}).get(name, {})
    allowed = CORPUS["callouts"].get(name) if g == "valorant" else None
    spans = [s for s in info.get("areas", []) if not allowed or s["name"] in allowed]
    return dict(areas=spans, modes=info.get("modes", []), setting=row.get("setting") or "",
                objectives=info.get("objectives", []), positions=info.get("positions", []),
                days=info.get("days", []),
                map_candidates=[] if name else info.get("map_candidates", []),
                **{fact: info[fact] for fact in FACTS if info.get(fact)})
