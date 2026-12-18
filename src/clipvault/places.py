"""Offline map vocabulary and callout model. Never feed speech into this module."""
from __future__ import annotations

import json
import re
from collections import Counter, defaultdict
from pathlib import Path
from unicodedata import normalize

from clipvault import minimap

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
    spans = _sightings(rows)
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
    codes = [code for code, n in islands.items() if n >= 3]
    if len(codes) == 1 and codes[0] in CORPUS["islands"]:
        name, source = CORPUS["islands"][codes[0]], "island code"
    return dict(map=name, map_source=source, map_candidates=candidates, areas=spans,
                objectives=[task for task,n in tasks.items() if n>=3],
                days=[day for day,n in days.items() if n>=3],
                positions=[pos for pos,n in coordinates.items() if n>=2][:5],
                island_code=codes[0] if len(codes) == 1 else "",
                modes=sorted(m.title() for m,n in modes.items() if n >= 2))


def describe(game, name, info):
    g = game_key(game)
    row = CORPUS["maps"].get(g, {}).get(name, {})
    allowed = CORPUS["callouts"].get(name) if g == "valorant" else None
    spans = [s for s in info.get("areas", []) if not allowed or s["name"] in allowed]
    return dict(areas=spans, modes=info.get("modes", []), setting=row.get("setting") or "",
                objectives=info.get("objectives", []), positions=info.get("positions", []),
                days=info.get("days", []),
                map_candidates=[] if name else info.get("map_candidates", []))
