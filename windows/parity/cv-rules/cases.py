"""Asks Python. See ../generate.py for the format.

The public cases are every call that the Python tests make to these modules, and clips
made by changing the tests' own samples at random. The private ones add many more of
those and the text the vision model read in real clips.

Python orders sets of text differently in each process. A case whose answer depends on
that has no right answer, so it is asked in several processes and left out.
"""
from __future__ import annotations

import contextlib
import copy
import dataclasses
import json
import os
import random
import re
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from clipvault import (details, game_names, games, hud, notices, organize, places, player_events, screen, synthesis, taxonomy, titles)
from clipvault.domain import ClipEvidence

TESTS = Path(__file__).resolve().parents[3] / "tests"
INTERVAL = 3.0


def evidence(row):
    return ClipEvidence(**row)


def timed(samples):
    return [dict(sample, time=float(sample["time"])) for sample in samples]


class Reader:
    def __init__(self, names):
        self.names, self.asked = list(names), []

    def analyze(self, paths, prompt):
        self.asked.append(list(paths))
        return ClipEvidence(game=self.names.pop(0) if self.names else "Unknown")


def identify(row):
    """The frames are numbers. Larger versions of them are the same numbers with a letter."""
    reader, asked = Reader(row["answers"]), []
    pages = row.get("pages")

    def stills(chosen):
        asked.append(["stills", *chosen])
        return [f"s{path}" for path in chosen] if pages is not None else []

    inner = {name: getattr(games, name) for name in ("_read_pages", "_closer")}
    games._read_pages = lambda paths: pages[:len(paths)] if paths and pages else []
    games._closer = lambda paths: [f"c{path}" for path in paths]
    try:
        found = games.identify(row["filename"], row["recording"], list(range(row["frames"])), reader,
                               folders=row.get("folders", ""), stills=stills)
    finally:
        for name, function in inner.items():
            setattr(games, name, function)
    return [found, reader.asked, asked]


def agree(votes):
    title, count, others, one = game_names.agree(votes)
    return [title, count, others, bool(one)]


def finish(row, facts):
    """Everything the pipeline and the library make of a clip's facts."""
    segments, game, duration = [evidence(part) for part in row["segments"]], row["game"], row["duration"]
    facts = hud.corroborate(facts, segments, row["interval"])
    facts = dict(hud.recorded(facts, row["recording"]), game_source="recorder")
    merged = synthesis.merge_clip_evidence(segments)
    tags = taxonomy.TaxonomyEngine().classify(merged, game).to_dict()
    metadata = synthesis.synthesize(row["filename"], merged, row["transcript"], duration, "thumb.jpg",
                                    governed_tags=list(tags["tags"]))
    metadata = hud.describe(metadata, game, row["recording"], facts, duration)
    events = metadata["highlights"]["events"]
    return {"hud": facts, "tags": tags, "metadata": metadata, "rules": sorted(organize.rules(game, events)),
            "sections": details.sections(dict(metadata, filename=row["filename"]))}


def clip(row):
    segments = [evidence(part) for part in row["segments"]]
    callouts = None if row["callouts"] is None else Counter(row["callouts"])
    raw = hud.pack(row["samples"])
    facts = hud.analyze(row["samples"], row["game"], callouts, segments=segments, interval=row["interval"])
    again = hud.analyze(hud.unpack(raw), row["game"], segments=segments, interval=row["interval"])
    return {"again": again} | finish(row, dict(facts, raw=raw))


ASK = {
    "clip": clip,
    "stored": lambda row: finish(row, row["hud"]),
    "analyze": lambda row: hud.analyze(
        row["samples"], row["game"], None if row["callouts"] is None else Counter(row["callouts"]),
        segments=[evidence(part) for part in row["segments"]], interval=row["interval"]),
    "corroborate": lambda row: hud.corroborate(
        row["hud"], [evidence(part) for part in row["segments"]], row["interval"]),
    "describe": lambda row: hud.describe(
        row["metadata"], row["game"], row["recording"], row["hud"], row["duration"]),
    "identify": identify,
    "pack": hud.pack,
    "recorded": lambda row: hud.recorded(*row),
    "notice": lambda row: [notices.victim(row[0], row[1]), notices.meaning(*row)],
    "unpack": lambda row: [{"time": s["time"], "text": s["text"], "signals": {
        k: v for k, v in s.items() if k not in {"time", "text"}}} for s in hud.unpack(row)],
    "normalize": hud.normalize,
    "classify": hud.classify,
    "award": hud._award,
    "title": lambda row: titles.clip_title(*row),
    "level": titles.level,
    "rules": lambda row: sorted(organize.rules(*row)),
    "icon": organize.game_icon,
    "won": lambda row: organize.match_won(*row),
    "definition": lambda row: taxonomy.TaxonomyEngine().definition(),
    "tags": lambda row: taxonomy.TaxonomyEngine().classify(evidence(row[0]), row[1]).to_dict(),
    "sections": details.sections,
    "game name": synthesis.game_from_filename,
    "synthesize": lambda row: synthesis.synthesize(
        row[0], evidence(row[1]), row[2], row[3], row[4], governed_tags=row[5]),
    "merge": lambda row: dataclasses.asdict(synthesis.merge_clip_evidence([evidence(part) for part in row])),
    "game": lambda name: [games.key(name), games.canonical(name), games.family(name), games.instruction(name),
                          places.game_key(name)],
    "same": lambda row: games.same(*row),
    "answer": games.answer,
    "known titles": lambda row: list(games.known_titles()),
    "from segments": lambda row: games.from_segments(row[0], [ClipEvidence(game=game) for game in row[1]]),
    "agree": agree,
    "name": lambda name: [game_names.words(name), list(game_names.series(name)), bool(game_names.distinct(name)),
                          game_names.without_edition(name), game_names.single(name, games.known_titles())],
    "alike": lambda row: game_names.alike(*row),
    "on screen": lambda pages: [game_names.on_screen(pages, games.known_titles()),
                                [bool(game_names.desktop(page)) for page in pages]],
    "supports": lambda row: game_names.supports(*row),
    "mentioned": lambda row: game_names.mentioned(*row, games.known_titles()),
    "written": lambda row: [*games.written(*row), games.label_key(*row)],
    "place": places.key,
    "maps": lambda row: places.MAPS,
    "titled": lambda row: places.titled(row[0], row[1], [evidence(part) for part in row[2]]),
    "killer": lambda row: places.killer(*row),
    "labels": lambda row: list(places.labels(row)),
    "infer": lambda row: list(places.infer(Counter(row))),
    "read": lambda row: places.read(row[0], row[1], Counter(row[2])),
    "place facts": lambda row: places.describe(*row),
    "screen": lambda row: screen.interpret(row[0], row[1], places.CORPUS),
    "closest": lambda row: player_events.closest(*row),
    "named": lambda row: player_events.named(*row),
    "clean name": player_events.clean_name,
    "minecraft": player_events.minecraft_death,
    "unproven": lambda row: list(player_events.unproven(row)),
    "transitions": player_events.transitions,
}


def ask(kind, value):
    """The answer as JSON text, or None where Python fails."""
    try:
        return json.dumps(ASK[kind](json.loads(json.dumps(value))), allow_nan=False)
    except Exception:
        return None


def settle(cases):
    """Drop the cases with no single answer and say how many there were."""
    cases = list(cases)
    asked = "\n".join(json.dumps([kind, value]) for _, kind, value in cases)
    answers = []
    for seed in range(6):
        environment = os.environ | {"PYTHONHASHSEED": str(seed), "PYTHONPATH": os.pathsep.join(sys.path)}
        done = subprocess.run([sys.executable, __file__], input=asked, capture_output=True, text=True,
                              env=environment)
        if done.returncode:
            raise SystemExit("A process that asks Python failed.")
        answers.append([json.loads(line) for line in done.stdout.splitlines()])
    failed, unsettled = Counter(), Counter()
    for (name, kind, value), *found in zip(cases, *answers, strict=True):
        if None in found:
            failed[name] += 1
        elif len(set(found)) > 1:
            unsettled[name] += 1
        else:
            yield name, kind, value, json.loads(found[0])
    for name in dict.fromkeys(name for name, *_ in cases):
        print(f"  {name}: Python fails on {failed[name]} cases and has several answers to {unsettled[name]}")


# What the Python tests ask

def plain(segments):
    return [dataclasses.asdict(part) for part in segments]


def counts(callouts):
    return None if callouts is None else dict(callouts)


def analyze_call(samples, game, callouts=None, *, segments=(), interval=3):
    return {"samples": timed(samples), "game": game, "callouts": counts(callouts), "segments": plain(segments),
            "interval": float(interval)}


def synthesize_call(filename, evidence, transcript, duration, thumbnail_path, governed_tags=None):
    return [filename, dataclasses.asdict(evidence), transcript, float(duration), "thumb.jpg", governed_tags]


TRACED = [
    (hud, "analyze", "analyze", analyze_call),
    (hud, "corroborate", "corroborate", lambda facts, segments, seconds: {
        "hud": facts, "segments": plain(segments), "interval": float(seconds)}),
    (hud, "describe", "describe", lambda metadata, game, recording, facts, duration: {
        "metadata": metadata, "game": game, "recording": recording, "hud": facts, "duration": float(duration)}),
    (hud, "recorded", "recorded", lambda facts, recording: [facts, recording]),
    (notices, "meaning", "notice", lambda game, line, capitals: [game, line, bool(capitals)]),
    (hud, "pack", "pack", timed),
    (hud, "unpack", "unpack", lambda raw, interval=.5: raw),
    (hud, "normalize", "normalize", lambda text: text),
    (hud, "classify", "classify", lambda text: text),
    (hud, "_award", "award", lambda text: text),
    (titles, "clip_title", "title", lambda game, name, when, events, facts: [game, name, when, events, facts]),
    (titles, "level", "level", lambda event: event),
    (organize, "rules", "rules", lambda game, events: [game, events]),
    (organize, "game_icon", "icon", lambda game: game),
    (organize, "match_won", "won", lambda event, game: [event, game]),
    (details, "sections", "sections", lambda row: row),
    (synthesis, "game_from_filename", "game name", lambda name: name),
    (synthesis, "synthesize", "synthesize", synthesize_call),
    (synthesis, "merge_clip_evidence", "merge", plain),
    (games, "canonical", "game", lambda name: name or ""),
    (games, "family", "game", lambda name: name),
    (games, "same", "same", lambda label, layout: [label, layout]),
    (games, "answer", "answer", lambda text: text),
    (games, "from_segments", "from segments", lambda found, parts: [found, [part.game for part in parts]]),
    (game_names, "agree", "agree", list),
    (game_names, "series", "name", lambda name: name),
    (game_names, "without_edition", "name", lambda text: text),
    (game_names, "distinct", "name", lambda title: title),
    (game_names, "alike", "alike", lambda a, b: [a, b]),
    (game_names, "on_screen", "on screen", lambda pages, known: pages),
    (game_names, "supports", "supports", lambda screen, title: [list(screen), title]),
    (game_names, "mentioned", "mentioned", lambda title, text, known: [title, text]),
    (games, "label_key", "written", lambda filename, recording: [filename, recording]),
    (places, "key", "place", lambda value: value),
    (places, "titled", "titled", lambda game, place, segments: [game, place, plain(segments)]),
    (places, "killer", "killer", lambda game, text: [game, text]),
    (places, "labels", "labels", lambda row: row),
    (places, "infer", "infer", counts),
    (places, "read", "read", lambda game, samples, counted: [game, timed(samples), counts(counted)]),
    (places, "describe", "place facts", lambda game, name, info: [game, name, info]),
    (screen, "interpret", "screen", lambda game, samples, corpus: [game, timed(samples)]),
    (player_events, "closest", "closest", lambda text, names, minimum=.8: [text, list(names), minimum]),
    (player_events, "named", "named", lambda name, text: [name, text]),
    (player_events, "clean_name", "clean name", lambda text: text),
    (player_events, "minecraft_death", "minecraft", list),
    (player_events, "unproven", "unproven", timed),
    (player_events, "transitions", "transitions", timed),
]


def traced():
    """Runs the Python tests and yields each different question they put to these modules."""
    import pytest

    found, inside = {}, []

    def note(kind, value):
        with contextlib.suppress(TypeError, ValueError, KeyError, AttributeError):
            text = json.dumps(value, allow_nan=False)
            # Folders of the test run differ each time.
            if len(text) < 40_000 and not re.search(r"/private/|/Users/|/tmp/|/var/|pytest-", text):
                found.setdefault((kind, text), json.loads(text))

    def watch(module, name, kind, value):
        inner = getattr(module, name)

        def outer(*args, **options):
            with contextlib.suppress(TypeError, ValueError, KeyError, AttributeError):
                note(kind, value(*args, **options))
            return inner(*args, **options)

        setattr(module, name, outer)
        # Some modules import the function itself.
        others = [m for n, m in sys.modules.items() if n.startswith("clipvault.") and getattr(m, name, None) is inner]
        for other in others:
            setattr(other, name, outer)
        inside.append((module, name, inner, others))

    inner_identify, inner_classify = games.identify, taxonomy.TaxonomyEngine.classify

    def watch_identify(filename, recording, frames, vision, check_cancel=lambda: None, *,
                       folders="", stills=None):
        answers, pages = [], []

        def watch_pages(paths):
            found = reading(paths)
            pages.append(found)
            return found

        class Listener:
            def analyze(self, *asked):
                answer = vision.analyze(*asked)
                answers.append(answer.game)
                return answer

        reading, games._read_pages = games._read_pages, watch_pages
        try:
            result = inner_identify(filename, recording, frames, Listener(), check_cancel,
                                    folders=folders, stills=stills)
        finally:
            games._read_pages = reading
        note("identify", {"filename": filename, "recording": recording, "frames": len(frames),
                          "answers": answers, "folders": folders, "pages": pages[0] if pages else None})
        return result

    def watch_tags(engine, seen, game):
        if engine.version == taxonomy.TaxonomyEngine().version:
            note("tags", [dataclasses.asdict(seen), game])
        return inner_classify(engine, seen, game)

    import clipvault.pipeline  # noqa: F401  Loads every module that imports one of these.
    import clipvault.server  # noqa: F401
    for row in TRACED:
        watch(*row)
    games.identify, taxonomy.TaxonomyEngine.classify = watch_identify, watch_tags
    files = "context event_accuracy notices game_context game_identification games highlights organize recorders " \
            "round_results synthesis taxonomy titles search".split()
    try:
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(sys.stderr):
            pytest.main(["-q", "-p", "no:cacheprovider", "--basetemp", str(Path(folder) / "pytest-run"),
                         *(str(TESTS / f"test_{name}.py") for name in files)])
    finally:
        games.identify, taxonomy.TaxonomyEngine.classify = inner_identify, inner_classify
        for module, name, inner, others in reversed(inside):
            for owner in (module, *others):
                setattr(owner, name, inner)
    kinds = {}
    for (kind, _), value in sorted(found.items(), key=lambda item: item[0]):
        kinds.setdefault(kind, []).append(value)
    return kinds


# Clips made up from the tests' samples

# What a vision model answers for a game, and what stands on screens.
ANSWERS = """Unknown|unknown game|N/A|n/a (menu)|Not sure|Possibly Valorant|No game visible|None|null|Video Game|Main Menu
First-Person Shooter|Google Chrome|Steam|Discord|Valorant|VALORANT|Valorant (PC)|"Valorant"|Valorant™|Valorant or CS2
Counter-Strike 2|CS2|CS:GO|Counter-Strike: Global Offensive|Counter-Strike|Counter Strike: Source 2|Overwatch|Overwatch 2
Marvel Rivals|Fortnite|Fortnite: Battle Royale|Fortnite Chapter 5|Forza Horizon 5|Forza Horizon 4|Forza Horizon|FH5
Call of Duty: Warzone|Call of Duty: Modern Warfare III|Call of Duty|The Witcher 3: Wild Hunt|Witcher 3|Witcher III
The Legend of Zelda|Zelda, Breath of the Wild|Example Arena|Example Arena 2|Example Arena II|Example Arena - Reborn
Example Arena Deluxe Edition|Example Arena, Early Access|Example Arena/Other Game|Minecraft Java Edition|Minecraft: Demo
Rainbow Six Siege|Tom Clancy's Rainbow Six Siege|R6|GTA 5|Grand Theft Auto V|GTA Online|PUBG: Battlegrounds|Pokémon Red
Pokemon Blue|No Man’s Sky|Baldur's Gate 3|Command & Conquer|Peak|Control|Rust|日本語のゲーム|Ünï Game|Halo Infinite|Halo 3
Battlefield 2042|Battlefield V|Dead by Daylight|League of Legends|Dota 2|Rocket League|Among Us|Elden Ring|Lethal Company
Truth or Dare|Papers, Please|Need for Speed Heat|F1 23|F1 24|EA Sports FC 25|FIFA 23|Hades II|Hades|Roblox""".replace(
    "\n", "|").split("|")
SHOWN = """spike planted|SPIKE PLANTED|Counter-Terrorists Win|The bomb has been planted|Victory Royale|#1 VICTORY ROYALE
PLAY OF THE GAME|Epic Save!|has made the advancement|Los Santos Customs|Welcome to Summoner's Rift|Google Chrome
Recycle Bin|www.example.com|https://example.com|Subscribe|VALORANT|Example Arena|EXAMPLE ARENA 2|Marvel Rivals
Overwatch 2|Minecraft|Rust|PEAK|Control|12|3/5|Hello there|ROUND 3|Emergency Meeting|Profit quota|Guardian down
V-Bucks|FORZA HORIZON 5|Forza Horizon|Rainbow Six Siege|The Witcher 3""".replace("\n", "|").split("|")
PLACES = """clip|2026-01-04 10-20-30|Valorant|valorant ace|Example Arena|Example Arena 2 clip|cs2 clutch|R6 with friends
Videos|Captures|Minecraft survival|rust raid|my best peak moments|Overwatch vs Valorant|Forza Horizon 5|gta online
The Witcher III|untitled|Marvel_Rivals_win""".replace("\n", "|").split("|")
GAMES = ("Valorant", "Fortnite", "Overwatch", "Overwatch 2", "Marvel Rivals", "Minecraft", "Marathon", "Among Us",
         "Forza Horizon 6", "Gamble With Your Friends", "Rocket League", "Roblox", "Counter-Strike 2", "Unknown",
         "Example Arena", "PEAK", "Vein", "Rainbow Six Siege")
NOTICED = ("GTA V", "Red Dead Redemption 2", "Elden Ring", "Apex Legends", "Call of Duty", "Rust", "PUBG", "Halo 3")
LINES = """ACE|CLUTCH|TEAM ACE|WON|LOST|VICTORY|DEFEAT|MATCH POINT|OVERTIME|BUY PHASE|ENEMY TEAM ELIMINATED|TEAM ELIMINATED
ROUND TEAM ELIMINATED|SPIKE PLANTED|SPIKE DEFUSED|BOMB PLANTED|MATCH REPLAY|QUICK MATCH|YOU DIED|You died|Respawn
ELIMINATED BY sample|Killed by: sample|YOU WERE ELIMINATED BY sample|ELIMINATED sample|YOU ELIMINATED sample
YOU ELIMINATED sample 100|ASSISTED sample|TEAM KILL!|DOUBLE ELIM!|TRIPLE KILL|VICTORY ROYALE|#1 VICTORY ROYALE
SPECTATING sample|KILL CAM|GOAL +100|SAVE|ASSIST +50|You scored|1ST PLACE|FINISHED 1ST|PERSONAL BEST|DRIFT
Target 1:07.530|MAP EXAMPLE YARD|map sample ridge|ROUND 3|ROUND 12|Day 12|DAY 3|LEVEL UP|Achievement unlocked
Advancement Made!|FLAWLESS|THRIFTY|sample fell from a high place|sample was slain by Zombie|Player was shot by Skeleton
PLACED #1|YOU PLACED #7|1234-5678-9012|STORM EYE CLOSING|NEW STORM CIRCLE|TIMED CHALLENGE|first place|12|3/5|0:45
you fragged sample|you clutched|WASTED|YOU DIED|You killed sample with M416|ELIMINATED sample|sample killed you
ENEMY KILLED|YOU ARE THE CHAMPIONS|VICTORY ACHIEVED|DOUBLE KILL|DEAD|You have slain sample 120 m|ATTACK|DEFEND|ESCORT|CAPTURE THE OBJECTIVE|POINT A|LAP 2/3|POSITION 3/12""".replace(
    "\n", "|").split("|")
EVENTS = """kill|kill|kill|kill|death|death|victory|defeat|ace|clutch|team ace|assist|double kill|triple kill|goal|save
match point|buy phase|round start|spike planted|spike defused|bomb defused|team wipe|advancement|achievement|drift
near miss|first place|finish|personal best|match replay|quick match|overtime|level up|knockdown|timed challenge""".replace(
    "\n", "|").split("|")
SWAPS = {"o": "0", "0": "O", "i": "l", "l": "1", "I": "l", "e": "c", "s": "5", "S": "5", "a": "o", "m": "rn",
         "T": "7", "B": "8", "g": "9", " ": "", "'": "’", "E": "F", "D": "O"}


class Maker:
    """Seeded changes to samples of the tests."""

    def __init__(self, kinds, seed):
        self.rng = random.Random(seed)
        self.seeds = [row for row in kinds["analyze"] if row["samples"]]
        self.lines = sorted({line for row in self.seeds for s in row["samples"] for line in s["text"]}) + LINES
        self.names = []
        self.walk(places.CORPUS)
        self.signals = {}
        for row in self.seeds:
            for sample in row["samples"]:
                for name in sample.keys() - {"time", "text"}:
                    self.signals.setdefault(row["game"].casefold(), []).append((name, sample[name]))
        for values in self.signals.values():
            values.sort(key=lambda pair: json.dumps(pair))
        self.recordings = [row["recording"] for row in kinds["describe"]] + [{}]
        self.segments = [part for row in self.seeds for part in row["segments"]]

    def walk(self, value):
        if isinstance(value, dict):
            for name, inner in value.items():
                self.names.append(name)
                self.walk(inner)
        elif isinstance(value, list):
            for inner in value:
                self.walk(inner)
        elif isinstance(value, str) and len(value) < 60:
            self.names.append(value)

    def misread(self, line):
        letters = list(line)
        for _ in range(self.rng.randint(1, 2)):
            if letters:
                i = self.rng.randrange(len(letters))
                letters[i] = self.rng.choice((SWAPS.get(letters[i], letters[i]), "", letters[i].swapcase(),
                                              letters[i] + self.rng.choice(".-|'! é")))
        return "".join(letters)

    def line(self):
        line = self.rng.choice(self.rng.choice((self.lines, self.lines, LINES, self.names)))
        change = self.rng.random()
        return (self.misread(line) if change < .2 else line.upper() if change < .35 else
                line.title() if change < .4 else line)

    def number(self, value):
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            return value
        return max(0, value + self.rng.choice((-1, 0, 0, 1, 1, 2)))

    def vary(self, value):
        """A signal with slightly different numbers and letters."""
        if isinstance(value, dict):
            return {name: self.vary(inner) for name, inner in value.items()}
        if isinstance(value, list):
            return [self.vary(inner) for inner in value]
        if isinstance(value, str):
            return self.misread(value) if self.rng.random() < .1 else value
        return self.number(value) if self.rng.random() < .3 else value

    def notice(self, samples, game):
        """A line that stays for some samples, sometimes with a gap."""
        rng, line, first = self.rng, self.line(), self.rng.randrange(len(samples))
        for sample in samples[first:first + rng.choice((1, 2, 2, 3, 4, 8, 20))]:
            if rng.random() < .85:
                shown = line if rng.random() < .9 else self.misread(line)
                sample["text"].insert(rng.randint(0, len(sample["text"])), shown)

    def signal(self, samples, game):
        pool = self.signals.get(game.casefold())
        if pool:
            name, value = self.rng.choice(pool)
            first = self.rng.randrange(len(samples))
            for sample in samples[first:first + self.rng.choice((1, 2, 3, 6))]:
                sample[name] = self.vary(value)

    def samples(self, game):
        rng = self.rng
        same = [row for row in self.seeds if row["game"].casefold() == game.casefold()] or self.seeds
        rows = []
        for _ in range(rng.choice((1, 1, 2, 3))):
            rows += copy.deepcopy(rng.choice(same)["samples"])[:60]
            rows += [{"text": []} for _ in range(rng.choice((0, 0, 2, 5, 30)))]
        for _ in range(rng.randint(1, 8)):
            i = rng.randrange(len(rows))
            change = rng.randrange(9)
            if change == 0 and len(rows) > 3:
                del rows[i:i + rng.randint(1, 3)]
            elif change == 1:
                rows[i:i] = copy.deepcopy([rows[i]] * rng.randint(1, 4))
            elif change == 2:
                part = rows[i:i + 5]
                rng.shuffle(part)
                rows[i:i + 5] = part
            elif change == 3:
                rows[i]["text"] = [self.misread(line) for line in rows[i]["text"]]
            elif change == 4:
                self.signal(rows, game)
            elif change == 5:
                for name in [name for name in rows[i] if name not in {"time", "text"}][:1]:
                    del rows[i][name]
            elif change == 6:
                rng.shuffle(rows[i]["text"])
            else:
                self.notice(rows, game)
        return [dict(row, time=i / 2) for i, row in enumerate(rows[:140])] or [{"time": 0.0, "text": []}]

    def segment(self, samples):
        rng, shown = self.rng, [line for sample in samples for line in sample["text"]]
        if self.segments and rng.random() < .1:
            return copy.deepcopy(rng.choice(self.segments))
        some = [line for line in shown if rng.random() < .5][:6]
        some += [self.line() for _ in range(rng.choice((0, 0, 0, 1, 2)))]
        if some and rng.random() < .1:
            some.append("\n".join(some[:2]))
        notable = [f"{rng.choice(('kill', 'Death', 'goal', 'ace', 'clutch', 'other'))}|{line}"
                   for line in some if rng.random() < .2]
        words = "fight chase build drive race win kill explore boss stealth funny car dance menu shop".split()
        return dataclasses.asdict(ClipEvidence(
            game=rng.choice(("Unknown", "", "Example Arena", "Valorant")), scene=" ".join(rng.sample(words, 3)),
            action=" ".join(rng.sample(words, 2)), characters=[self.line()] if rng.random() < .2 else [],
            locations=[self.line() for _ in range(rng.choice((0, 0, 1, 2)))] + some[:1],
            onscreen_text=some, notable=notable, tags=rng.sample(words, 2)))

    def clip(self):
        rng = self.rng
        game = rng.choice(GAMES + ("Valorant", "Fortnite", "Overwatch", "Marvel Rivals", "Minecraft"))
        samples = self.samples(game)
        callouts = None
        if rng.random() < .3:
            callouts = {hud.normalize(rng.choice(self.names)): rng.randint(1, 5) for _ in range(rng.randint(1, 6))}
        return {"filename": f"{game}__2026-01-0{rng.randint(1, 9)}__10-20-30.mp4", "game": game, "samples": samples,
                "callouts": callouts, "segments": [self.segment(samples[i:i + 6]) for i in range(0, len(samples), 6)
                                                   ] if rng.random() < .8 else [],
                "interval": INTERVAL, "recording": copy.deepcopy(rng.choice(self.recordings)),
                "duration": max(.5, len(samples) / 2 - rng.choice((0, .25, 1.0))),
                "transcript": rng.choice(("", "Sample words are spoken here. " * rng.randint(1, 20)))}

    def marked(self, facts):
        """What a recorder may have saved beside these events."""
        rng = self.rng
        times = [event["start"] for event in facts] + [rng.choice((0.0, 4.5, 20.0, 60.0))]
        names = ("Kill", "kills", "Death", "Round won", "Victory", "Double Kill", "Clip saved", "Eliminated", "Assist",
                 "Goal", "Match lost", "ACE", "Enemy killed")
        return {"media": {"markers": [{"name": rng.choice(names), "start": max(0, rng.choice(times) + rng.choice(
            (0, .4, -2, 3, 12, 24)))} for _ in range(rng.randint(0, 5))]}}

    def event(self, start):
        rng = self.rng
        kind = rng.choice(EVENTS)
        event = {"type": kind, "start": start, "source": rng.choice(("HUD", "vision", "HUD + vision", "personal award")),
                 "scope": rng.choice(("player", "match", "round")), "title": rng.choice(
                     (kind.capitalize(), f"Match {kind}", "Round won", "Victory Royale", kind.title()))}
        for name, values, chance in (
                ("area", ("A Site", "A Main", "B Site", "C Long", "C Cubby", "Mid", "Tilted"), .5),
                ("owner", ("you", "teammate", "enemy"), .3), ("detail", ("Jett", "Zombie", "Lava", "sample"), .4),
                ("result", ("match", "round"), .3), ("level", ("match", "round", "round 3"), .3),
                ("map", ("Ascent", "", "Bind"), .1)):
            if rng.random() < chance:
                event[name] = rng.choice(values)
        return event

    def events(self):
        rng, start = self.rng, 0.0
        found = []
        for _ in range(rng.choice((0, 1, 1, 2, 2, 3, 4, 5, 7, 10))):
            start += rng.choice((0.0, .5, 1.0, 1.5, 3.0, 5.0, 8.0, 20.0, 45.0))
            found.append(self.event(start))
        return found

    def facts(self):
        rng, start, areas = self.rng, 0.0, []
        for _ in range(rng.randint(0, 4)):
            start += rng.choice((0.0, 2.0, 10.0))
            areas.append({"name": rng.choice(("A Site", "A Main", "B Site", "B Hall", "Mid")), "start": start,
                          "end": start + rng.choice((1.0, 5.0, 30.0))})
        extra = copy.deepcopy(rng.choice(self.titles))
        return extra | ({"areas": areas} if areas else {})

    def title(self):
        rng = self.rng
        game = rng.choice(GAMES)
        name = rng.choice(("", "", "Ascent", "Pearl", "King's Row", "Example Yard"))
        return [game, name, rng.choice(("", "2026-01-04T10:20:30", "2026-01-04")), self.events(), self.facts()]


def made_names(seed, count):
    """Answers of a vision model that agree in some clips and not in others."""
    rng = random.Random(seed)
    for text in dict.fromkeys(ANSWERS + SHOWN + PLACES):
        yield "made games", "name", text
        yield "made games", "answer", text
        yield "made games", "game", text

    def answers(most):
        some = rng.sample(ANSWERS, rng.choice((1, 1, 2, 2, 3, 5)))
        return [rng.choice(some + some[:1] * 2 + ["Unknown"]) for _ in range(rng.randint(0, most))]

    def pages():
        lines = rng.sample(SHOWN, rng.choice((1, 2, 5)))
        return [[rng.choice(lines) for _ in range(rng.choice((0, 1, 1, 2, 4)))] for _ in range(rng.randint(0, 6))]

    def votes(most):
        return [title for title in map(games.answer, answers(most)) if title]

    for _ in range(count):
        hint, folders = rng.choice(PLACES), " ".join(rng.sample(PLACES, rng.choice((0, 0, 1, 2))))
        source = {"evidence": "file name", "game_evidence": rng.choice(("filename", "folder")),
                  "game": rng.choice(("", hint, rng.choice(GAMES), games.answer(rng.choice(ANSWERS))))}
        if rng.random() < .3:
            source["guessed"] = True
        if rng.random() < .3:
            source["detected"] = True
        recording = {"game": rng.choice(("", "", "", hint, rng.choice(GAMES)))}
        if rng.random() < .7:
            recording["media"] = {"source": source}
        yield "made games", "identify", {
            "filename": f"{hint}.mp4", "recording": recording, "frames": rng.choice((0, 1, 2, 3, 5, 9, 20, 40)),
            "answers": answers(6), "folders": folders, "pages": rng.choice((None, pages(), pages(), pages()))}
        yield "made games", "agree", votes(6)
        yield "made games", "on screen", pages()
        yield "made games", "supports", [votes(3), games.answer(rng.choice(ANSWERS)) or "Valorant"]
        yield "made games", "mentioned", [games.answer(rng.choice(ANSWERS)) or "Valorant", f"{hint} {folders}"]
        found = {"game": rng.choice(("Unknown", "Unknown", "Unknown", "Valorant")), "family": "general",
                 "source": rng.choice(("unresolved", "unresolved", "unresolved", "conflict"))}
        yield "made games", "from segments", [found | rng.choice(({}, {
            "votes": votes(3), "screen": sorted(set(votes(2))), "pictures": rng.choice((1, 3, 20))})), answers(9)]


def made(kinds, seed, clips, small):
    maker = Maker(kinds, seed)
    maker.titles = [row[4] for row in kinds["title"]]
    for _ in range(clips):
        yield "made clips", "clip", maker.clip()
    for _ in range(small):
        row = maker.title()
        yield "made titles", "title", row
        yield "made titles", "rules", [row[0], row[3]]
        yield "made titles", "recorded", [{"events": row[3], "game": row[0]}, maker.marked(row[3])]
        name, line = maker.rng.choice(maker.names), maker.line()
        yield "made words", "classify", line
        yield "made words", "award", line
        yield "made words", "notice", [maker.rng.choice(GAMES + NOTICED), hud.normalize(line), maker.rng.random() < .5]
        yield "made words", "killer", [row[0], maker.line()]
        yield "made words", "named", [name, maker.misread(name)]
        yield "made words", "closest", [maker.misread(name), maker.rng.sample(maker.names, 12) + [name], .8]
        yield "made words", "game", maker.misread(maker.rng.choice(GAMES))
        yield "made words", "place", line
        yield "made words", "minecraft", [maker.line(), "You died!", maker.line()]
        yield "made words", "infer", {maker.misread(n) if maker.rng.random() < .1 else n: maker.rng.randint(1, 4)
                                      for n in maker.rng.sample(maker.names, maker.rng.randint(2, 6))}


def few(rng, values, most):
    return values if len(values) <= most else [values[i] for i in sorted(rng.sample(range(len(values)), most))]


def banners():
    """A Marvel Rivals result counts only if the vision model read it at the same time."""
    for shown in ({"banner": "victory"}, {"banner": "defeat"}, {"banner": "victory", "text": ["VICTORY"]},
                  {"banner": "victory", "text": ["SPECTATING"]}):
        for said in ([], ["Victory", "MVP"], ["DEFEAT"]):
            for group in (0, 1, 2):
                samples = [{"time": i / 2, "text": [], **(shown if 7 <= i < 10 else {})} for i in range(14)]
                parts = [{"onscreen_text": said if i == group else []} for i in range(3)]
                yield "banners", "clip", {
                    "filename": "paper.mp4", "game": "Marvel Rivals", "segments": parts, "interval": 3, "recording": {},
                    "duration": 7.0, "transcript": "", "samples": samples, "callouts": None}


def public():
    kinds = traced()
    rng = random.Random(2)
    asked = [("tests", kind, value) for kind, values in kinds.items() for value in few(rng, values, 300)]
    asked += [("tests", "definition", None), ("tests", "maps", None), ("tests", "known titles", None)]
    yield from settle(asked + list(made(kinds, 3, 250, 150)) + list(made_names(6, 250)) + list(banners()))


def private(library):
    kinds = traced()
    asked = list(made(kinds, 4, 6000, 4000)) + list(made_names(7, 5000))
    maker = Maker(kinds, 5)
    segments, stored = {}, {}
    for owner, text in library.artifacts("vision-segment-%"):
        segments.setdefault(owner, []).append(json.loads(text))
    for stage in ("probe", "game-identification", "hud", "transcript"):
        for owner, text in library.artifacts(stage):
            stored.setdefault(owner, {})[stage] = json.loads(text)
    fields = {field.name for field in dataclasses.fields(ClipEvidence)}
    for row in library.db.execute("SELECT id,filename,game,duration FROM clips ORDER BY id"):
        if row["id"] not in library.clips:
            continue
        found, parts = stored.get(row["id"], {}), segments.get(row["id"], [])
        parts = [{k: v for k, v in part.items() if k in fields} for part in parts]
        probe = found.get("probe", {})
        case = {"filename": row["filename"], "game": found.get("game-identification", {}).get("game") or row["game"],
                "segments": parts, "interval": INTERVAL, "recording": probe.get("recording") or {},
                "duration": float(probe.get("duration") or row["duration"] or 1),
                "transcript": found.get("transcript", {}).get("text", "")}
        if found.get("hud"):
            asked.append(("stored facts", "stored", case | {"hud": found["hud"]}))
        shown = [line for part in parts for line in [[t for s in part["onscreen_text"] for t in s.splitlines()]] * 6]
        samples = [{"time": i / 2, "text": list(lines)} for i, lines in enumerate(shown)]
        if samples:
            asked.append(("real text", "clip", case | {"samples": samples, "callouts": None}))
            for _ in range(3):
                changed = copy.deepcopy(samples)
                for sample in changed:
                    lines = [maker.misread(t) if maker.rng.random() < .1 else t for t in sample["text"]
                             if maker.rng.random() < .8]
                    maker.rng.shuffle(lines)
                    sample["text"] = lines
                maker.signal(changed, case["game"])
                maker.notice(changed, case["game"])
                asked.append(("changed text", "clip", case | {"samples": changed, "callouts": None}))
    print(f"  {len(library.clips)} clips, {len(segments)} with text and {sum('hud' in s for s in stored.values())} "
          "with stored facts")
    yield from settle(asked)


if __name__ == "__main__":
    for question in sys.stdin:
        print(json.dumps(ask(*json.loads(question))))
