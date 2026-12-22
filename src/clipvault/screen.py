"""Read the fixed screen regions that name a place, mode or activity.

Each game prints its context in known spots, so small targeted crops are both
faster and more precise than reading the whole frame. The results travel in a
separate "context" list and never reach the event rules.
"""
from __future__ import annotations

import re
from collections import Counter
from functools import lru_cache
from pathlib import Path

from clipvault import pixelfont


def _ink(image, rect, level=0, scale=2, smooth=3):
    """Dark text on white. A level keeps only bright lettering."""
    from PIL import ImageOps
    crop = image.crop(rect).convert("L")
    crop = crop.point(lambda p: 0 if p > level else 255) if level else ImageOps.invert(crop)
    return crop.resize((round(crop.width * scale), round(crop.height * scale)), smooth)


def _pixels(image, rect):
    import numpy as np
    return np.asarray(image.crop(rect), dtype=np.int16)


def _contrast(image, rect):
    """Lettering of any color on a flat panel, as dark text on white."""
    import numpy as np
    from PIL import Image
    a = _pixels(image, rect)
    gap = np.abs(a - np.median(a, axis=(0, 1))).max(axis=2)
    panel = Image.fromarray((255 - np.clip(gap * 1.6, 0, 255)).astype(np.uint8))
    return panel.resize((panel.width * 2, panel.height * 2))


def _side_by_side(*panels):
    from PIL import Image
    gap = 60
    sheet = Image.new("L", (sum(p.width + gap for p in panels) + gap, max(p.height for p in panels) + 40), 255)
    x = gap
    for panel in panels:
        sheet.paste(panel, (x, 20))
        x += panel.width + gap
    return sheet


@lru_cache(maxsize=2)
def _marks(kind):
    """Shapes of the Overwatch HUD, drawn here instead of copied from it."""
    import numpy as np
    from PIL import Image, ImageDraw
    output = []
    for fill in ((None,) if kind == "check" else (None, 255)):
        if kind == "check":  # the mark on a captured Hybrid point
            mark = Image.new("L", (128, 128))
            ImageDraw.Draw(mark).line([(40, 66), (56, 82), (90, 46)], fill=255, width=13)
        else:  # an open or a filled round counter
            mark = Image.new("L", (160, 160))
            ImageDraw.Draw(mark).ellipse((14, 14, 146, 146), outline=255, width=11, fill=fill)
        a = np.asarray(mark.resize((mark.width // 4, mark.height // 4)), dtype=np.float32)
        output.append((a - a.mean()) / np.linalg.norm(a - a.mean()))
    return np.stack(output)


def _likeness(panel, marks, floor):
    """Best normalized correlation of any mark at any position in the panel."""
    import numpy as np
    from numpy.lib.stride_tricks import sliding_window_view
    patches = sliding_window_view(panel.astype(np.float32), marks.shape[1:])
    patches = patches - patches.mean(axis=(2, 3), keepdims=True)
    norm = np.sqrt((patches ** 2).sum(axis=(2, 3)))
    score = np.einsum("yxhw,dhw->yx" if len(marks) == 1 else "yxhw,dhw->dyx", patches, marks, optimize=True)
    return max(0., float(np.where(norm > floor, score / np.maximum(norm, 1), 0).max()))


def _has_check(image):
    return _likeness(_pixels(image, (696, 92, 740, 136)).min(axis=2), _marks("check"), 400)


def _counters(image, center):
    return _likeness(_pixels(image, (center - 24, 59, center + 24, 107)).max(axis=2), _marks("counter"), 150)


def _upright(image, rect, level=0, scale=2, slant=.2):
    """Straighten italic titles, which Tesseract otherwise misreads."""
    from PIL import Image, ImageOps
    crop = image.crop(rect).convert("L")
    crop = crop.transform(crop.size, Image.Transform.AFFINE, (1, -slant, slant * crop.height / 2, 0, 1, 0),
                          Image.Resampling.BICUBIC)
    crop = crop.point(lambda p: 0 if p > level else 255) if level else ImageOps.invert(crop)
    return crop.resize((crop.width * scale, crop.height * scale))


def _tag(name, lines):
    return [f"{name}: {line.strip()}" for line in lines if re.search(r"\w", line)]


def _overwatch(image, read):
    import numpy as np
    lines = read(_ink(image, (822, 28, 1100, 68)), 7)
    share = read(_side_by_side(_contrast(image, (838, 64, 905, 104)), _contrast(image, (1024, 64, 1092, 104))), 7)
    signals = {"point_taken": _has_check(image)}
    if any(re.fullmatch(r"\W*\d{1,3} ?%\W+\d{1,3} ?%\W*", line) for line in share):
        # Control needs two rounds and Flashpoint three, so the row of round
        # counters tells the two apart.
        third = max(_counters(image, 704), _counters(image, 1215))
        second = max(_counters(image, 748), _counters(image, 1171))
        signals["shares"] = 3 if third > .7 else 2 if second > .7 else 1
    bar = _pixels(image, (420, 20, 1380, 70))
    if bar.std(axis=(0, 1)).max() < 4 and np.median(bar) < 60:  # the scoreboard names mode and map
        lines += _tag("header", read(_ink(image, (1400, 22, 1782, 66), 120), 7))
    lines += _tag("title", read(_upright(image, (1560, 44, 1890, 82)), 7))
    lines += _tag("mode", read(_ink(image, (1640, 82, 1880, 112)), 7))
    return lines, signals


def _rivals(image, read):
    lines = read(_ink(image, (22, 32, 640, 95), 190), 6)
    lines += _tag("result", read(_ink(image, (1560, 18, 1900, 92)), 6))
    lines += _tag("button", read(_ink(image, (1440, 770, 1900, 925)), 6))
    return lines, {}


def _fortnite(image, read):
    lines = _tag("pill", read(_ink(image, (640, 0, 1290, 62), 150), 6))
    lines += _tag("ready", read(_ink(image, (700, 62, 1230, 215)), 6))
    lines += _tag("round", read(_side_by_side(_ink(image, (1590, 8, 1800, 42), 200),
                                              _ink(image, (1590, 345, 1900, 395), 200)), 11))
    place = read(_ink(image, (1100, 225, 1625, 285), 200), 6)
    if any(re.search(r"[A-Z]{4}", line) for line in place):
        place = read(_upright(image, (1440, 224, 1628, 252)), 7) + place  # its slanted heading
    return lines + _tag("place", place), {}


def _minecraft(image, read):
    import numpy as np
    signals = {}
    # Bedrock draws coordinates at the left; the Java minimap centers them below itself.
    spot = (pixelfont.position(pixelfont.read(image, (168, 205, 440, 255), 3.75))
            or pixelfont.position(pixelfont.read(image, (1640, 284, 1912, 326), 1.5)))
    if spot:
        signals["position"] = spot
    day = pixelfont.read(image, (250, 252, 440, 300), 3.75)
    if re.fullmatch(r"\d{1,6}", day):
        signals["day"] = day
    lines = _tag("hud", read(_ink(image, (0, 100, 560, 290), 175), 6))
    toast = _pixels(image, (1660, 9, 1880, 15))
    if toast.std() < 6 and 24 < np.median(toast) < 44:  # the flat panel of an advancement
        # Tesseract swaps letters of the bitmap font, so two sizes must agree.
        first, second = (read(_ink(image, (1620, 10, 1912, 70), 0, scale, smooth), 6) for scale, smooth in ((1.33, 2), (2, 3)))
        lines += _tag("toast", first if first == second else [])
    return lines, signals


def _racing(image, read):
    import numpy as np
    lines = read(_ink(image, (40, 40, 700, 250), 200), 6)
    lines += _tag("panel", read(_ink(image, (800, 905, 1130, 1020), 185), 6))
    if _pixels(image, (1000, 8, 1400, 60)).max() < 24:  # letterboxed event introduction
        lines += _tag("event", read(_ink(image, (60, 192, 760, 272), 225, 1), 7))
        lines += _tag("car", read(_ink(image, (40, 48, 1000, 78), 150), 7))
    # The player's own leaderboard row is yellow and its rank is its position.
    column = _pixels(image, (1830, 48, 1878, 528))
    r, g, b = column.transpose(2, 0, 1)
    yellow = ((r > 200) & (g > 180) & (b < 110)).reshape(12, 40, 48).mean(axis=(1, 2))
    rows = np.flatnonzero(yellow > .09)
    return lines, {"rank": int(rows[0]) + 1} if len(rows) == 1 and yellow[rows[0]] < .5 else {}


def _marathon(image, read):
    # Only the area name is green, which separates it from any background.
    import numpy as np
    from PIL import Image
    r, g, b = _pixels(image, (820, 84, 1100, 118)).transpose(2, 0, 1)
    green = np.clip((np.minimum(r, g) - b - 30) * 4, 0, 255)
    panel = Image.fromarray((255 - green).astype(np.uint8))
    return _tag("place", read(panel.resize((panel.width * 3, panel.height * 3)), 7)), {}


def _among(image, read):
    return _tag("place", read(_ink(image, (700, 962, 1220, 1020), 225), 7)), {}


@lru_cache(maxsize=1)
def _digits():
    import numpy as np
    with np.load(Path(__file__).with_name("score_digits.npz")) as data:
        return data["digits"]


def _score(image, center):
    """Read one of the two round totals beside the Valorant timer."""
    import numpy as np
    from numpy.lib.stride_tricks import sliding_window_view
    panel = np.asarray(image.crop((center - 24, 30, center + 24, 66)).convert("L"), dtype=np.float32)
    patches = sliding_window_view(panel[5:34], (24, 16))
    patches = patches - patches.mean(axis=(2, 3), keepdims=True)
    norm = np.sqrt((patches ** 2).sum(axis=(2, 3))) + 90
    score = np.einsum("yxhw,dhw->dyx", patches, _digits(), optimize=True) / norm
    rows = score.max(axis=1)
    best, which, found = rows.max(axis=0), rows.argmax(axis=0), []
    while (x := int(best.argmax())) >= 0 and best[x] >= .7:
        found.append((x, int(which[x])))
        best[max(0, x-6):x+7] = 0
    found.sort()
    # Portraits and scores of other layouts never sit exactly on the center.
    if len(found) not in (1, 2) or abs(sum(x for x, _ in found) / len(found) - 17) > 3:
        return None
    if len(found) == 2 and (not found[0][1] or not 8 <= found[1][0] - found[0][0] <= 16):
        return None
    return int("".join(str(d) for _, d in found))


def _valorant(image, read):
    own, other = _score(image, 822), _score(image, 1097)
    signals = {"score": (own, other)} if own is not None and other is not None else {}
    if own or other:
        return [], signals
    # The practice range names itself and keeps an unused 0 to 0 total.
    return _tag("panel", read(_ink(image, (20, 300, 262, 338), 170), 7)), signals


def _gamble(image, read):
    return _tag("counter", read(_ink(image, (1770, 30, 1908, 62), 190, 3), 7)), {}


READERS = {"overwatch": _overwatch, "overwatch 2": _overwatch, "marvel rivals": _rivals,
           "fortnite": _fortnite, "minecraft": _minecraft, "marathon": _marathon,
           "among us": _among, "valorant": _valorant, "gamble with your friends": _gamble}


def observe(image, game, read):
    """Return extra signals for one 1920 by 1080 frame."""
    game = game.casefold()
    reader = READERS.get(game) or (_racing if game.startswith("forza") else None)
    if not reader:
        return {}
    lines, signals = reader(image, read)
    lines = [line.strip() for line in lines if re.search(r"\w", line)]
    return {**signals, **({"context": lines} if lines else {})}


def _key(value):
    return " ".join(re.sub(r"[^a-z0-9]+", " ", value.casefold().replace("'", "")).split())


def _tagged(sample, name):
    prefix = name + ": "
    return [line[len(prefix):] for line in sample.get("context", ()) if line.startswith(prefix)]


def _steady(values, least=3):
    """The one value that was read often and far more than any other."""
    ranked = Counter(values).most_common(2)
    if not ranked or ranked[0][1] < least or (len(ranked) == 2 and ranked[0][1] < 3 * ranked[1][1]):
        return ""
    return ranked[0][0]


def _title_case(text):
    words = [w if len(w) <= 3 and not re.search(r"[AEIOU]", w) else w.capitalize() for w in text.upper().split()]
    return " ".join(words)


def _spelling(name, counts, known=()):
    """The known or more frequent name that differs only by a misread letter."""
    def near(other):
        if len(name) == len(other):
            return sum(a != b for a, b in zip(name, other)) == 1
        return name in other and len(other) - len(name) <= 2
    better = [other for other in {*known, *counts} if near(other)
              and (other in known or (counts[other], other) > (counts[name], name))]
    return name if name in known or not better else max(better, key=lambda other: (other in known, counts[other], other))


def _read_overwatch(samples, corpus):
    payload, letters, push, shares, maps, modes, checks = Counter(), Counter(), 0, Counter(), Counter(), Counter(), []
    titles = {_key(name): name for name in corpus["maps"]["overwatch"]}
    for sample in samples:
        text = " ".join(line for line in sample.get("context", ()) if ": " not in line).casefold()
        if task := re.search(r"(escort|stop) ?the ?payload", text):
            payload[f"{task[1].capitalize()} the payload"] += 1
            checks.append(sample.get("point_taken", 0) > .5)
        if point := re.search(r"(attack|defend) ?objective ?([a-e])\b", text):
            letters[f"{point[1].capitalize()} objective {point[2].upper()}"] += 1
        # Push shows both robot distances around the clock.
        push += bool(re.search(r"\d:\d\d\W+\d{1,3}\.?\d\d ?m\b", text))
        shares[sample.get("shares", 0)] += 1
        for line in _tagged(sample, "title"):
            words = _key(line).split()
            for cut in range(3):
                if name := titles.get(" ".join(words[cut:])):
                    maps[name] += 1
                    break
        for line in _tagged(sample, "header"):
            # The mode beside the name makes one exact reading enough.
            if both := re.search(r"\b(escort|hybrid|control|push|flashpoint|clash)\b\W+(.+)", line.casefold()):
                if name := titles.get(_key(both[2])):
                    maps[name] += 2
                    modes[both[1]] += 2
        for line in _tagged(sample, "mode"):
            if mode := re.match(r"\W*(escort|hybrid|control|push|flashpoint|clash)\b", line.casefold()):
                modes[mode[1]] += 1
    mode = _steady(modes, 2)
    if not mode and len(checks) >= 5:
        taken = sum(checks) / len(checks)
        mode = "hybrid" if taken >= .5 else "escort" if taken <= .1 else ""
    if not mode and push >= 3:
        mode = "push"
    if not mode and shares[2] >= 5 and shares[2] >= 3 * shares[3]:
        mode = "control"
    return dict(map=_steady(maps, 2), source="HUD", modes=[mode] if mode else [],
                # A kill cam shows the task of the other team, so one side wins.
                objectives=[tasks.most_common(1)[0][0] for tasks in (letters, payload)
                            if tasks and tasks.most_common(1)[0][1] >= 3])


def _read_rivals(samples, corpus):
    live, ended, end_modes, buttons, waiting = Counter(), Counter(), Counter(), Counter(), 0
    arenas = {_key(name): name for name in corpus["maps"]["marvel rivals"]}
    for sample in samples:
        lines = [_key(line) for line in sample.get("context", ()) if ": " not in line]
        for arena, row in corpus["rivals_objectives"].items():
            if any(f" {phrase} " in f" {line} " for phrase in row["phrases"] for line in lines):
                live[arena] += 1
        result = [_key(line) for line in _tagged(sample, "result")]
        found = [name for line in result for k, name in arenas.items() if line.endswith(" " + k)]
        if len(found) == 1:
            ended[found[0]] += 1
            end_modes.update(line for line in result if line in {"convergence", "domination", "convoy"})
        words = " ".join(_key(line) for line in _tagged(sample, "button"))
        if menu := re.search(r"\b(quick match|competitive)\b", words):
            buttons[menu[1]] += 1
        waiting += "cancel match" in words
    now, last = _steady(live), _steady(ended, 2)
    if now and last and now != last:
        return dict(candidates=sorted({now, last}))
    name = now or last
    mode = corpus["rivals_objectives"][now]["mode"] if now else _steady(end_modes, 2) if last else ""
    activities = []
    if not name and waiting >= 3:
        activities, mode = ["Matchmaking"], _steady(buttons) or ""
    return dict(map=name, source="objective" if now else "HUD", modes=[mode] if mode else [], activities=activities)


def _read_fortnite(samples, corpus):
    codes, names, pairs, rounds, royale, areas = Counter(), Counter(), Counter(), Counter(), 0, []
    labels, landmarks = [], set()
    catalog = {_key(name): name for name in corpus["places"]["fortnite"]}
    for sample in samples:
        for line in _tagged(sample, "pill"):
            code = re.search(r"(?<!\d)\d{4}-\d{4}-\d{4}(?!\d)", line)
            if code:
                codes[code[0]] += 1
                label = re.search(r"((?:[A-Z0-9]{3,} ?){1,5})$", line[:code.start()].strip())
                if label:
                    pairs[code[0], label[1].strip()] += 1
            elif tail := re.search(r"([A-Z]{4,})\S*-(\d{4})\b", line):
                # A spectating banner covers the middle of the code.
                match = [c for c, word in corpus["island_words"].items()
                         if tail[1].startswith(word) and c.endswith(tail[2])]
                if len(match) == 1:
                    codes[match[0]] += 1
        ready = _tagged(sample, "ready")
        end = next((i for i, line in enumerate(ready) if re.fullmatch(r"\W*NOT READY\W*", line)), None)
        if end:
            title = []
            for line in reversed(ready[:end]):
                line = re.sub(r"^\W+|\W+$", "", line)
                if len(line) < 5 or line.upper().count(line[0]) == len(line) or re.search(r"\d{4}-\d{4}", line) \
                        or sum(c.isupper() or c.isdigit() or c == " " for c in line) < .85 * len(line):
                    break
                title.insert(0, line)
            if title:
                names[" ".join(title).split(" - ")[0].upper()] += 1
        words = " ".join(sample.get("context", ())).casefold()
        royale += bool(re.search(r"battle bus launch|last stop in", words))
        for line in _tagged(sample, "round"):
            if number := re.search(r"\bround 0*(\d{1,4}) ?/ ?[\d,]+", line, re.I):
                rounds[int(number[1])] += 1
        place = _tagged(sample, "place")
        heading = any(re.search(r"\b(?:LANDMARK|ENTERED)\b", line) for line in place)
        for line in place:
            name = catalog.get(_key(line)) or catalog.get(_key(re.sub(r"^\W*\w{0,2}\W+", "", line)))
            label = re.search(r"((?:[A-Z][A-Z']+ ?){1,4})$", line)
            if name:
                areas.append((name, sample["time"]))
            elif label and len(title := label[1].strip()) >= 6 and title not in {"LANDMARK", "ENTERED"}:
                labels.append((_title_case(title), sample["time"]))
                if heading:
                    landmarks.add(_title_case(title))
    # One reading below its heading identifies the label for the whole clip.
    counts = Counter(name for name, _ in labels)
    areas += [(_spelling(name, counts, catalog.values()), t) for name, t in labels if name in landmarks]
    output = dict(codes=codes, areas=sorted(areas, key=lambda row: row[1]), modes=["battle royale"] if royale >= 2 else [])
    code = _steady(codes)
    label = _steady([name for (c, name), n in pairs.items() for _ in range(n) if c == code]) if code else ""
    if title := _steady(names) or label:
        output.update(map=_title_case(title), source="HUD")
    # Rounds follow each other, so a number apart from the rest is a misread digit.
    kept = {number for number, n in rounds.items() if n >= 3}
    seen = [max(kept, key=rounds.get)] if kept else []
    while seen and seen[0] - 1 in kept:
        seen.insert(0, seen[0] - 1)
    while seen and seen[-1] + 1 in kept:
        seen.append(seen[-1] + 1)
    if seen:
        output["progress"] = f"Round {seen[0]}" + (f" to {seen[-1]}" if len(seen) > 1 else "")
    return output


def _read_minecraft(samples, corpus):
    days, biomes, toasts, track = Counter(), [], Counter(), []
    catalog = {_key(name): name for name in corpus["places"]["minecraft"]}
    for sample in samples:
        if sample.get("day"):
            days[sample["day"]] += 1
        if sample.get("position"):
            track.append((sample["time"], tuple(map(int, sample["position"].split(", ")))))
        for line in _tagged(sample, "hud"):
            # The small capitals of some HUD fonts blur the fixed prefix, never
            # a name that still matches the biome catalog exactly.
            if biome := re.search(r"^\W*b\w{3,4}\s*:\s*(?:\S+ ?\S*:\s*)?([a-z_ ]+)$", line, re.I):
                if name := catalog.get(_key(biome[1].replace("_", " "))):
                    biomes.append((name, sample["time"]))
        toast = _tagged(sample, "toast")
        for title, name in zip(toast, toast[1:]):
            if _key(title) == "advancement made" and re.fullmatch(r"[A-Za-z][A-Za-z' ,!?-]{3,40}", name.strip()):
                toasts[name.strip()] += 1
    # One misread digit moves the player far away for a single frame.
    steady = [p for i, p in enumerate(track) if any(
        abs(p[0] - q[0]) <= 2 and max(abs(a - b) for a, b in zip(p[1], q[1])) <= 40
        for q in track[max(0, i-2):i] + track[i+1:i+3])]
    deaths = []
    for sample in samples:
        if not any(re.fullmatch(r"you died!?", line.strip(), re.I) for line in sample["text"]):
            continue
        t = sample["time"]
        if deaths and t - deaths[-1][0] <= 15:
            deaths[-1] = t, deaths[-1][1]
            continue
        before = [p for p in steady if t - 6 <= p[0] <= t]
        if before:
            deaths.append((t, before[-1][1]))
    show = lambda spot: ", ".join(map(str, spot))
    return dict(days=sorted((day for day, n in days.items() if n >= max(3, sum(days.values()) / 20)), key=int), areas=biomes,
                positions=list(dict.fromkeys(show(p[1]) for p in (steady[:1] + steady[-1:]))),
                death_places=list(dict.fromkeys(show(spot) for _, spot in deaths)),
                advancements=[name for name, n in toasts.items() if n >= 3])


ZONES = {"drift zone": "Drift Zone", "speed zone": "Speed Zone", "speed trap": "Speed Trap", "danger sign": "Danger Sign",
         "trailblazer": "Trailblazer"}


def _read_racing(samples, corpus):
    seen, ranks, events, cars, race = Counter(), [], Counter(), Counter(), 0
    showcases = {_key(name): name for name in corpus["showcase_races"]}
    for sample in samples:
        lines = sample.get("context", ())
        plain = " ".join(line for line in lines if ": " not in line)
        racing = bool(re.search(r"%\s*Prog", plain)) and bool(re.search(r"Time\W+\d\d:\d\d", plain))
        race += racing
        if sample.get("rank") and re.search(r"Time\W+\d\d:\d\d", plain):
            ranks.append(sample["rank"])
        panel = _key(" ".join(_tagged(sample, "panel")))
        for phrase, name in ZONES.items():
            # A score with its unit proves that the zone is being driven.
            seen[name] += bool(re.search(rf"\b{phrase}\b", panel) and re.search(r"\d (?:pts|mph|ft|km h|m)\b", panel))
        seen["Skill Song"] += "double skill score" in _key(plain)
        for line in _tagged(sample, "event"):
            if name := showcases.get(_key(line)):
                events[name] += 1
        for line in _tagged(sample, "car"):
            if car := re.search(r"\b(?:19[2-9]\d|20[0-4]\d) [A-Z][\w#.&'-]*(?: [\w#.&'-]+){1,8}$", line.strip()):
                cars[car[0]] += 1
    output = dict(activities=(["Racing"] if race >= 4 else []) + [name for name, n in seen.items() if n >= 3],
                  race_name=_steady(events, 2), car=_steady(cars, 2))
    if race >= 4 and len(ranks) >= 5 and len(set(ranks[-5:])) == 1:
        n = ranks[-1]
        output["race_position"] = f"{n}{ {1: 'st', 2: 'nd', 3: 'rd'}.get(n, 'th')}"
    return output


def _read_marathon(samples, corpus):
    counts, rows = Counter(), []
    for sample in samples:
        for line in _tagged(sample, "place"):
            if name := re.fullmatch(r"\W*([A-Z]{4,}(?: [A-Z]{3,}){0,2})\W*", line):
                counts[name[1]] += 1
                rows.append((name[1], sample["time"]))
    return dict(areas=[(_title_case(_spelling(name, counts)), t) for name, t in rows if counts[name] >= 4])


def _read_among(samples, corpus):
    rooms = {_key(name): name for name in corpus["places"]["among us"]}
    rows = [(rooms[_key(line)], sample["time"]) for sample in samples for line in _tagged(sample, "place")
            if _key(line) in rooms]
    only = Counter(name for name, _ in rows if name in corpus["skeld_rooms"])
    return dict(areas=rows, map="The Skeld" if sum(only.values()) >= 3 else "", source="room names")


def _read_valorant(samples, corpus):
    totals = Counter(tuple(sample["score"]) for sample in samples if sample.get("score"))
    kept, order = {s for s, n in totals.items() if n >= 4}, []
    for sample in samples:
        score = tuple(sample.get("score") or ())
        if score in kept and score not in order:
            order.append(score)
    range_panel = sum(_key(line) == "shooting range" for sample in samples for line in _tagged(sample, "panel"))
    order = [score for score in order if score != (0, 0)]  # the start of a match, or of the next one
    return dict(scores=[f"{a}–{b}" for a, b in order], map="The Range" if range_panel >= 3 else "", source="HUD")


def _read_gamble(samples, corpus):
    days = [m[1] for sample in samples for line in _tagged(sample, "counter")
            if (m := re.fullmatch(r"\W*DAY (\d{1,3})\W*", line))]
    day = _steady(days, 5)
    return dict(progress=f"Day {day}" if day else "")


INTERPRETERS = {"overwatch": _read_overwatch, "marvel rivals": _read_rivals, "fortnite": _read_fortnite,
                "minecraft": _read_minecraft, "marathon": _read_marathon, "among us": _read_among,
                "valorant": _read_valorant, "gamble with your friends": _read_gamble}


def interpret(game, samples, corpus):
    """Turn repeated observations into facts. Anything uncertain stays absent."""
    reader = INTERPRETERS.get(game) or (_read_racing if game.startswith("forza") else None)
    return reader(samples, corpus) if reader else {}
