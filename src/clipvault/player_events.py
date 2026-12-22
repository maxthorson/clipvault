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


def valorant(image):
    """Read local portrait trim, not team membership. Pair kills with a medal."""
    import numpy as np
    panel = np.asarray(image.crop((1300, 90, 1910, 290)), dtype=np.int16)
    kill_rows = death_rows = 0
    for i in range(5):
        y = 6 + 39*i
        row = panel[y:y+33]
        red, teal, gold = _feed_colors(row)
        if min(red.sum(), teal.sum()) < 400 or (row.min(axis=2) > 210).sum() < 180:
            continue
        if gold[:, 593:605].sum(axis=0).max() >= 24 and gold[:, 593:605].sum() >= 105:
            death_rows += 1
        elif red[:, 510:550].mean() > .3 and gold[:, :380].sum(axis=0).max() >= 24:
            kill_rows += 1
    # Suppress the medal of a different player while spectating.
    patch = np.asarray(image.crop((875, 774, 1045, 944))).min(axis=2).ravel() > 188
    medal = bool(kill_rows and any(patch[ring].mean() >= .16 for ring in _rings()))
    return {"kills": kill_rows, "deaths": death_rows, "medal": medal}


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


def valorant_feed(image, read):
    """Killer side and name for each feed row. A gold trim marks the local player."""
    import numpy as np
    from PIL import Image
    panel = np.asarray(image.crop((1300, 90, 1910, 290)), dtype=np.int16)
    rows = []
    for i in range(5):
        row = panel[6+39*i:39+39*i]
        red, teal, gold = (mask.sum(axis=0) for mask in _feed_colors(row))
        if min(red.sum(), teal.sum()) < 400:
            continue
        columns = np.flatnonzero(red + teal > 12)
        if len(columns) < 120:
            continue
        enemy = (red > teal)[columns]
        first = enemy[:60].mean() > .5
        same = np.cumsum(enemy == first) - np.cumsum(enemy != first)
        start, cut = int(columns[0]), int(columns[int(same.argmax())])
        if cut - start < 90 or (enemy[columns > cut] == first).mean() > .3:
            continue
        trim = np.flatnonzero(gold[:380] >= 2)
        side = "enemy" if first else "you" if gold[:380].max() >= 24 else "teammate"
        if side == "you" and len(trim):
            start = min(start, int(trim[0]))
        half = image.crop((1300+start, 97+39*i, 1300+cut, 128+39*i))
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
    if side == "you" and any(s.get("deaths") for s in samples if start - 6 <= s["time"] <= start + .5):
        return ""
    return side


def transitions(samples):
    """Require persistence and an onset. A row already visible at cut-in isn't new."""
    events = []
    for i in range(1, len(samples) - 1):
        sample = samples[i]
        for field, label in (("deaths", "death"), ("kills", "kill")):
            n = sample.get(field, 0)
            if not n or samples[i+1].get(field, 0) < n:
                continue
            if max(s.get(field, 0) for s in samples[max(i-2, 0):i]) >= n:
                continue
            if field == "kills" and not any(s.get("medal") for s in samples[i:i+3]):
                continue
            events.append(dict(type=label, start=sample["time"], title=label.capitalize(),
                               scope="player", source="personal award" if label == "kill" else "local victim marker"))
    return events


def fortnite_medal(image):
    # The centered award has a white heading over a dark nameplate with
    # red caps. Use all four regions, then require persistence across frames.
    import numpy as np
    patch = np.asarray(image.crop((840, 778, 1080, 858)), dtype=np.int16)
    r, g, b = patch.transpose(2, 0, 1)
    red = (r > 124) & (r-g > 58) & (r-b > 41)
    return bool(red[30:, 8:44].mean() > .26 and red[30:, 196:232].mean() > .26
                and (patch[:26, 20:220].min(axis=2) > 185).mean() > .09
                and (patch[35:, 48:184].mean(axis=2) < 105).mean() > .42)


def fortnite(image, read):
    """The player's own notices sit in fixed places, away from the kill feed."""
    from PIL import Image
    lines = []
    if fortnite_medal(image):
        lines.append("you eliminated")
    # Headings above the medal nameplate. The nameplate itself is another player.
    heading = _upright(ink(image.crop((850, 725, 1170, 832)), 180, (960, 321)))
    for line in read(heading, 6):
        text = " ".join(re.findall(r"[a-z]+", line.casefold()))
        for phrase in ("double elim", "triple elim", "quad elim", "enemy team wiped", "elimination"):
            if alike(text, phrase) >= .8:
                lines.append("you eliminated" if phrase == "elimination" else phrase)
    # "ELIMINATED name" under the crosshair, white then red.
    notice = image.crop((740, 648, 1300, 702))
    white = " ".join(read(ink(notice, 185, (1680, 162)), 7))
    word = re.sub(r"[^a-z]", "", white.casefold())
    if 8 <= len(word) <= 13 and alike(word, "eliminated") >= .74:
        import numpy as np
        a = np.asarray(notice, dtype=np.int16)
        r, g, b = a.transpose(2, 0, 1)
        red = np.flatnonzero(((r > 150) & (r-g > 90) & (r-b > 70)).sum(axis=0) > 3)
        letters = np.flatnonzero((a.min(axis=2) > 185).sum(axis=0) > 6)
        if len(red) > 25 and len(letters) and np.median(red) > np.median(letters) + 40:
            lines.append("you eliminated")
    # The slanted royale banner. Require both of its words in the same frame.
    banner = image.crop((580, 80, 1340, 360)).rotate(-6, Image.Resampling.BICUBIC)
    words = re.findall(r"[a-z]{4,9}", " ".join(read(_upright(ink(banner, 195, (608, 224))), 6)).casefold())
    if any(alike(w, "victory") >= .6 for w in words) and any(alike(w, "royale") >= .6 for w in words):
        lines.append("victory royale")
    return lines


def panel_name(image, box, read):
    """Read a killer's name at two levels. `cause` weighs every reading."""
    from PIL import Image
    crop = image.crop(box)
    crop = crop.resize((crop.width*4, crop.height*4), Image.Resampling.LANCZOS)
    names = [clean_name(" ".join(read(_padded(ink(crop, level)), 7))) for level in (150, 185)]
    return [name for name in names if name]


def fortnite_killer(image, read):
    header = " ".join(read(image.crop((820, 395, 1100, 455)).resize((840, 180)), 7))
    if alike(re.sub(r"[^a-z]", "", header.casefold()), "eliminatedby") < .8:
        return None
    return panel_name(image, (885, 468, 1300, 520), read)


def overwatch(image, read):
    """Red notices below the crosshair are the player's own credits."""
    import numpy as np
    a = np.asarray(image.crop((700, 740, 1220, 840)), dtype=np.int16)
    r, g, b = a.transpose(2, 0, 1)
    spans = []
    for row in (r > 150) & (r-g > 75) & (r-b > 45) & (g < 150):
        x = np.flatnonzero(row)
        solid = len(x) and x[-1]-x[0] >= 70 and row[x[0]:x[-1]+1].mean() > .25
        spans.append((int(x[0]), int(x[-1])) if solid else None)
    lines, y = [], 0
    while y < len(spans):
        if spans[y] is None:
            y += 1
            continue
        end = y
        while end+1 < len(spans) and spans[end+1] and max(
                abs(p-q) for p, q in zip(spans[end+1], spans[y])) <= 4:
            end += 1
        left, right = spans[y]
        # One crisp centered box, not red scenery.
        if 24 <= end-y+1 <= 38 and abs((left+right)/2 - 260) < 45:
            box = image.crop((732+left, 742+y, 700+right, 739+end))
            text = " ".join(read(_padded(ink(box, 165, (box.width*4, box.height*4))), 7))
            words = re.findall(r"\w+", text)
            if words and alike(words[0].casefold(), "assist") >= .8:
                lines.append("you assisted " + " ".join(words[1:]))
            elif words and any(len(w) >= 3 for w in words):
                lines.append("you eliminated " + " ".join(words))
        y = end + 1
    return lines


def credits(samples):
    """One event per name, since notices for different players overlap."""
    tracks = []
    for sample in samples:
        if "killed by" in sample["text"]:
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
    kept = [k for k in tracks if k["seen"] >= 2]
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
    votes, frames = Counter(), Counter()
    for sample in samples:
        if sample.get("cause") and start <= sample["time"] <= end:
            votes.update(sample["cause"])
            frames.update(set(sample["cause"]))
    if not votes:
        return ""
    name, count = votes.most_common(1)[0]
    return name if frames[name] >= 2 and count * 2 > votes.total() else ""
