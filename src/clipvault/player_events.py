"""First-person signals only. Never count the other team's feed changes."""
from __future__ import annotations

import re
from collections import Counter
from difflib import SequenceMatcher
from functools import lru_cache

AWARDS = {"ace", "clutch"}
AGENTS = ("Astra", "Breach", "Brimstone", "Chamber", "Clove", "Cypher", "Deadlock", "Fade", "Gekko",
          "Harbor", "Iso", "Jett", "KAY/O", "Killjoy", "Miks", "Neon", "Omen", "Phoenix", "Raze", "Reyna",
          "Sage", "Skye", "Sova", "Tejo", "Veto", "Viper", "Vyse", "Waylay", "Yoru")
MOBS = ("Blaze", "Bogged", "Breeze", "Cave Spider", "Creaking", "Creeper", "Drowned", "Elder Guardian",
        "Ender Dragon", "Enderman", "Endermite", "Evoker", "Ghast", "Guardian", "Hoglin", "Husk", "Iron Golem",
        "Magma Cube", "Phantom", "Piglin", "Piglin Brute", "Pillager", "Ravager", "Shulker", "Silverfish",
        "Skeleton", "Slime", "Spider", "Stray", "Vex", "Vindicator", "Warden", "Witch", "Wither",
        "Wither Skeleton", "Wolf", "Zoglin", "Zombie", "Zombie Villager", "Zombified Piglin")
FALLS = ("fell from a high place", "hit the ground too hard", "fell out of the world", "tried to swim in lava",
         "burned to death", "went up in flames", "drowned", "starved to death", "suffocated in a wall",
         "froze to death", "withered away", "was pricked to death", "was struck by lightning",
         "discovered the floor was lava", "experienced kinetic energy", "was squashed by a falling anvil")


def alike(a, b):
    return SequenceMatcher(None, a, b).ratio()


def closest(text, names, minimum=.8):
    """Repair OCR noise only toward one clear entry of a closed vocabulary."""
    scores = sorted(((alike(text.casefold(), name.casefold()), name) for name in names), reverse=True)
    if scores and scores[0][0] >= minimum and (len(scores) == 1 or scores[0][0] - scores[1][0] >= .08):
        return scores[0][1]
    return ""


def ink(image, minimum, size=None, *, red=False):
    """White lettering, and optionally a red name beside it, as black on white."""
    import numpy as np
    from PIL import Image
    a = np.asarray(image, dtype=np.int16)
    mask = a.min(axis=2) > minimum
    if red:
        r, g, b = a.transpose(2, 0, 1)
        mask |= (r > 150) & (r-g > 90) & (r-b > 70)
    result = Image.fromarray(np.where(mask, 0, 255).astype("uint8"))
    return result.resize(size, Image.Resampling.LANCZOS) if size else result


def _upright(image):
    """Undo the italic slant that Tesseract misreads in display lettering."""
    from PIL import Image
    return image.transform(image.size, Image.Transform.AFFINE, (1, -.2, .1*image.height, 0, 1, 0),
                           Image.Resampling.BICUBIC, fillcolor=255)


def _lettered(image, minimum, low=.006, high=.5):
    """Whether a crop can hold white lettering. It saves an OCR process."""
    import numpy as np
    return low < (np.asarray(image).min(axis=2) > minimum).mean() < high


def _padded(image):
    from PIL import ImageOps
    return ImageOps.expand(image, 24, 255)


@lru_cache(maxsize=1)
def _rings():
    import numpy as np
    y, x = np.ogrid[-85:85, -85:85]
    d = np.sqrt(x*x + y*y)
    return [np.flatnonzero((d >= r) & (d < r + 4)) for r in range(43, 80, 2)]


def _feed_colors(row):
    r, g, b = row.transpose(2, 0, 1)
    red = (r-g > 55) & (r-b > 45) & (r > 139) & (abs(g-b) < 50)
    teal = (g-r > 39) & (b-r > 28) & (g > 128) & (abs(g-b) < 52)
    gold = (r > 183) & (g > 160) & (r-b > 45) & (g-b > 42) & (abs(r-g) < 38)
    return red, teal, gold


def _run(flags, gap=6):
    """Length of the longest nearly unbroken run of set columns."""
    import numpy as np
    x = np.flatnonzero(flags)
    if not len(x):
        return 0
    runs = np.split(x, np.flatnonzero(np.diff(x) > gap) + 1)
    return max((int(r[-1]-r[0]+1) for r in runs if len(r) > .6*(r[-1]-r[0]+1)), default=0)


PITCH = 39  # From one row of the kill feed to the next, in a 1080p picture.
ROWS = (33, 30, 28, 36)  # Height of a row. Other screen shapes squeeze or stretch it.

SETTLED = .998


def _windows(mask, height):
    """How many pixels are set in each column of every window of this height."""
    import numpy as np
    total = np.zeros((mask.shape[0]+1, mask.shape[1]), dtype=np.int32)
    np.cumsum(mask, axis=0, out=total[1:])
    return total[height:] - total[:-height]


def _apart(found, height):
    """The best of overlapping finds, from the top. Each is (score, top, ...)."""
    kept = []
    for item in sorted(found, key=lambda item: item[0], reverse=True):
        if all(abs(item[1]-other[1]) >= .75*PITCH*height/33 for other in kept):
            kept.append(item)
    return sorted(kept, key=lambda item: item[1])


def _shares(flags):
    """A function giving the share of set columns between two columns, for each row."""
    import numpy as np
    total = np.zeros((flags.shape[0], flags.shape[1]+1), dtype=np.int32)
    np.cumsum(flags, axis=1, out=total[:, 1:])
    rows = np.arange(len(flags))
    return lambda a, b: (total[rows, b] - total[rows, a]) / np.maximum(b-a, 1)


def _settled(red, teal, size):
    """The lines where a row can start, from its colors in every window.

    Each color peaks there. Scenery in the same color can hide one peak, not
    both. Trying the outline a few lines away as well would let yellow scenery
    pass for one.
    """
    import numpy as np
    enough, peak = [], []
    for total in (red.sum(axis=1), teal.sum(axis=1)):
        around = np.lib.stride_tricks.sliding_window_view(np.pad(total, 5), 11).max(axis=1)
        enough.append(total >= 400*size)
        peak.append(total >= SETTLED*around)
    return np.flatnonzero(enough[0] & enough[1] & (peak[0] | peak[1]))


def _local_rows(panel, colors, height):
    """The player's own rows in the kill feed, wherever they are in the panel."""
    import numpy as np
    size = height / 33
    red, teal, gold = (_windows(mask, height) for mask in colors)
    tops = _settled(red, teal, size)
    tops = tops[(tops >= 4) & (tops+height+4 < len(panel))]
    if not len(tops):
        return {}
    red, teal, gold = red[tops], teal[tops], gold[tops]
    side = np.where(np.maximum(red, teal) < 9*size, 0, np.where(teal > red, 1, -1))[:, :604]
    low = panel[:, :, :2].min(axis=2)
    level = low - panel[:, :, 2]
    warm = (low > 120) & (abs(panel[:, :, 0] - panel[:, :, 1]) < 48)
    ours = {sign: _shares(side == sign) for sign in (1, -1)}
    found = {}
    for field, sign in (("kills", 1), ("deaths", -1)):
        total = sign * side.cumsum(axis=1)  # weigh 100 columns before the seam and all after it
        seams = (2*total[:, 100:] - total[:, :-100]).argmax(axis=1) + 100
        end = np.full(len(seams), 604)
        fits = ((seams > 150) & (seams < 560) & (ours[sign](np.maximum(seams-80, 0), seams-4) >= .6)
                & (ours[-sign](np.minimum(seams+12, 604), np.minimum(seams+60, 604)) >= .6)
                & (ours[sign](np.minimum(seams+12, 604), end) <= .3))
        rows = []
        for k in np.flatnonzero(fits):
            y, seam = int(tops[k]), int(seams[k])
            # Both edges have to be yellower than the scenery just outside them.
            edges = [(warm[a:b] & (level[a:b] > np.maximum(level[out]+12, 4))).any(axis=0)
                     for a, b, out in ((y-1, y+3, y-4), (y+height-3, y+height+2, y+height+4))]
            part = slice(0, seam) if sign > 0 else slice(seam, 606)
            outline, trim = _run((edges[0] & edges[1])[part]), int(gold[k][part].max())
            sure = outline >= 36 or (outline >= 10 and trim >= 22*size)
            if sure or trim >= 24*size:
                rows.append(((sure, outline, int(red[k].sum()+teal[k].sum())), y, seam, int(sure)))
        found[field] = _apart(rows, height)
    return found


def valorant(image):
    """Local rows of the kill feed as [place, seam, sure], and the kill medal.

    The game draws a yellow outline around the local player's side of a row. The
    seam between the two colors depends on the victim's name, so it tells rows
    apart. A small outlined portrait before a row is only an assist. The place
    counts rows from the top, with a fraction when the feed sits between them.
    """
    import numpy as np
    panel = np.asarray(image.crop((1300, 80, 1910, 400)), dtype=np.int16)
    colors, rows = _feed_colors(panel), {}
    for height in ROWS:
        seen = _local_rows(panel, colors, height)
        if any(row[3] for field in seen.values() for row in field):
            rows = seen
            break
        rows = rows if any(rows.values()) else seen
    found = {field: [[round((y-16)/PITCH, 2), seam, sure] for _, y, seam, sure in rows.get(field, ())]
             for field in ("kills", "deaths")}
    patch = np.asarray(image.crop((875, 774, 1045, 944))).min(axis=2).ravel() > 188
    medal = bool(found["kills"] and any(patch[ring].mean() >= .16 for ring in _rings()))
    return {**found, "medal": medal}


def _lettering(page):
    """Keep only text-height groups, not the portrait, weapon or medal icons."""
    import numpy as np
    from PIL import Image
    a = np.asarray(page) < 128
    used = np.flatnonzero(a.any(axis=0))
    kept = np.full(a.shape, 255, dtype="uint8")
    for group in np.split(used, np.flatnonzero(np.diff(used) > 30) + 1) if len(used) else []:
        part = a[:, group[0]:group[-1]+1]
        tall = np.flatnonzero(part.any(axis=1))
        if 28 <= tall[-1]-tall[0]+1 <= 74:
            kept[:, group[0]:group[-1]+1][part] = 0
    return Image.fromarray(kept)


def _named_rows(colors, height):
    """Every kill feed row as (score, top, side, left edge, seam)."""
    import numpy as np
    size, found = height/33, []
    reds, teals, golds = (_windows(mask, height) for mask in colors)
    for y in map(int, _settled(reds, teals, size)):
        red, teal, gold = reds[y], teals[y], golds[y]
        columns = np.flatnonzero(red + teal > 12*size)
        if len(columns) < 120:
            continue
        enemy = (red > teal)[columns]
        first = enemy[:60].mean() > .5
        same = np.cumsum(enemy == first) - np.cumsum(enemy != first)
        start, cut = int(columns[0]), int(columns[int(same.argmax())])
        if cut - start < 90 or (enemy[columns > cut] == first).mean() > .3:
            continue
        trim = np.flatnonzero(gold[:380] >= 2)
        side = "enemy" if first else "you" if gold[:380].max() >= 24*size else "teammate"
        if side == "you" and len(trim):
            start = min(start, int(trim[0]))
        found.append((int(red.sum()+teal.sum()+gold.sum()), y, side, start, cut))
    return _apart(found, height)


def valorant_feed(image, read):
    """Killer side and name for each feed row. A gold trim marks the local player."""
    import numpy as np
    from PIL import Image
    colors = _feed_colors(np.asarray(image.crop((1300, 80, 1910, 330)), dtype=np.int16))
    height, found = next(((height, rows) for height in ROWS if (rows := _named_rows(colors, height))), (33, []))
    rows = []
    for _, y, side, start, cut in found[:5]:
        half = image.crop((1300+start, 81+y, 1300+cut, 79+y+height))
        half = half.resize((half.width*4, half.height*4), Image.Resampling.LANCZOS)
        rows.append([side, " ".join(re.findall(r"\w+", " ".join(read(_padded(_lettering(ink(half, 200))), 7))))])
    return rows


def valorant_owner(image, read):
    """The name strip under an Ace or Clutch banner."""
    import numpy as np
    from PIL import Image, ImageFilter
    strip = image.crop((790, 298, 1130, 327)).convert("L")
    strip = strip.resize((strip.width*3, strip.height*3), Image.Resampling.LANCZOS)
    a = np.asarray(strip, dtype=np.float32)
    # The strip is translucent. Subtract the local background, not a fixed level.
    background = np.asarray(strip.filter(ImageFilter.GaussianBlur(14)), dtype=np.float32)
    names = []
    for level in (12, 25):
        page = Image.fromarray((255 - np.clip((a-background-level)*8, 0, 255)).astype("uint8"))
        names.append(" ".join(re.findall(r"\w+", " ".join(read(_padded(page), 7)))))
    return names


def valorant_spectated(image, read):
    """Name of the teammate being watched, only with the switch prompt below it."""
    corner = image.crop((112, 812, 420, 885))
    lines = [s for s in read(ink(corner, 170, (924, 219)), 6) if s.strip()]
    for name, prompt in zip(lines, lines[1:]):
        if any(alike(word, "switchplayer") >= .75 for word in
               re.findall(r"[a-z]{8,}", re.sub(r"\W", "", prompt.casefold()))):
            return " ".join(re.findall(r"\w+", name))
    return ""


def valorant_killer(image, read):
    """The combat report names the agent. Repair it only to a known agent."""
    for line in read(image.crop((1505, 245, 1905, 415)), 11):
        if match := re.search(r"killed by ([\w/]{3,10})", line, re.I):
            return closest(match[1], AGENTS, .75)
    return ""


def named(name, text):
    """Whether an OCR line holds a name, allowing about one bad letter in five."""
    name, text = (re.sub(r"[\W_]", "", s.casefold()) for s in (name, text))
    if len(name) < 3 or len(text) < 3:
        return False
    if len(text) < len(name):
        return len(text) >= .8 * len(name) and alike(name, text) >= .8
    return max(alike(name, text[i:i+len(name)]) for i in range(len(text)-len(name)+1)) >= .8


def owner(samples, start, end):
    """Attribute an award banner from the name it prints and the kill feed.

    The name must match the killer of a visible feed row, or the teammate being
    watched. Conflicting sides, or a local death just before, prove nothing.
    """
    sides = set()
    for sample in samples:
        if not start - 1 <= sample["time"] <= end + 2:
            continue
        award = sample.get("award") or {}
        for name in {n for s in samples if start <= s["time"] <= end + .5
                     for n in (s.get("award") or {}).get("names", [])}:
            tokens = [name, *(t for t in name.split() if len(t) >= 5)]
            for side, text in award.get("rows", []):
                if any(named(t, text) for t in tokens):
                    sides.add(side)
            if any(named(t, award.get("watching", "")) for t in tokens):
                sides.add("teammate")
    if len(sides) != 1:
        return ""
    side = sides.pop()
    if side == "you" and any(row[2] for s in samples if start - 6 <= s["time"] <= start + .5
                             for row in _rows(s.get("deaths") or [])):
        return ""
    return side


def _rows(value):
    """Rows as [index, seam, sure]. Artifacts before hud-7 only kept a count."""
    return [[i, 0, 1] for i in range(value)] if isinstance(value, int) else value


def feed_rows(samples, field):
    """Follow each local row. It only moves up, and new rows land below it."""
    tracks = []
    for i, sample in enumerate(samples):
        used = []
        for index, seam, sure in sorted(_rows(sample.get(field) or [])):
            known = [k for k in tracks if k["at"] >= index-.3 and not any(k is u for u in used)
                     and abs(k["seam"]-seam) <= 6 and i-k["last"] <= (3 if seam else 2)]
            track = min(known, key=lambda k: k["at"], default=None)
            if track is None:
                track = dict(first=i, seen=0, faint=0)
                tracks.append(track)
            used.append(track)
            track.update(at=index, seam=seam, last=i, seen=track["seen"]+sure, faint=track["faint"]+(not sure))
    clear = [k for k in tracks if k["seen"]]
    for track in tracks:
        # A medal can come late, but once another row lands it belongs to that one.
        others = tracks if track["seen"] else clear
        end = min([track["first"]+5, *(k["first"] for k in others if k["first"] > track["first"])])
        track["medals"] = sum(bool(s.get("medal")) for s in samples[track["first"]:end])
        track["medal"] = track["medals"] > 0
    # An outline that never came out clearly needs a lasting row and a lasting
    # medal of its own, with no clear row that could have earned it.
    return [k for k in tracks if k["seen"] or (
        field == "kills" and k["faint"] >= 3 and k["medals"] >= 2
        and all(abs(k["first"]-other["first"]) > 4 for other in clear))]


def unproven(samples):
    """Onsets of lasting kill rows that need proof that they are the player's."""
    return [row["first"] for row in feed_rows(samples, "kills")
            if row["first"] and (not row["seen"] or row["seen"] >= 3 and not row["medal"])]


def _proven(row, field, near):
    """Whether a followed row is the player's own kill or death.

    A kill also needs the player's medal. Weapon skins redraw it, so a row that
    stays up without one counts unless a teammate is being watched.
    """
    if field == "deaths":
        return row["seen"] >= 2
    if row["seen"] and row["medal"]:
        return row["seen"] + row["faint"] >= 2
    return (row["seen"] >= 3 or not row["seen"]) and not any(s.get("watching") for s in near)


def transitions(samples):
    """Require persistence and an onset. A row already visible at cut-in isn't new."""
    events = []
    for field, label in (("deaths", "death"), ("kills", "kill")):
        for row in feed_rows(samples, field):
            first = row["first"]
            if first and _proven(row, field, samples[first:first+5]):
                events.append(dict(type=label, start=samples[first]["time"], title=label.capitalize(), scope="player",
                                   source="personal award" if label == "kill" else "local victim marker"))
    return sorted(events, key=lambda e: e["start"])


def flawless(samples):
    """FLAWLESS names no winner. Only the score beside it can, by one point."""
    times = [s["time"] for s in samples if any(re.fullmatch(r"\W*FLAWLESS\W*", line) for line in s["text"])]
    for start in [t for i, t in enumerate(times) if not i or t-times[i-1] > 10]:
        def score(begin, end):
            seen = Counter(tuple(s["score"]) for s in samples if s.get("score") and begin <= s["time"] <= end)
            ranked = seen.most_common(2)
            settled = ranked and ranked[0][1] >= 2 and (len(ranked) == 1 or ranked[0][1] > 3*ranked[1][1])
            return ranked[0][0] if settled else None
        # The score changes just before the word, so a clip that ends there still shows it.
        before, after = score(start-20, start-4), score(start, start+8) or score(start-1, start+8)
        if before and after and sorted(b-a for a, b in zip(before, after)) == [0, 1]:
            yield start, "victory" if after[0] > before[0] else "defeat"


def fortnite_medal(image):
    # The centered award has a white heading over a dark nameplate with
    # red caps. Use all four regions, then require persistence across frames.
    import numpy as np
    patch = np.asarray(image.crop((840, 778, 1080, 858)), dtype=np.int16)
    r, g, b = patch.transpose(2, 0, 1)
    red = (r > 124) & (r-g > 58) & (r-b > 41)
    # Bright scenery washes out the caps. The heading then has to be clearer.
    caps = min(red[30:, 8:44].mean(), red[30:, 196:232].mean())
    heading = (patch[:26, 20:220].min(axis=2) > 185).mean()
    return bool((caps > .26 and heading > .09 or caps > .2 and heading > .2)
                and (patch[35:, 48:184].mean(axis=2) < 105).mean() > .42)


def fortnite_health(image):
    """The solo health bar: "alive", "empty", or nothing when it isn't drawn."""
    import numpy as np
    a = np.asarray(image.crop((20, 950, 410, 1000)), dtype=np.int16)
    if a[24:36, 28:32].min() < 150:  # the upright of the white cross
        return ""
    r, g, b = a[18:42, 52:376].transpose(2, 0, 1)
    if ((g > 150) & (g-b > 70) & (g-r > 60))[:, :12].mean() > .8:
        return "alive"
    # An empty bar darkens and reddens the scenery. Compare the gap above it.
    red = (a[:, 52:376, 0] - a[:, 52:376, 1]).astype(float)
    step = red[18:21].mean(axis=0) - red[11:14].mean(axis=0) > 6
    dark = (r < 135) & (g < 75) & (r >= g)
    # Over bright red or orange ground the bar only darkens, above and below alike.
    bar = np.median(a[18:42, 52:376, 1], axis=0)
    edge = np.minimum(a[11:13, 52:376, 1].min(axis=0), a[47:50, 52:376, 1].min(axis=0)) - bar > 45
    if dark.mean() > .98 and edge.mean() > .95:
        return "empty"
    return "empty" if dark.mean() > .88 and step.mean() > .75 and red[18:42].mean() > 7 else ""


def fortnite_feed(image):
    """Feed lines that start with the local player, in green, and hold a red
    victim. Each is [line, left and right edge of the victim's name]."""
    import numpy as np
    a = np.asarray(image.crop((20, 560, 620, 800)), dtype=np.int16)
    r, g, b = a.transpose(2, 0, 1)
    green = (g > 135) & (g-r > 72) & (g-b > 16) & (b-r > 20)
    red = (r > 150) & (r-g > 80) & (r-b > 75) & (abs(g-b) < 45)
    y = np.flatnonzero(green[:, :110].sum(axis=1) > 3)
    found = []
    for part in np.split(y, np.flatnonzero(np.diff(y) > 3) + 1) if len(y) else []:
        top, end = int(part[0]), int(part[-1]) + 1
        x = np.flatnonzero(green[top:end].sum(axis=0) > 1)
        name = np.flatnonzero(red[top:end].sum(axis=0) > 1)
        if not 5 <= end-top <= 24 or not 4 <= x[0] <= 12 or len(x) < 40:
            continue
        after = [p for p in np.split(name, np.flatnonzero(np.diff(name) > 9) + 1)
                 if len(p) > 20 and p[0] > np.median(x) + 40] if len(name) else []
        if after:
            found.append([top, int(after[0][0]), int(after[0][-1])])
    return found


def _notice(image, read):
    """The line under the crosshair, a white verb and a colored name.

    KNOCKED DOWN with a yellow name comes first on some islands. Bright scenery
    defeats OCR of the whole line, so read only the verb, up to the column where
    white lettering turns into color.
    """
    import numpy as np
    from PIL import Image
    crop = image.crop((740, 656, 1300, 692))
    a = np.asarray(crop, dtype=np.int16)
    r, g, b = a.transpose(2, 0, 1)
    light = a.min(axis=2) > 200
    white = (light.sum(axis=0) > 4).astype(int)
    for verb, width, mask in (("eliminated", 150, (r > 150) & (r-g > 90) & (r-b > 70)),
                              ("knocked down", 200, (r > 170) & (g > 130) & (r-b > 90) & (g-b > 60))):
        step = np.concatenate([[0], ((mask.sum(axis=0) > 3)-white).cumsum()])
        turn = step[120:] - 2*step[60:-60] + step[:-120]
        cut = int(turn.argmax()) + 60
        # Lettering fills part of its line. Solid scenery fills all or none.
        if (turn.max() < 50 or cut < width-30 or not .12 < light[:, cut-120:cut].mean() < .55
                or not .12 < mask[:, cut:cut+60].mean() < .85):
            continue
        left = max(cut-width, 0)
        for level in (215, 235):
            page = ink(crop.crop((left, 0, cut, 36)), level, ((cut-left)*3, 108))
            text = re.sub(r"[^a-z]", "", " ".join(read(_upright(_padded(page)), 7)).casefold())
            word = verb.replace(" ", "")
            if max(alike(word, text[i:i+len(word)]) for i in range(max(1, len(text)-len(word)+1))) < .8:
                continue
            if verb == "knocked down":
                return "you knocked down"
            page = Image.fromarray(np.where(mask, 0, 255).astype("uint8")[:, cut-6:])
            page = page.resize((page.width*3, 108), Image.Resampling.LANCZOS)
            return " ".join(["you eliminated", *re.findall(r"\w{3,}", " ".join(read(_upright(_padded(page)), 7)))[:1]])
    return ""


def fortnite(image, read):
    """The player's own notices sit in fixed places, away from the kill feed."""
    from PIL import Image
    lines = []
    if fortnite_medal(image):
        lines.append("you eliminated")
    # Headings above the medal nameplate. The nameplate itself is another player.
    heading = image.crop((850, 725, 1170, 832))
    for line in read(_upright(ink(heading, 180, (960, 321))), 6) if _lettered(heading, 180) else ():
        text = " ".join(re.findall(r"[a-z]+", line.casefold()))
        for phrase in ("double elim", "triple elim", "quad elim", "enemy team wiped", "elimination"):
            if alike(text, phrase) >= .8:
                lines.append("you eliminated" if phrase == "elimination" else phrase)
    if notice := _notice(image, read):
        lines.append(notice)
    # The slanted royale banner. Require both of its words in the same frame.
    banner = image.crop((580, 80, 1340, 360)).rotate(-6, Image.Resampling.BICUBIC)
    page = read(_upright(ink(banner, 195, (608, 224))), 6) if _lettered(banner, 195, .02) else ()
    words = re.findall(r"[a-z]{4,9}", " ".join(page).casefold())
    # A bright sky eats into the second word, so a clear first word may carry it.
    victory = max((alike(w, "victory") for w in words), default=0)
    royale = max((alike(w, "royale") for w in words), default=0)
    if victory >= .6 and royale >= .6 or victory >= .85 and any(
            re.match(r"ro\w{3}", w) and alike(w, "royale") >= .5 for w in words):
        lines.append("victory royale")
    return lines


def fortnite_deaths(samples):
    """Times at which the bar is empty after the player was seen alive.

    Many islands respawn at once without naming the killer.
    """
    down, alive, falling = set(), None, False
    for i, sample in enumerate(samples):
        t, health = sample["time"], sample.get("health")
        if health == "alive":
            alive, falling = t, False
        elif health == "empty" and alive is not None and (falling or t-alive <= 1.5):
            around = [s.get("health") for s in samples[i-1:i+2]]
            if falling or around != ["alive", "empty", "alive"]:
                # The bar can be hidden for seconds before the player is back.
                down |= {t, t+.5} | {s["time"] for s in samples[:i] if falling and s["time"] >= max(down)}
                falling = True
    return down


def fortnite_kills(samples):
    """One event per victim. Notices last about three seconds and can overlap."""
    tracks, knocks = [], []
    for sample in samples:
        t = sample["time"]
        names = set()
        for line in sample["text"]:
            line = " ".join(re.sub(r"[^\w' -]", " ", line.casefold()).split())
            if line == "you knocked down":
                knocks.append(t)
            elif match := re.fullmatch(r"you (?:killed|eliminated)(?: (\S.*))?|"
                                       r"eliminated (?!(?:[b8e]y?|sy|bv)\b)([\w-]{2,24})", line):
                names.add(match[1] or match[2] or "")
        # A medal without a name belongs to the victim named beside it.
        for name in sorted(names - {""}) or sorted(names):
            near = [k for k in tracks if t-k["last"] <= 2]
            track = next((k for k in reversed(near) if not name or not k["names"]
                          or max(alike(name, n) for n in k["names"]) >= .5), None)
            if track is None:
                track = dict(first=t, names=[], times=set())
                tracks.append(track)
            track["names"] += [name] if name else []
            track["times"].add(t)
            track["last"] = t
    lines = _feed_lines(samples)
    starts, onsets, before = [], [k["first"] for k in lines], None
    for track in tracks:
        first = track["first"]
        if len(track["times"]) < 2 or first == samples[0]["time"]:
            continue
        # A misread name looks like another victim, but adds no line to the feed.
        if before and first-before["last"] <= 2 and any(
                s.get("feed") for s in samples if first <= s["time"] <= track["last"]) and sum(
                starts[-1]-1 <= t <= track["last"] for t in onsets) < 2:
            before["last"] = track["last"]
            continue
        before = track
        # The knockdown decided this fight. It counts only once it is confirmed.
        run = [t for t in knocks if 0 < first-t <= 6]
        while run and any(b-a > 1 for a, b in zip(run, run[1:])):
            run.pop(0)
        if run and first-run[-1] <= 3 and run[0] > samples[0]["time"]:
            first = run[0]
        # The feed line lands with the kill, also when the notice is unreadable.
        landed = [t for t in onsets if first-1.5 <= t < first and all(abs(t-k) > .5 for k in starts)]
        starts.append(landed[-1] if landed else first)
    # One swing can defeat two players, but the notice names one of them.
    # Its two lines land together, and stay up together.
    for first in sorted(set(onsets)):
        landed = [k["times"] for k in lines if first <= k["first"] <= first+.5]
        count = max(sum(t in times for times in landed) for t in set.union(*landed))
        close = [t for t in starts if first-1.5 <= t <= first+1.5]
        if close and not any(0 < t-first <= 6 for t in starts if t not in close):
            starts += [close[0]] * (count-len(close))
    return [dict(type="kill", start=t, title="Kill", scope="player", source="personal award") for t in sorted(starts)]


def _feed_lines(samples):
    """The player's own feed lines, with when each landed and was seen."""
    tracks = []
    for sample in samples:
        used = []
        for top, _, right in sample.get("feed") or []:
            track = next((k for k in tracks if abs(k["right"]-right) <= 6 and top <= k["top"]+4
                          and sample["time"]-k["last"] <= 3 and k not in used), None)
            if track is None:
                track = dict(first=sample["time"], right=right, times=set())
                tracks.append(track)
            used.append(track)
            track["times"].add(sample["time"])
            track.update(top=top, last=sample["time"])
    return [k for k in tracks if len(k["times"]) >= 2 and k["first"] > samples[0]["time"]]


def panel_name(image, box, read):
    """Read a killer's name at two levels. `cause` weighs every reading."""
    from PIL import Image
    crop = image.crop(box)
    crop = crop.resize((crop.width*4, crop.height*4), Image.Resampling.LANCZOS)
    names = [clean_name(" ".join(read(_padded(ink(crop, level)), 7))) for level in (150, 185)]
    return [name for name in names if name]


def fortnite_killer(image, read):
    import numpy as np
    from PIL import Image
    crop = image.crop((820, 395, 1100, 455))
    r, g, b = np.asarray(crop, dtype=np.int16).transpose(2, 0, 1)
    # Only the header's own red. The scenery moves behind it for seconds.
    red = (r > 150) & (r-g > 90) & (r-b > 70)
    if not 2000 < red.sum() < 8000:
        return None
    page = Image.fromarray(np.where(red, 0, 255).astype("uint8")).resize((840, 180), Image.Resampling.LANCZOS)
    if alike(re.sub(r"[^a-z]", "", " ".join(read(page, 7)).casefold()), "eliminatedby") < .66:
        return None
    return panel_name(image, (885, 468, 1300, 520), read)


def _credit_boxes(mask, gap):
    """Centered solid boxes of notice height. A gap ends a row at the scenery."""
    import numpy as np
    spans, y = [], 0
    for row in mask:
        x = np.flatnonzero(row)
        parts = np.split(x, np.flatnonzero(np.diff(x) > gap) + 1) if len(x) else []
        part = next((p for p in parts if p[0] < 260 < p[-1]), None)
        solid = part is not None and part[-1]-part[0] >= 70 and len(part) > .25*(part[-1]-part[0]+1)
        spans.append((int(part[0]), int(part[-1])) if solid else None)
    while y < len(spans):
        end = y
        while spans[y] and end+1 < len(spans) and spans[end+1] and max(
                abs(p-q) for p, q in zip(spans[end+1], spans[y])) <= 4:
            end += 1
        if spans[y] and 24 <= end-y+1 <= 38 and abs(sum(spans[y])/2 - 260) < 45:
            yield (*spans[y], y, end)
        y = end + 1


def overwatch(image, read):
    """Red notices below the crosshair are the player's own credits.

    A white one names the player's killer, seconds before the kill cam does.
    """
    import numpy as np
    a = np.asarray(image.crop((700, 740, 1220, 840)), dtype=np.int16)
    r, g, b = a.transpose(2, 0, 1)
    red = (r > 150) & (r-g > 75) & (r-b > 45) & (g < 150)
    # Orange ground is as red as the box, but holds far less blue than green.
    boxes = list(_credit_boxes(red & (b > g-25), 40))
    boxes += [box for box in _credit_boxes(red, 520) if all(box[2] > o[3] or box[3] < o[2] for o in boxes)]
    lines = []
    for left, right, y, end in sorted(boxes, key=lambda box: box[2]):
        box = image.crop((732+left, 742+y, 700+right, 739+end))
        text = " ".join(read(_padded(ink(box, 165, (box.width*4, box.height*4))), 7))
        words = re.findall(r"\w+", text)
        if words and alike(words[0].casefold(), "assist") >= .8:
            lines.append("you assisted " + " ".join(words[1:]))
        elif words and any(len(w) >= 3 for w in words):
            lines.append("you eliminated " + " ".join(words))
    light = (a.min(axis=2) > 205) & (a.max(axis=2)-a.min(axis=2) < 40)
    for left, right, y, end in _credit_boxes(light, 40):
        if right-left < 200:
            continue
        box = image.crop((735+left, 742+y, 698+right, 739+end)).convert("L")
        text = " ".join(read(_padded(box.resize((box.width*4, box.height*4))), 7))
        if alike(re.sub(r"[^a-z]", "", text.casefold())[:20], "youwereeliminatedby") >= .8:
            lines.append("you died")
    return lines


def credits(samples):
    """One event per name, since notices for different players overlap."""
    tracks, replay = [], -1
    for sample in samples:
        if "killed by" in sample["text"]:
            replay = sample["time"] + 2
        if sample["time"] <= replay:
            continue  # The kill cam shows the other player's notices.
        for line in sample["text"]:
            match = re.fullmatch(r"you (eliminated|assisted) (\S.*)", line)
            if not match:
                continue
            label, name = "kill" if match[1] == "eliminated" else "assist", match[2].casefold()
            track = next((k for k in tracks if k["label"] == label and sample["time"]-k["last"] <= 2
                          and alike(k["name"], name) >= .6), None)
            if track is None:
                track = dict(label=label, name=name, first=sample["time"], seen=0)
                tracks.append(track)
            track["seen"] += track.get("last") != sample["time"]
            track["last"] = sample["time"]
    # A notice already up in the first frame is from before the clip.
    kept = [k for k in tracks if k["seen"] >= 2 and k["first"] > samples[0]["time"]]
    return [dict(type=k["label"], start=k["first"], title=k["label"].capitalize(), scope="player",
                 source="personal award") for k in kept
            if k["label"] == "kill" or not any(o["label"] == "kill" and abs(o["first"]-k["first"]) <= 3
                                               and alike(o["name"], k["name"]) >= .6 for o in kept)]


def overwatch_killer(image, read):
    header = " ".join(read(image.crop((20, 30, 700, 95)).resize((1360, 130)), 7))
    text = " ".join(re.findall(r"\w+", header))
    if not re.match(r"\w?.?.?iminated by\b", text, re.I):
        return None
    # The label is orange and the name is white.
    return panel_name(image, (180, 30, 700, 80), read)


def _long_lines(mask):
    """Rows of a mask with a nearly unbroken run, as {y: (left, right)}."""
    import numpy as np
    lines = {}
    for y in np.flatnonzero(mask.sum(axis=1) >= 100):
        x = np.flatnonzero(mask[y])
        run = max(np.split(x, np.flatnonzero(np.diff(x) > 8) + 1), key=lambda part: part[-1]-part[0])
        if run[-1]-run[0] >= 120 and len(run) > .8*(run[-1]-run[0]+1):
            lines[int(y)] = int(run[0]), int(run[-1])
    return lines


def _frames(red):
    """Thin red frames, as (left, right, top, bottom), at any place and size.

    A line only has to be redder than the row inside it and the gap outside it.
    Compression washes thin colored lines out, and the scenery can be red as well.
    It also closes the gap between two frames, so strong red outside is fine.
    """
    import numpy as np
    near = np.pad(red, ((5, 5), (0, 0)), constant_values=255)
    upper = _long_lines((red > 35) & (red - near[10:] > 25) & ((red - near[2:-8] > 8) | (near[2:-8] > 95)))
    lower = _long_lines((red > 35) & (red - near[:-10] > 25) & ((red - near[8:-2] > 8) | (near[8:-2] > 95)))
    found, below = [], -1
    for top, (left, right) in upper.items():
        if top <= below:
            continue
        for bottom, (other, end) in lower.items():
            if not 16 <= bottom-top <= 38 or abs(other-left) > 8 or abs(end-right) > 8:
                continue
            sides = [(red[top:bottom, max(x-4, 0):x+5] > 35).any(axis=1).mean() for x in (left, right)]
            if min(sides) > .8 and (red[top+4:bottom-3, left+6:right-5] > 35).mean() < .3:
                found.append((left, right, top, bottom))
                below = bottom+1
                break
    return found


def counter_strike(image):
    """The player's own rows in the kill feed, as the left edge of each.

    A kill is a dark row in a red frame. The player's death is a row filled with
    dark red. Rows end at the right edge of the screen, so the left edge depends
    on the two names and tells rows apart.
    """
    import numpy as np
    a = np.asarray(image.crop((1100, 40, 1920, 340)), dtype=np.int16)
    r, g, b = a.transpose(2, 0, 1)
    kills = [left for left, right, top, bottom in _frames(r - np.maximum(g, b))
             if right > 700 and np.median(a[top+4:bottom-3, left+6:right-5].max(axis=2)) < 130]
    # The fill is even and dark, and stops at once above and below the row.
    fill = (r-g > 30) & (r-b > 30) & (r < 175) & (g < 90)
    deaths = []
    for height in (31, 28, 25, 34):
        rows = _windows(fill, height) / height
        rim = _windows(fill, 2) / 2
        found = []
        for y in range(3, len(rows)-4):
            x = np.flatnonzero(rows[y] > .55)
            parts = [p for p in np.split(x, np.flatnonzero(np.diff(x) > 45) + 1) if len(p) > 150 and p[-1] > 760]
            if not parts:
                continue
            left, right = int(parts[-1][0]), int(parts[-1][-1])
            if (max(rim[y-3, left:right].mean(), rim[min(y+height+1, len(rim)-1), left:right].mean()) < .25
                    and min(rim[y+1, left:right].mean(), rim[y+height-3, left:right].mean()) > .8):
                found.append((len(parts[-1]), y, left))
        if found:
            deaths = [left for _, _, left in _apart(found, 26)]
            break
    return {"feed": kills, "fallen": deaths}


def counter_strike_events(samples):
    """Kills and deaths by feed row. A watched teammate gets the same red frame.

    So after the player's death nothing counts until a new round begins.
    """
    deaths = _onsets(samples, "fallen", 3)
    fresh = [s["time"] for s in samples if any(
        re.fullmatch(r"\W*(?:buy phase|round start|warmup.*|match start.*)\W*", line, re.I) for line in s["text"])]

    def out(t):
        last = max((d for d in deaths if d < t), default=None)
        return last is not None and t-last < 60 and not any(last < f <= t for f in fresh)

    return sorted([dict(type="death", start=t, title="Death", scope="player", source="local victim marker")
                   for t in deaths if not out(t)]
                  + [dict(type="kill", start=t, title="Kill", scope="player", source="personal award")
                     for t in _onsets(samples, "feed", 2) if not out(t)], key=lambda e: e["start"])


def rivals_feed(image):
    """Knockouts by the local player, as the left edge of each such feed row.

    Only the player's own rows are white. A knockout has the dark blue ally name
    first and the red enemy name after it. The other order is the player's death.
    """
    import numpy as np
    a = np.asarray(image.crop((1400, 14, 1900, 244)), dtype=np.int16)
    r, b, low = a[:, :, 0], a[:, :, 2], a.min(axis=2)
    light = (low > 140) & (a.max(axis=2)-low < 55)
    # Averages of three lines. A row is light at both edges and stands out from
    # what is just above and below it, so it is found at any height.
    lit = _windows(light, 3) / 3
    share = lit.mean(axis=1)
    for height in (24, 22, 26, 28):
        found = []
        for y in range(6, len(lit)-height-4):
            if max(share[y-5], share[y+height+3]) > .25:
                continue
            x = np.flatnonzero((lit[y+1] > .6) & (lit[y+height-4] > .6))
            parts = [p for p in np.split(x, np.flatnonzero(np.diff(x) > 40) + 1) if len(p) > 170]
            if not parts:
                continue
            left, right = int(parts[-1][0]), int(parts[-1][-1])
            ink = low[y+4:y+height-4, left:right] < 125
            tint = (b-r)[y+4:y+height-4, left:right]
            ally, enemy = (np.nonzero(ink & part)[1] for part in (tint > 15, tint < -40))
            if min(len(ally), len(enemy)) > 60 and np.median(ally) + 60 < np.median(enemy):
                found.append((len(parts[-1]), y, left))
        if found:
            return [left for _, _, left in _apart(found, 30)]
    return []


def _onsets(samples, field, least):
    """When each feed row landed. Its left edge depends on the names in it."""
    tracks = []
    for sample in samples:
        used = []
        for left in sample.get(field) or []:
            track = next((k for k in tracks if abs(k["left"]-left) <= 5
                          and sample["time"]-k["last"] <= 2 and not any(k is u for u in used)), None)
            if track is None:
                track = dict(first=sample["time"], left=left, seen=0)
                tracks.append(track)
            used.append(track)
            track.update(last=sample["time"], seen=track["seen"]+1)
    return [k["first"] for k in tracks if k["seen"] >= least and k["first"] > samples[0]["time"]]


def rivals_kills(samples):
    return [dict(type="kill", start=t, title="Kill", scope="player", source="personal award")
            for t in _onsets(samples, "feed", 2)]


def rivals_result(image, read):
    """The match result from the large slanted banner over the middle of the game.

    Its lettering leans, rises to the right and turns pink and yellow at the
    bottom, so the shared crops read noise. One wrong letter is allowed in the
    longer word only. `corroborate` wants the vision model to agree.
    """
    from PIL import Image
    # Centered on the lettering, so that it turns around its own middle.
    banner = image.crop((400, 407, 1500, 727)).rotate(-1.3, Image.Resampling.BICUBIC).crop((40, 29, 1060, 283))
    if not _lettered(banner, 125, .08, .7):
        return ""
    page = _upright(_padded(ink(banner, 125, (398, 99))))
    word = re.sub(r"[^a-z]", "", " ".join(read(page, 8)).casefold())
    return "victory" if alike(word, "victory") >= .85 else "defeat" if word == "defeat" else ""


def rivals_killer(image, read):
    header = " ".join(read(image.crop((1360, 735, 1915, 790)), 7))
    if alike(re.sub(r"[^a-z]", "", header.casefold()), "defeatedby") < .85:
        return None
    return panel_name(image, (1392, 872, 1640, 905), read)


def clean_name(text):
    """A one-word name. With several words, icon noise cannot be ruled out."""
    words = [w.strip(".-") for w in re.findall(r"[\w.-]+", text or "")]
    words = [w for w in words if re.search(r"\w{3}", w) and not w.isdigit()]
    return words[0] if len(words) == 1 else ""


def minecraft_death(lines):
    """Cause on the death screen. The heading has to be there too."""
    lines = [" ".join(s.split()) for s in lines if s.strip()]
    at = next((i for i, s in enumerate(lines)
               if alike(re.sub(r"[^a-z ]", "", s.casefold()).strip(), "you died") >= .75), None)
    if at is None:
        return None
    for i, line in enumerate(lines[at+1:at+3], at+1):
        tail = " ".join(lines[i:i+2])
        if match := re.search(r"\b(?:slain|shot|killed|blown up|fireballed|impaled|stung|squashed) b[yu] (.+)", tail, re.I):
            words = re.findall(r"[A-Za-z]+", match[1])
            for n in (3, 2, 1):
                if len(words) >= n and (name := closest(" ".join(words[:n]), MOBS, .84)):
                    return name
        for phrase in FALLS:
            n = len(phrase.split())
            words = re.findall(r"[a-z]+", line.casefold())
            if any(alike(" ".join(words[k:k+n]), phrase) >= .85 for k in range(1, len(words))):
                return phrase
    return ""


def cause(samples, start, end):
    """A killer or cause that repeats across frames and outweighs other readings."""
    votes = Counter()
    for sample in samples:
        if sample.get("cause") and start <= sample["time"] <= end:
            votes.update(sample["cause"])
    if not votes:
        return ""
    # One name is often read in several spellings. Count those together.
    groups = []
    for name, _ in votes.most_common():
        group = next((g for g in groups if alike(g[0].casefold(), name.casefold()) >= .8), None)
        group.append(name) if group else groups.append([name])
    group = max(groups, key=lambda g: sum(votes[n] for n in g))
    seen = sum(bool(set(group) & set(s.get("cause") or ())) for s in samples if start <= s["time"] <= end)
    return group[0] if seen >= 2 and sum(votes[n] for n in group) * 2 > votes.total() else ""
