"""Local HUD observations. Never use player speech or generated captions as proof."""
from __future__ import annotations

import re
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from difflib import SequenceMatcher
from pathlib import Path

from clipvault import games, minimap, notices, ocr, places, player_events, screen, titles

VERSION = "hud-11"
MAPS = places.MAPS
# Only literal announcement lines, never arbitrary substring hits.
BANNERS = {
    "ace": r"(?:you scored an |flawless )?ace",
    "penta kill": r"penta ?kill",
    "team ace": r"team ace",
    "clutch": r"clutch(?: victory)?|you clutched",
    # A bare "eliminated" is usually "eliminated by" with its last word unread.
    "kill": rf"you (?:killed|eliminated|have slain(?: an enemy)?)(?: (?!(?:{'|'.join(sorted(notices.SPEECH))})\b)[\w-]{{2,24}})?|eliminated (?!(?:[b8e]y?|sy|bv)\b)[\w-]{{2,24}}",
    "double kill": r"double kill|doublekill|double elim(?:ination)?",
    "triple kill": r"triple kill|triplekill|triple elim(?:ination)?",
    "quad kill": r"quad(?:ra)? ?kill|quad elim(?:ination)?",
    "team wipe": r"enemy team wiped",
    "victory": r"victory(?: royale)?|(?:round |match )?won|you win|winner winner chicken dinner",
    "defeat": r"defeat|(?:round |match )?lost|you lose",
    "death": r"(?:you (?:died|have died|were (?:eliminated|killed|slain)|have been (?:slain|killed|eliminated|defeated))"
             r"|killed by|eliminated by)(?: [\w-]{2,24})?",
    "match point": r"match point",
    # The loading screen names the mode. A bare "quick match" is a lobby button.
    "quick match": r"quick match[ -]+(?:convergence|convoy|domination|conquest|clash|resource rumble)",
    "timed challenge": r"timed challenge|time trial",
    "first place": r"finished 1(?:st)?|1st place|first place",
    "finish": r"finished (?:[2-9]|[1-9]\d)(?:st|nd|rd|th)?|race complete",
    "personal best": r"personal best|new personal best|new best time",
    "drift": r"(?:great |awesome |ultimate )?drift(?: \d+)?",
    "near miss": r"(?:great |awesome |ultimate )?near miss(?: \d+)?",
    "goal": r"(?:you scored|goal)(?: \d+)?",
    "save": r"(?:epic )?save \d+",
    "assist": r"assist \d+|you assisted(?: [\w-]{2,24})?",
    "advancement": r"advancement made",
    "achievement": r"achievement unlocked",
    "level up": r"level up|levelled up",
    "objective captured": r"objective captured|point captured",
    "buy phase": r"buy phase|press b to buy|p?repare to (?:attack|defend)(?: [a-c])?",
    "spike planted": r"spike planted",
    "spike defused": r"spike defused",
    "bomb planted": r"(?:the )?bomb (?:has been )?planted",
    "bomb defused": r"(?:the )?bomb (?:has been )?defused",
    "match replay": r"match replay",
    "overtime": r"overtime",
    "round start": r"round start",
    "respawn": r"respawning|respawn in \d+",
    "knockdown": r"(?:knocked down|knockdown)(?: [\w-]{2,24})?",
}


def normalize(text):
    return " ".join(re.sub(r"[^\w' -]", " ", text.casefold()).split())


def classify(text):
    text = normalize(text)
    if re.search(r"\b(?:assist|assisted|assists|streak)\b", text) and not re.fullmatch(BANNERS["assist"], text):
        return None
    if re.match(r"^(?:(?:you were |you have been )?(?:eliminated|killed|slain)|defeated) by\b", text):
        return "death"
    return next((label for label, pattern in BANNERS.items() if re.fullmatch(pattern, text)), None)


ocr_path = ocr.path


def _load(frame):
    from PIL import Image
    with Image.open(frame) as image:
        return image.convert("RGB").resize((1920, 1080))


def _observe(frame, game, read=ocr.read, panel=False):
    image = _load(frame)
    def white(rect):
        return image.crop(rect).convert("L").point(lambda p: 0 if p > 193 else 255)
    context = screen.observe(image, game, read)
    if games.family(game) == "racing":
        lines = read(image.crop((650, 20, 1270, 230)))
        clock = " ".join(read(image.crop((0, 0, 535, 230))))
        if "time remaining" in clock.lower() and "target" in clock.lower():
            lines.append("timed challenge")
            match = re.search(r"target\s*:?\s*(\d{1,2}):([0-5]\d)\.(\d{3})", clock, re.I)
            if match:
                lines.append(f"target {int(match[1])}:{match[2]}" + (f".{match[3]}" if int(match[3]) else ""))
        result = read(image.crop((400, 270, 1520, 720)))
        lines.extend(result)
        if any("finished" in line.lower() for line in result):
            lines.extend(read(image.crop((570, 315, 1350, 390))))
        return lines, context, None
    lines = read(white((740, 73, 1180, 272)))
    lines.extend(read(white((695, 90, 1180, 218)), 7))
    if game == "valorant":
        lines.extend(read(white((770, 730, 1150, 780)), 7))
        location = white((65, 15, 290, 33)).resize((675, 54))
        lines.extend(read(white((736, 128, 1184, 190)).resize((896, 124)), 7))
        lines.extend(_valorant_banner(image, white, read))
        if panel:
            lines.extend(read(image.crop((0, 0, 1100, 225))))
        return lines, {**player_events.valorant(image), **context}, location
    signals = dict(context)
    killer = None
    if game == "fortnite":
        lines.extend(player_events.fortnite(image, read))
        lines.extend(read(white((1510, 5, 1915, 360)), 11))
        lines.extend(read(image.crop((445, 0, 1475, 80))))
        killer = player_events.fortnite_killer(image, read)
        signals.update(health=player_events.fortnite_health(image), feed=player_events.fortnite_feed(image))
    if game in ("overwatch", "overwatch 2"):
        lines.extend(player_events.overwatch(image, read))
        lines.extend(read(image.crop((370, 0, 1550, 230)), 11))
        killer = player_events.overwatch_killer(image, read)
    if game == "marvel rivals":
        lines.extend(read(image.crop((0, 0, 850, 230))))
        lines.extend(read(image.crop((20, 15, 560, 135)), 7))
        killer = player_events.rivals_killer(image, read)
        signals["feed"] = player_events.rivals_feed(image)
        if result := player_events.rivals_result(image, read):
            signals["banner"] = result
    if games.key(game).startswith("counter strike"):
        signals.update(player_events.counter_strike(image))
    if killer is not None:
        # Fixed player panels. The name is optional, the death is not.
        lines.append("killed by")
        signals["cause"] = killer
    if game == "minecraft":
        lines.extend(read(image.crop((0, 0, 980, 570)), 6))
        page = read(image.crop((460, 120, 1460, 440)).resize((2000, 640)), 6)
        if (reason := player_events.minecraft_death(page)) is not None:
            lines.append("you died")
            signals["cause"] = [reason] if reason else []
        lines.extend(read(image.crop((1540, 0, 1920, 130)).resize((1140, 390)), 6))
    # Include lower-center elimination notices, medals and off-center banners.
    lines.extend(read(image.crop((325, 190, 1595, 934)), 11))
    if game == "marvel rivals":
        lines.append(" ".join(read(image.crop((470, 410, 1450, 666)))))
    return lines, signals, None


def _valorant_banner(image, white, read):
    """The large round banner, and the match result over the middle of the game.

    Pixels rule out most frames, so OCR starts only for large lettering.
    """
    import numpy as np
    from PIL import ImageOps
    lines = []
    area = (845, 155, 1075, 238)
    ink = np.asarray(white(area)) == 0
    if .12 < ink.mean() < .6:
        # Taller than the shared crops, which cut its letters in half. Read its
        # main line alone, without the subtitle.
        lines.extend(read(white((800, 150, 1120, 260)).resize((640, 220)), 7))
        # Page mode 7 drops the three wide letters of WON. A short word leaves
        # both ends of the area empty.
        if .27 < ink.mean() < .42 and max(ink[:, :28].mean(), ink[:, -28:].mean()) < .12:
            page = ImageOps.expand(white(area).resize((460, 166)), 24, 255)
            word = re.sub(r"[^A-Z]", "", " ".join(read(page, 8)))
            lines.extend([word] if word in {"WON", "LOST"} else [])
    ink = np.asarray(image.crop((560, 440, 1360, 640))).min(axis=2) > 170
    if .15 < ink[40:160].mean() < .4 and max(ink[:25].mean(), ink[175:].mean()) < .05:
        page = player_events.ink(image.crop((560, 480, 1360, 600)), 170, (400, 60))
        word = re.sub(r"[^A-Z]", "", " ".join(read(ImageOps.expand(page, 24, 255), 7)))
        lines.extend([word] if word in {"VICTORY", "DEFEAT"} else [])
    return lines


def collect(frames, game, check_cancel=lambda: None):
    from PIL import Image
    samples, callouts, game = [], Counter(), game.casefold()
    val = game == "valorant"
    folder = Path(frames[0]).parent if frames else None
    with ocr.Reader(folder) as read, ThreadPoolExecutor(max_workers=ocr.FRAMES) as pool:
        for offset in range(0, len(frames), ocr.FRAMES):
            check_cancel()
            batch = frames[offset:offset+ocr.FRAMES]
            locations = Image.new("L", (675, 84 * len(batch)), 255) if val else None
            jobs = [pool.submit(read.run, _observe, frame, game, read, (offset+j) % 6 == 3)
                    for j, frame in enumerate(batch)]
            for j, job in enumerate(jobs):
                text, signals, loc = job.result()
                if val:
                    locations.paste(loc, (0, j * 84))
                samples.append({"time": (offset+j)*.5, **signals, "text": text})
            if val:
                for row, label in enumerate(ocr.read_rows(locations, 84, folder)):
                    term = normalize(label)
                    if term:
                        samples[offset + row]["callout"] = term
                        callouts[term] += 1
        if val:
            for index in range(min(6, len(samples) // 2), len(samples), 20):
                check_cancel()
                samples[index]["minimap"] = minimap.match(_load(frames[index]))
            check_cancel()
            _attribute(frames, samples, read, pool)
    return samples, callouts


def _attribute(frames, samples, read, pool):
    """Read names only around awards and deaths, where they settle ownership."""
    banners = {i for i, s in enumerate(samples)
               if any(_award(line) for line in s["text"])}
    near = {j for i in banners for j in range(i-2, i+4)}
    deaths = [int(e["start"]*2) for e in player_events.transitions(samples) if e["type"] == "death"]
    reports = {j for i in deaths for j in range(i+1, i+9)}
    # A kill without a medal needs proof that no teammate is being watched.
    watched = {j for i in player_events.unproven(samples) for j in (i+1, i+3)}

    def names(i):
        image = _load(frames[i])
        if i in near:
            samples[i]["award"] = {
                "names": player_events.valorant_owner(image, read) if i in banners else [],
                "rows": player_events.valorant_feed(image, read),
                "watching": player_events.valorant_spectated(image, read)}
        if i in watched:
            samples[i]["watching"] = (samples[i].get("award") or {}).get(
                "watching") or player_events.valorant_spectated(image, read)
        if i in reports and (agent := player_events.valorant_killer(image, read)):
            samples[i]["cause"] = [agent]

    list(pool.map(lambda i: read.run(names, i), sorted((near | reports | watched) & set(range(len(samples))))))


def scan(frames, game, check_cancel=lambda: None, *, segments=(), interval=3):
    samples, callouts = collect(frames, game, check_cancel)
    facts = analyze(samples, game, callouts, segments=segments, interval=interval)
    return dict(facts, raw=pack(samples))


def pack(samples):
    """Every distinct OCR line once, with the samples that showed it.

    This keeps rule changes replayable without the source drive. It holds chat
    and player names, so it stays in the HUD artifact and out of `describe`.
    """
    lines, seen = {}, []
    for sample in samples:
        text = [s for s in map(str.strip, sample["text"]) if re.search(r"\w{2}|\d", s)]
        seen.append([lines.setdefault(s, len(lines)) for s in dict.fromkeys(text)])
    signals = [{k: v for k, v in s.items() if v and k not in {"time", "text"}} for s in samples]
    return {"v": 1, "lines": list(lines), "at": seen,
            "signals": {str(i): s for i, s in enumerate(signals) if s}}


def unpack(raw, interval=.5):
    """Rebuild the samples for `analyze` from a stored HUD artifact."""
    return [{"time": i*interval, **raw["signals"].get(str(i), {}), "text": [raw["lines"][k] for k in at]}
            for i, at in enumerate(raw["at"])]


RACING = {"timed challenge", "first place", "finish", "personal best", "drift", "near miss"}
COMBAT = {"ace", "team ace", "clutch", "kill", "double kill", "triple kill",
          "quad kill", "penta kill", "team wipe", "knockdown", "bomb planted", "bomb defused"}
# Games whose rounds award these banners and print a bare WON or LOST.
ROUNDS = ("valorant", "counter strike", "rainbow six", "spectre divide", "xdefiant")
ROUND_AWARDS = {"ace", "team ace", "clutch", "buy phase"}
SHARED = {"victory", "defeat", "match replay", "overtime", "match point", "quick match",
          "round start", "achievement", "level up"}


def _award(raw):
    """Announcements are set in capitals. Lowercase hits are misread scenery."""
    label = classify(raw)
    return label if label in player_events.AWARDS and not re.search(r"[a-z]", raw) else ""


def _scope(game, family, label, line):
    """An announcement can apply to the match without identifying the player."""
    rounds = games.key(game).startswith(ROUNDS)
    if not rounds and not line.startswith("you "):
        if label in ROUND_AWARDS or line in {"won", "lost"}:
            return ""
    if label == "assist" and not line.startswith("you ") and family != "sports":
        # "55 ASSIST" is also a row in a combat report.
        return ""
    if family == "platform" and label not in SHARED and not line.startswith("you "):
        return ""
    if label in RACING:
        return "player" if family == "racing" else ""
    if family == "racing" and label not in SHARED:
        return ""
    if label in {"goal", "save"} and family != "sports":
        return ""
    if family in {"sandbox", "sports"} and label in COMBAT and not (family == "sandbox" and notices.victim(game, line)):
        return ""
    if label.startswith("spike ") and game != "valorant":
        return ""
    if label == "kill" and not (line.startswith("you ") or game in {"fortnite", "overwatch", "overwatch 2"}):
        return ""
    if (label in {"kill", "death", "save", "assist", "advancement", "achievement"}
            or line.startswith("you ") or (label == "goal" and line.startswith("goal "))
            # Fortnite prints these only over the player's own elimination medal.
            or (label in {"double kill", "triple kill", "quad kill"}
                and (game == "fortnite" or games.key(game).startswith(notices.MEDALS)))):
        return "player"
    return "match"


def _event(label, t, scope, source, extra=None):
    title = {"match victory": "Match victory", "match defeat": "Match defeat", "round victory": "Round won",
             "round defeat": "Round lost", "quick match": "Quick Match"}.get(
                 f"{(extra or {}).get('result', '')} {label}".strip(), label.capitalize())
    return dict(type=label, start=t, source=source, scope=scope, title=title, **(extra or {}))


# Credits that belong to a moment, not to a state of the match.
MOMENTS = {"kill", "death", "assist", "double kill", "triple kill", "quad kill"}
RESULTS = {"victory", "defeat"}


def _gaps(game, label, result=""):
    """Seconds without a reading that end a run, before and after it is proven.

    Scoreboards and menus cover a result, and one match has only one.
    """
    if label == "buy phase":
        return 10, 10  # A lost round can be over in less than 14 seconds.
    if label in {"timed challenge", "match replay", "quick match"}:
        return 14, 14
    if label == "death" and (game == "marvel rivals" or game.startswith("overwatch")):
        return 5, 5  # Covered by the scoreboard, or repeated by the kill cam.
    if label in RESULTS:
        if result:
            return (12, 60) if result == "match" else (5, 5)
        if game == "marvel rivals" or game.startswith("overwatch"):
            return 2, 60
    return 2, 2


def _confirmed(counts):
    names = [key for key, n in counts.items() if n >= 2]
    return names[0] if len(names) == 1 else ""


# The vision model can recognize unfamiliar local notices. Require a matching
# phrase in independent OCR, an allowed meaning and an appropriate perspective.
PERSONAL = {
    "kill": r"(?:you (?:.* )?(?:fragged|defeated|slew|slain|vanquished|dispatched|eliminated|killed)|elimination|opponent eliminated)(?: [\w-]+)?",
    "death": r"you (?:.* )?(?:fell|perished|defeated|slain|died|eliminated|killed)",
    "goal": r"(?:you scored|goal)(?: \d+)?",
    "ace": r"(?:you scored an )?ace",
    "clutch": r"clutch(?: victory)?|you clutched",
}


def _personal_awards(segment, texts, family, events, t):
    read = {normalize(line) for line in segment.onscreen_text}
    for marker in segment.notable:
        label, _, phrase = marker.partition("|")
        label, phrase = normalize(label), normalize(phrase)
        if not phrase or phrase not in read or label not in PERSONAL:
            continue
        # One wrong letter in a long notice is a misread, not a contradiction.
        if phrase not in texts and not (len(phrase) >= 8 and any(
                text.split()[0] == phrase.split()[0] and not re.search(r"\b(?:were|been|got|are|by|team)\b", text)
                and SequenceMatcher(None, text, phrase).ratio() >= .85 for text in texts if text)):
            continue
        if classify(phrase) not in {None, label}:
            continue
        if label == "kill" and re.search(r"\b(?:were|been|got|are)\b", phrase):
            continue
        if not re.fullmatch(PERSONAL[label], phrase) or re.search(r"\b(?:assist|assisted|by|team)\b", phrase):
            continue
        if label == "goal" and family != "sports":
            continue
        if label != "goal" and family in {"sports", "racing"}:
            continue
        if label in {"ace", "clutch"} and not phrase.startswith("you "):
            # A generic banner needs an independent local finishing action.
            recent = [e for e in events if e["type"] in {"death", "kill"} and 0 <= t-e["start"] <= 3]
            if not recent or recent[-1]["type"] != "kill":
                continue
        yield label


def analyze(samples, game, callouts=None, *, segments=(), interval=3):
    game = game.casefold()
    family = games.family(game)
    events, down = [], set()
    if game == "valorant":
        events = player_events.transitions(samples)
        events += [_event(label, t, "match", "HUD", {"result": "round"}) for t, label in player_events.flawless(samples)]
    elif game.startswith("overwatch"):
        events = player_events.credits(samples)
    elif game == "marvel rivals":
        events = player_events.rivals_kills(samples)
    elif game == "fortnite":
        events, down = player_events.fortnite_kills(samples), player_events.fortnite_deaths(samples)
    elif games.key(game).startswith("counter strike"):
        events = player_events.counter_strike_events(samples)
    if not game.startswith(notices.READ):
        events += notices.kills(samples, game, normalize)
    names, races, targets = Counter(), Counter(), Counter()
    if callouts is None:
        callouts = Counter(s.get("callout", "") for s in samples)
    context = places.read(game, samples, callouts)
    recent, observations, causes = {}, [], []
    spectating_until = -1
    for sample in samples:
        t = sample["time"]
        labels = {"death": "player"} if t in down else {}
        result = ""
        lines = sorted(set(normalize(s) for s in sample["text"]))
        capitals = {normalize(s) for s in sample["text"] if not re.search(r"[a-z]", s)}
        shouted = set(map(classify, capitals))
        if family == "racing":
            for raw in set(sample["text"]):
                if re.fullmatch(r"target \d{1,2}:[0-5]\d(?:\.\d{3})?", raw):
                    targets[raw[7:]] += 1
            if any(s.startswith("finished ") for s in lines):
                for line in lines:
                    if re.fullmatch(r"[a-z][a-z '-]{2,36} (?:cross country|circuit|sprint|scramble|trail)", line):
                        races[line.title()] += 1
        for line in lines:
            if game not in MAPS and family not in {"racing", "sports", "platform"}:
                match = re.fullmatch(r"map ([a-z][a-z0-9 '-]{2,30})", line)
                if match and match[1] not in {"name", "rotation", "select", "voting", "pool"}:
                    names[match[1].title()] += 1
            label = classify(line)
            if game == "valorant" and line == "enemy team eliminated":
                # The subtitle of WON, often readable when the word is not. The
                # losing subtitle could be this one with its first word unread.
                label = "victory"
            if game == "valorant" and label in RESULTS:
                # Rounds print WON or LOST. The other two words end the match.
                result = "match" if result == "match" or line in RESULTS or line.startswith("match ") else "round"
            if game == "fortnite" and label == "kill":
                continue  # Counted by victim in player_events.
            if game.startswith("overwatch"):
                if line == "team kill":
                    label = "team wipe"
                elif label in {"kill", "assist"} and line.startswith("you "):
                    continue  # Credited by name in player_events.
            if label in ROUND_AWARDS and label not in shouted and not line.startswith("you "):
                continue
            if scope := _scope(game, family, label, line) if label else "":
                labels[label] = scope
            elif label := notices.meaning(game, line, line in capitals):
                if family in {"racing", "sports"}:
                    continue
                labels[label] = "player" if label in MOMENTS else "match"
        reasons = sample.get("cause") or [name for raw in set(sample["text"]) if (name := _killer(raw))]
        causes.append({"time": t, "cause": reasons})
        index = int(t // interval)
        if index < len(segments):
            segment = segments[index]
            if game not in MAPS and family in {"general", "shooter", "arena"} and game != "fortnite":
                for place in set(map(normalize, segment.locations)):
                    if (place in lines and places.titled(game, place, segments)
                            and re.fullmatch(r"[a-z][a-z0-9 '-]{2,30}", place)
                            and not classify(place) and place != normalize(game)
                            and place not in {"unknown", "spawn", "map", "lobby", "menu", "mid"}):
                        names[place.title()] += 1
            for label in _personal_awards(segment, lines, family, events, t):
                # Round awards need the owner's name. See player_events.owner.
                if label not in ROUND_AWARDS or (label in labels and game != "valorant"):
                    labels[label] = "player"
        if any(re.match(r"^(spectating|spectator|watching player|kill cam|killcam)\b", line) for line in lines):
            spectating_until = t + 2
        if (banner := sample.get("banner")) in RESULTS and banner not in labels:
            # Not proof alone. `corroborate` makes it an event if the vision model read it too.
            observations.append([t, banner, "match"])
        if t <= spectating_until:
            # A death notice still belongs to the player during their own kill cam.
            labels = {k: v for k, v in labels.items() if v == "match" or k == "death"}
            events = [e for e in events if e["start"] != t or e["scope"] != "player"]
        for label, scope in labels.items():
            extra = {"result": result} if result and label in RESULTS else {}
            observations.append([t, label, scope, *([extra] if extra else [])])
            key = label, scope, *extra.values()
            last, first, seen = recent.get(key, (-100, t, False))
            if t-last > _gaps(game, label, *extra.values())[seen]:
                first, seen = t, False
            if not seen and t > first:
                # A notice already up in the first frame is from before the clip.
                if label not in MOMENTS or first > samples[0]["time"]:
                    events.append(_event(label, first, scope, "HUD", extra))
                seen = True
            recent[key] = t, first, seen
    # A kill counted by its victim replaces the plain reading of the same notice.
    by_name = [e["start"] for e in events if e["type"] == "kill" and e["source"] == "personal award"]
    events = [e for e in events if e["type"] != "kill" or e["source"] != "HUD"
              or all(abs(e["start"]-t) > 2 for t in by_name)]
    _attach(events, observations, samples, causes)
    if game not in MAPS and not context["map"] and (name := _confirmed(names)):
        context.update(map=name, map_source="HUD")
    return {"events": _resolve(events), **context,
            "race_name": _confirmed(races) or context["race_name"], "target": _confirmed(targets),
            "ocr": True, "observations": observations, "game": game}


def _killer(raw):
    """The rest of a one-line "Eliminated by name" notice, as printed."""
    match = re.search(r"^\W*(?:you were )?(?:eliminated|killed|defeated|slain) by[: ]+(\S.*)$", raw, re.I)
    return player_events.clean_name(match[1]) if match else ""


def _attach(events, observations, samples, causes):
    """Add who earned a named banner and what caused a death, when proven."""
    def extra(label, start, end):
        if label == "death":
            detail = player_events.cause(causes, start - .5, start + 6)
            return {"detail": detail} if detail else {}
        side = player_events.owner(samples, start, end)
        return {"owner": side} if side else {}

    for event in events:
        label, start = event["type"], event["start"]
        if label not in player_events.AWARDS | {"death"}:
            continue
        end = start
        for t, seen, *_ in observations:
            if seen == label and end <= t <= end + 2:
                end = t
        event.update(extra(label, start, end))
        if event.get("owner"):
            event["scope"] = "player" if event["owner"] == "you" else "match"
    for row in observations:
        if row[1] in player_events.AWARDS | {"death"}:
            row.append(extra(row[1], row[0], row[0] + 1))
            if row[-1].get("owner"):
                row[2] = "player" if row[-1]["owner"] == "you" else "match"


def _resolve(events):
    replay = any(e["type"] == "match replay" for e in events)
    result = []
    for e in sorted(events, key=lambda e: e["start"]):
        if e["scope"] == "match" and any(x["scope"] == "player" and x["type"] == e["type"]
                                          and abs(x["start"]-e["start"]) < 3 for x in events):
            continue
        if replay and e["scope"] == "player":
            continue
        if e["type"] in {"buy phase", "match replay", "quick match", "timed challenge", "match point"} and any(
                x["type"] == e["type"] and e["start"]-x["start"] < 25 for x in result):
            continue
        if e["type"] == "kill" and any(x["type"] == "kill" and x["source"] != e["source"]
                                       and abs(x["start"]-e["start"]) < 2 for x in result):
            continue
        result.append(e)
    return result


ROUND_RESULTS = {
    "won": ("victory", r"(?:enemy|round) team eliminat(?:ed|ion)"),
    "lost": ("defeat", r"team eliminated"),
}


def _round_results(segments):
    """Vision readings of the Valorant result banner that support themselves.

    One bare word can be a misread. Require the banner's own subtitle or the
    same outcome in the next group of frames, and never a contradictory reading.
    `corroborate` also wants a trace of the banner in the on-screen text.
    """
    readings = [{normalize(line) for text in part.onscreen_text for line in text.splitlines()}
                for part in segments]
    index = 0
    while index < len(readings):
        words = readings[index] & ROUND_RESULTS.keys()
        following = readings[index + 1] if index + 1 < len(readings) else set()
        if len(words) == 1:
            word = next(iter(words))
            label, subtitle = ROUND_RESULTS[word]
            if following & {word, label} or any(re.fullmatch(subtitle, line) for line in readings[index]):
                yield index, label
                # The banner stays up across groups. Report it once.
                while index + 1 < len(readings) and word in readings[index + 1]:
                    index += 1
        index += 1


# What the on-screen reader makes of each notice, at best garbled.
PRINTED = {
    "victory": ("won", "enemy team eliminated", "round team elimination"),
    "defeat": ("lost", "team eliminated"),
}


def _traced(hud, label, start, end):
    """Whether the on-screen reader saw something close to this notice.

    The vision model can write a likely phrase that is not on screen, and can
    write it twice. Of 36 clips, .7 kept every real trace. Unrelated text
    reached it in about 1 of 100 windows. A phrase printed whole inside a longer
    line, such as "MATCH REPLAY 01:22 / 14:30", also counts. One word does not.
    """
    raw = hud.get("raw") or {}
    lines = {k for at in raw.get("at", ())[max(0, int(start*2)):int(end*2)] for k in at}
    texts = [text for k in lines if len(text := normalize(raw["lines"][k])) >= 3]
    return any(SequenceMatcher(None, text, phrase).ratio() >= .7
               or " " in phrase and f" {phrase} " in f" {text} "
               for text in texts for phrase in PRINTED.get(label, (label,)))


def corroborate(hud, segments, seconds_per_segment):
    """A short flash counts only if both readers agree on the same announcement."""
    events = [dict(e) for e in hud["events"]]
    game = hud.get("game", "")
    seen, runs = [{classify(s) or notices.meaning(game, normalize(s), not re.search(r"[a-z]", s))
                   for s in segment.onscreen_text} for segment in segments], {}
    for t, label, scope, *extra in hud.get("observations", []):
        result = extra[0].get("result", "") if extra else ""
        run = runs.get((label, result))
        if not run or t-run[1] > _gaps(hud.get("game", ""), label, result)[1]:
            run = runs[label, result] = [t, t]
        run[1] = t
        index = int(t // seconds_per_segment)
        if index >= len(segments) or label not in seen[index] or label in MOMENTS and not run[0]:
            continue
        # One unbroken notice is one event, however long it stays up.
        if not any(e["type"] == label and run[0]-8 < e["start"] < t+8 for e in events):
            events.append(_event(label, t, scope, "HUD + vision", *extra))
    if hud.get("game") == "valorant":
        for index, label in _round_results(segments):
            start = index * seconds_per_segment
            # Direct HUD text wins, including when it shows the other result.
            if (not any(e["type"] in {"victory", "defeat"} and abs(e["start"]-start) < 12 for e in events)
                    and _traced(hud, label, start - 1, start + 2*seconds_per_segment + 1)):
                events.append(_event(label, start, "match", "vision", {"result": "round"}))
    for label in ("buy phase", "match replay", "quick match"):
        if label == "buy phase" and games.family(hud.get("game", "")) != "shooter":
            continue
        hits = [i for i, part in enumerate(segments)
                if any(classify(line) == label for line in part.onscreen_text)]
        if not hits:
            continue
        if not any(i + 1 in hits for i in hits) and not (
            label == "match replay" and hud.get("map") and
            normalize(hud["map"]) in {normalize(line) for line in segments[hits[0]].onscreen_text}
        ):
            continue
        start = hits[0] * seconds_per_segment
        if (not any(e["type"] == label for e in events)
                and _traced(hud, label, start - 1, start + 2*seconds_per_segment + 1)):
            events.append(_event(label, start, "match", "vision"))
    return dict(hud, events=_resolve(events))


def recorded(hud, recording):
    """Add the events that the recorder marked and that no reader found."""
    markers = ((recording or {}).get("media") or {}).get("markers")
    added = [_event(label, t, scope, "recorder", extra)
             for label, t, scope, extra in notices.marked(hud["events"], markers, normalize)]
    return dict(hud, events=sorted(hud["events"] + added, key=lambda e: e["start"])) if added else hud


def clip_title(game, name, when, events, facts):
    return titles.clip_title(game, name, when, events, facts)


# An event may say in different fields whether it closed a round or a match.
MARKS = {"match", "round", "you", "teammate", "enemy", "player"}
EVENT = {"type", "start", "end", "title", "source", "scope"}


def _public(event, game):
    """Copy an event without free text, which can be another player's name."""
    copy = {k: v for k, v in event.items() if k in EVENT or not isinstance(v, (str, list, dict, tuple))
            or isinstance(v, str) and v.casefold() in MARKS}
    if detail := places.killer(game, event.get("detail")):
        copy["detail"] = detail
    return copy


def _royale(hud, event):
    """The banner's own words, kept in the stored samples, beside a Fortnite win."""
    raw = hud.get("raw") or {}
    banner = {i for i, line in enumerate(raw.get("lines", ())) if normalize(line) == "victory royale"}
    return any(banner & set(lines) for i, lines in enumerate(raw.get("at", ())) if abs(i/2 - event["start"]) <= 3)


def _result_map(hud, event, name):
    """The map a result belongs to. A summary screen still shows the previous match."""
    if event.get("level") == "round":
        return name
    for span in hud.get("summary_maps", ()):
        if span["start"] - 3 <= event["start"] <= span["end"] + 3:
            return span["name"]
    places_seen = [s["start"] for s in hud.get("areas", ())]
    later = [e["start"] for e in hud["events"] if e["type"] == "buy phase" and e["start"] - event["start"] > 20]
    return "" if later and places_seen and min(places_seen) > event["start"] + 5 else name


def describe(metadata, game, recording, hud, duration):
    """Only structured facts are displayed. Keep the verbatim transcript separately."""
    recorded = recording.get("map", "")
    if game.casefold() in MAPS:
        recorded = places.TITLES[game.casefold()].get(places.key(recorded), "")
    name = recorded or hud.get("map", "")
    if games.family(game) in {"racing", "sports"} or name.casefold() in titles.PLACEHOLDERS:
        name = ""
    when = recording.get("recorded_at", "")
    events = []
    for source in hud["events"]:
        if source["source"] == "kill feed":
            continue
        event = _public(source, game)
        event.update(end=min(duration, event["start"] + 2), kind=event["type"])
        if event["type"] in titles.RESULTS:
            if level := titles.level(source):
                event["level"] = level
            if game.casefold() == "fortnite" and event["type"] == "victory" and _royale(hud, event):
                event.update(title="Victory Royale", level="match")
            if (played := _result_map(hud, event, name)) != name:
                event["map"] = played
                if played:  # Only the summary of a finished match names it.
                    event["level"] = "match"
        events.append(event)
    context = places.describe(game, name, hud)
    if hud.get("island_code"):
        context["island_code"] = hud["island_code"]
    for e in events:
        nearby = {s["name"] for s in context["areas"] if s["start"] <= e["start"] <= s["end"] + .5}
        if len(nearby) == 1:
            e["area"] = next(iter(nearby))
    # Callouts from another map were already removed from the described areas.
    title = clip_title(game, name, when, events, {**hud, "areas": context["areas"]})
    details = list(dict.fromkeys(e["title"] for e in events))
    labels = list(dict.fromkeys(e["type"] for e in events))
    extras = {k: hud[k] for k in ("race_name", "target") if hud.get(k)}
    locations = list(dict.fromkeys(span["name"] for span in context["areas"]))
    map_source = ("recorder" if recorded else hud.get("map_source", "")) if name else ""
    headline = title + (f" · {name}" if name and name.casefold() not in title.casefold() else "")
    headline += (" (inferred map)" if map_source in {"callouts", "minimap", "minimap + callouts", "objective"} else "")
    printed = [game, context["setting"], *context["modes"], *context.get("activities", []), hud.get("race_name"),
               context.get("car"), context.get("progress")]
    summary = " · ".join([headline] + [s for s in printed if s and s.casefold() not in headline.casefold()])
    timed = []
    for e in events:
        if e["type"] not in {"buy phase", "round start", "quick match"}:
            notes = ", ".join(filter(None, (e.get("detail"), e.get("area"), e.get("map"))))
            timed.append(f"{int(e['start'])//60}:{int(e['start'])%60:02d} {e['title']}" + (f" ({notes})" if notes else ""))
    if context.get("objectives") and context["objectives"][0] not in title:
        summary += " · " + context["objectives"][0]
    if context.get("island_code"):
        summary += " · Island " + context["island_code"]
    if timed:
        summary += "\n" + "  ·  ".join(timed[:10])
    if context.get("death_places"):
        summary += "\nDied at " + "; ".join(context["death_places"]) + "."
    if locations:
        summary += "\nLocations shown include " + ", ".join(locations[:8]) + "."
    metadata.update(game=game, summary=summary, tags=", ".join(labels),
                    notable=" | ".join(details), characters="", locations=" | ".join(filter(None, [name, context["setting"], *locations])),
                    onscreen_text=" | ".join(details),
                    highlights=dict(events=events, title=title, map_name=name, **extras, **context,
                                    media=recording.get("media", {}),
                                    game_source=hud.get("game_source", ""),
                                    map_source=map_source,
                                    recorded_at=when, date_source=recording.get("date_source", ""),
                                    audio_tracks=recording.get("tracks", []), hud_available=hud["ocr"]))
    return metadata
