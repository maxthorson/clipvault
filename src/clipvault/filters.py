"""Resolve common highlight queries to strict, composable metadata predicates."""
from __future__ import annotations

import calendar
import re
from datetime import datetime, timedelta

from clipvault import places
from clipvault.games import family
from clipvault.hud import BANNERS, MAPS, normalize

ALIASES = {
    "ace": ("aces", "aced"),
    "clutch": ("clutches", "clutched"),
    "kill": ("kills", "frag", "frags", "elimination", "eliminations", "eliminated"),
    "death": ("you died", "deaths", "died", "got killed", "was killed", "taken out", "killed by",
              "died to", "died by", "slain by", "eliminated by"),
    "first place": ("1st place", "finished first", "finished 1st"),
    "timed challenge": ("time trial", "timed run"),
    "goal": ("goals", "scored"),
    "save": ("saves",),
    "assist": ("assists",),
    "drift": ("drifting", "drifts"),
    "double kill": ("double kills", "2k", "doublekill"),
    "triple kill": ("triple kills", "3k", "triplekill"),
    "quad kill": ("quad kills", "4k", "quadra kill"),
    "penta kill": ("pentakill", "5k"),
    "victory": ("win", "wins", "won", "victory royale"),
    "defeat": ("loss", "lost", "losses"),
    "spike planted": ("spike plant", "planted the spike"),
    "spike defused": ("spike defuse", "defused the spike"),
}
KILLS = {"kill", "double kill", "triple kill", "quad kill", "penta kill"}
FILLER = set("""a an the my me i all those that show find from for during last this in on at and with got get where of
clips clip game games map round match highlight highlights had was is did score scores mode modes area room place places
position coordinates to by near when we played playing car drove driving player someone somebody""".split())
# "The end" is a Minecraft dimension and also how people speak of any clip.
COMMON = {"the end", "end"}
RACED = {"first place", "finish"}
RESULTS = {"victory", "defeat"}


def _contains(text, phrase):
    return f" {phrase} " in f" {text} "


def _pick(text, values):
    return next((v for v in sorted(values, key=len, reverse=True)
                 if v and _contains(text, normalize(v))), "")


def _words(text):
    """Words without a plural ending, so "fight" finds "Fights"."""
    return {w[:-1] if len(w) > 3 and w.endswith("s") and not w.endswith("ss") else w for w in text.split()}


def _drop(text, phrase):
    return " ".join(re.sub(rf"(?<!\w){re.escape(normalize(phrase))}(?!\w)", " ", " ".join(text.split()), count=1).split())


def _raced(row):
    """A clip that shows a race, not only a car."""
    return ("Racing" in row.get("activities", []) or bool(row.get("race_name") or row.get("race_position"))
            or any(e["type"] in RACED for e in row["events"]))


def _shown_map(event, row):
    return event.get("map", row.get("map_name", ""))


def _date_query(text):
    match = re.search(r"\b(20\d\d)[-/](\d{1,2})[-/](\d{1,2})\b", text)
    if match:
        y, m, d = map(int, match.groups())
        return match[0], f"{y}-{m:02}-{d:02}"
    for i in range(1, 13):
        match = re.search(rf"\b(?:{calendar.month_name[i]}|{calendar.month_abbr[i]})\.? +(\d{{1,2}})(?:st|nd|rd|th)?(?:,? +(20\d\d))?\b", text, re.I)
        if match:
            return match[0], (match[2] or "") + f"-{i:02}-{int(match[1]):02}"
    match = re.search(r"\b(today|yesterday)\b", text)
    if match:
        return match[0], (datetime.now().date()-timedelta(days=int(match[1]=="yesterday"))).isoformat()
    return "", ""


_TECH = re.compile(r"\b(?:\d{3,4}p|\d{1,3}\s*fps|hdr|h\.?26[45]|hevc|av1|aac|opus|mp4|mov|mkv|\d+ audio tracks?|auto clipped|autoclipped)\b")


def _matches_media(media, terms):
    video, audio = media.get("video", {}), media.get("audio", [])
    codec = video.get("codec_name", "").casefold()
    values = {codec, media.get("file", {}).get("extension", "").casefold()}
    if codec == "hevc":
        values.add("h265")
    if video.get("height"):
        values.add(f"{video['height']:g}p")
    if video.get("fps"):
        values.add(f"{round(video['fps'])}fps")
    if media.get("capture", {}).get("hdr_enabled"):
        values.add("hdr")
    if media.get("capture", {}).get("is_autoclipped"):
        values.add("autoclipped")
    if "audio" in media:
        values.add(f"{len(audio)}audiotrack")
        values.update(a.get("codec_name", "").casefold() for a in audio)
    return all(term.replace(" ", "").replace(".", "").replace("tracks", "track") in values
               for term in terms)


def filtered(storage, query, limit):
    # Quoted stand-alone speech is handled by the literal full-text path.
    rows = storage.indexed_facts()
    if not rows:
        return None
    text = query.casefold()
    date_raw, date = _date_query(text)
    if date:
        text = text.replace(date_raw, " ")
    target = re.search(r"\b(\d{1,2}:[0-5]\d(?:\.\d{3})?)\s+target\b", text)
    if target:
        text = text.replace(target[0], " ")
    time = re.search(r"\b([01]?\d|2[0-3]):([0-5]\d)(?::([0-5]\d))?\s*(am|pm)?\b", text)
    clock = ""
    if time:
        h = int(time[1])
        if time[4]:
            h = h % 12 + (12 if time[4] == "pm" else 0)
        clock = f"{h:02}:{time[2]}" + (f":{time[3]}" if time[3] else "")
        text = text.replace(time[0], " ")
    channel = re.search(r'\b(chat|mic|voice|game):\s*("[^"]+"|\S+)', text)
    if channel:
        text = text.replace(channel[0], " ")
    text = re.sub(r"(?<!\S)(\d{1,3})\s*[-–—]\s*(\d{1,3})(?!\S)", r"\1-\2", text)
    tech = _TECH.findall(text)
    text = normalize(_TECH.sub(" ", text))
    count = re.search(r"\b(\d{1,2}) (?:kills?|eliminations?|frags?)\b", text)
    if count:
        text = text[:count.start()] + "kill" + text[count.end():]
    personal = bool(re.search(r"\b(?:my|i)\b", text))
    games = {game for _, game, _ in rows if game != "Unknown"}
    prefixes = {" ".join(game.split()[:n]) for game in games
                for n in range(1, len(game.split())) if len(game.split()[0]) >= 4}
    game = _pick(text, games | prefixes | {"Valorant", "Fortnite", "Counter-Strike 2", "Overwatch 2"})
    if game:
        text = _drop(text, game)
    elif _contains(text, "victory royale"):
        game = "Fortnite"
    said = set(text.split()) - FILLER
    scoped = [row for row in rows if not game or (normalize(row[1]) + " ").startswith(normalize(game) + " ")]
    maps = {r.get("map_name", "") for _, g, r in rows if not game or normalize(g).startswith(normalize(game))}
    for catalog_game, names in MAPS.items():
        if not game or places.game_key(game) == places.game_key(catalog_game):
            maps.update(m for m in names if normalize(m) not in BANNERS or game or _contains(text, "map"))
    if not game and not _contains(text, "map"):
        maps = {m for m in maps if normalize(m) not in BANNERS}
    def usable(value):
        # One ordinary word names a room or a mode only if nothing else was asked.
        words = normalize(value)
        if not game and words in COMMON:
            return normalize(query) in COMMON or _contains(text, "dimension")
        return bool(game) or not words.isalpha() or said <= {words}

    local = {s["name"] for _, _, r in scoped for s in r.get("areas", []) if usable(s["name"])}
    area = _pick(" ".join(text.split()), local)
    if area:
        text = _drop(text, area)
    contexts = {v for _, _, r in scoped for v in places.labels(r)
                if normalize(v) not in BANNERS and v != "Racing" and usable(v)}
    context = []
    while value := _pick(" ".join(text.split()), contexts):
        context.append(value)
        contexts.discard(value)
        text = _drop(text, value)
    race = re.search(r"\b(?:races?|racing|raced)\b", text)
    racing = {key for key, title, r in scoped if _raced(r) or race and race[0] == "racing" and family(title) == "racing"}
    if race and (racing or game):
        text = _drop(text, race[0])
    else:
        race = None
    possible = _contains(text, "possible")
    name = _pick(" ".join(text.split()), maps)
    if name and possible:
        text = re.sub(r"\bpossible\b", " ", text)
    if name:
        text = _drop(text, name)
    events = set()
    aliases = {term: kind for kind in BANNERS for term in (kind, *ALIASES.get(kind, ()))}
    if not channel:
        for term in sorted(aliases, key=len, reverse=True):
            if _contains(text, term):
                events.add(aliases[term])
                text = re.sub(r"(?<!\w)" + re.escape(term) + r"(?!\w)", " ", text)
    if race and "victory" in events:
        events = events - {"victory"} | {"first place"}
    if not (date or clock or events or name or channel or game or target or tech or area or context or race):
        return None
    remaining = _words(" ".join(set(text.split()) - FILLER))
    asked = normalize(query)
    other = "match" if _contains(asked, "round") else "round" if _contains(asked, "match") else ""
    matches = []
    for key, title, r in rows:
        if normalize(r.get("title", "")) == normalize(query):
            # A pasted card title always finds its clip, even if its place and
            # its events were recorded a few seconds apart.
            first = next((e for e in r["events"] if e["type"] in events and e["source"] != "kill feed"), None)
            matches.append((key, r["recorded_at"], first["start"] if first else None,
                            first["title"] if first else "", True, True))
            continue
        if tech and not _matches_media(r.get("media", {}), tech):
            continue
        if race and key not in racing or not set(context).issubset(places.labels(r)):
            continue
        spans = [s for s in r.get("areas", []) if s["name"] == area]
        if area and not spans:
            continue
        if target and target[1] != r.get("target"):
            continue
        if game and not (normalize(title) + " ").startswith(normalize(game) + " "):
            continue
        if name and normalize(name) not in {normalize(_shown_map(e, r)) for e in ({}, *r["events"])} and not (
                possible and name in r.get("map_candidates", [])):
            continue
        recorded = r["recorded_at"]
        if (date and not recorded[:10].endswith(date)) or (clock and not recorded[11:].startswith(clock)):
            continue
        targets = [e for e in r["events"] if e["type"] in events or
                   ("kill" in events and e["type"] in KILLS)]
        targets = [e for e in targets if e["source"] != "kill feed" and
                   (not personal and not ("kill" in events and e["type"] in KILLS)
                    or e.get("scope") == "player" or e["type"] in RESULTS)]
        if name and not possible:
            targets = [e for e in targets if normalize(_shown_map(e, r)) == normalize(name)]
        # A banner known to close the other kind of contest is not an answer.
        targets = [e for e in targets if not (other and e["type"] in RESULTS and e.get("level") == other)]
        if area and targets:
            targets = [e for e in targets if any(s["start"] - .5 <= e["start"] <= s["end"] + .5 for s in spans)]
        if count and sum(e["type"] == "kill" for e in targets) != int(count[1]):
            continue
        types = {e["type"] for e in targets}
        if types & KILLS:
            types.add("kill")
        if not events.issubset(types):
            continue
        start = targets[0]["start"] if targets else None
        label = targets[0]["title"] if targets else ""
        if possible and name and name in r.get("map_candidates", []):
            label = f"Possible {name}"
            if start is None:
                start = 0.0
        if spans and not targets:
            start, label = spans[0]["start"], area
        if channel:
            track = "mic" if channel[1] == "voice" else channel[1]
            item = storage.get_clip_detail(key)
            part = next((seg for seg in item["transcript_segments"]
                         if seg.get("channel", "").casefold() == track and
                         _contains(normalize(seg["text"]), normalize(channel[2]))), None)
            if not part:
                continue
            start, label = part["start"], part["channel"]
        # The end of a match and a real race come before lesser answers.
        strong = any(e["type"] in RESULTS and e.get("level") == "match" for e in targets) or bool(race) and _raced(r)
        matches.append((key, recorded, start, label, False, strong))
    matches.sort(key=lambda m: (m[4], m[5], m[1]), reverse=True)
    output = []
    for offset in range(0, len(matches), 100):
        batch = matches[offset:offset+100]
        data = {c["id"]: c for c in storage.clips_by_ids([m[0] for m in batch])}
        for key, _, start, label, exact, _ in batch:
            clip = data[key]
            tokens = _words(normalize(" ".join(clip[k] for k in ("summary", "transcript", "filename", "tags"))))
            if remaining - tokens and not exact:
                continue
            output.append(dict(clip, matched_by=["highlight" if label else "metadata"],
                               matched_speech=bool(channel), match_start=start,
                               match_title=label, search_score=1.0))
            if len(output) >= limit:
                break
        if len(output) >= limit:
            break
    if not output and remaining and not (date or clock or events or name or channel or game or target or tech):
        return None  # The printed value was a coincidence. Let the text search look at every word.
    return storage.with_highlights(output)
