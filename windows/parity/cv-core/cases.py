"""Asks Python. See ../generate.py for the format."""
import difflib
import json
import random
import string
import sys
import unicodedata
from collections import Counter

STYLES = {
    "plain": {}, "sorted": {"sort_keys": True}, "compact": {"separators": (",", ":")},
    "sorted compact": {"sort_keys": True, "separators": (",", ":")},
    "pretty": {"indent": 2, "sort_keys": True}, "unicode": {"ensure_ascii": False},
}
# Case, class and spacing traps from many scripts, with some plain ASCII between.
LETTERS = ("aAbZzßẞİıſŉǅǆΣσςΑάΐᾳᾼﬁﬃჰᲰԱևЖж中かé́\u0307\u200d\u00ad"
           "0129٣४²①½Ⅷ_-'’\".,!?/\\<>&#·🎮🏁\ue000\ufeff\u0378")
SPACES = " \t\n\r\x0b\x0c\x1c\x1d\x1e\x1f\x85\xa0\u1680\u2003\u2028\u2029\u202f\u3000\u200b\0\x7f"
WORDS = ("Ridge Tunnel Harbor Mill Plaza Tower Bridge north SOUTH east-side Checkpoint 12 LAPS 3/5 "
         "winner Winner! mid B-main o'clock don't STOP it's THE END a I x2 10,000 +250 1:07.53").split()
FLOATS = [0.0, -0.0, 1.0, 0.1, 0.5, 1.5, 2.5, 3.5, 0.05, 0.15, 0.25, 0.35, 1.005, 2.675, 1e-4, 1e-5, 9.99995e-5,
          1e15, 1e16, 123456789012345680.0, 999999.5, 999999.4, 1e5, 1e6, 100000.5, 0.00012345678, 29.97, 59.94,
          119.88011988011988, 1/3, 2/3, 1e22, 1e23, 5e-324, 1.7976931348623157e308, 2**53 + 2.0, 1234567.891,
          -1234.5, -0.0005, 0.0005, 0.0015, 12.3455, 1e100, 8.5, 9.5, 10.5, -2.5, 65.0, 239.76]


def characters():
    """Every character that Python's Unicode version knows."""
    return [chr(i) for i in range(sys.maxunicode + 1)
            if not 0xD800 <= i < 0xE000 and unicodedata.category(chr(i)) != "Cn"]


def ranges(known, test):
    found, before = [], None
    for index, c in enumerate(known):
        if not test(c):
            continue
        if before is not None and index == before + 1:
            found[-1][1] = ord(c)
        else:
            found.append([ord(c), ord(c)])
        before = index
    return found


def runs(numbers):
    found = []
    for number in numbers:
        if found and number == found[-1][-1] + 1:
            found[-1].append(number)
        else:
            found.append([number])
    return found


def words(rng, most):
    return " ".join(rng.choice(WORDS) for _ in range(rng.randint(0, most)))


def mixed(rng, most=14):
    return "".join(rng.choice((LETTERS, LETTERS, SPACES, string.ascii_letters)[rng.randrange(4)])
                   for _ in range(rng.randint(0, most)))


def number(rng):
    kind = rng.randrange(5)
    if kind == 0:
        return rng.uniform(-100, 100)
    if kind == 1:
        return round(rng.uniform(0, 1000), rng.randrange(5))
    if kind == 2:
        return rng.randrange(-20000, 20000) / 8
    if kind == 3:
        return rng.random() * 10 ** rng.randrange(-12, 20)
    return rng.randrange(1, 10**6) / 1000


def value(rng, depth=0):
    kind = rng.randrange(9 if depth < 4 else 6)
    if kind == 0:
        return rng.choice([None, True, False])
    if kind == 1:
        return rng.choice([0, 1, -1, 2**31, -2**63, 2**63 - 1, 2**64 - 1, rng.randrange(-10**6, 10**6)])
    if kind == 2:
        return number(rng)
    if kind in (3, 4, 5):
        return mixed(rng) if kind == 3 else words(rng, 4)
    if kind == 6:
        return [value(rng, depth + 1) for _ in range(rng.randrange(5))]
    return {(mixed(rng, 5) if rng.random() < .3 else rng.choice(WORDS)): value(rng, depth + 1)
            for _ in range(rng.randrange(6))}


def text_facts(text):
    def whole():
        try:
            found = int(text)
        except ValueError:
            return None
        return found if -2**63 <= found < 2**63 else None
    return {
        "casefold": text.casefold(), "title": text.title(), "capitalize": text.capitalize(),
        "lower": text.lower(), "upper": text.upper(), "split": text.split(), "strip": text.strip(),
        "lstrip": text.lstrip(), "rstrip": text.rstrip(), "splitlines": text.splitlines(), "repr": repr(text),
        "alpha": text.isalpha(), "alnum": text.isalnum(), "digit": text.isdigit(), "upper only": text.isupper(),
        "int": whole(),
    }


def number_facts(number):
    return {"repr": repr(number), "general": f"{number:g}", "commas": f"{number:,.3f}",
            "fixed": [f"{number:.{n}f}" for n in range(4)], "round": [repr(round(number, n)) for n in range(1, 5)],
            "whole": round(number) if abs(number) < 1e15 else None}


def decoded(text, start):
    """What raw_decode finds, or the error. Positions count characters."""
    try:
        found, end = json.JSONDecoder().raw_decode(text, start)
    except json.JSONDecodeError as error:
        return str(error)
    return [json.dumps(found), end]


def loaded(text):
    try:
        return [json.dumps(json.loads(text))]
    except json.JSONDecodeError as error:
        return str(error)


def halved(text, start=0):
    """Whether this reads as half a surrogate pair, which a Rust string cannot hold."""
    try:
        json.dumps(json.JSONDecoder().raw_decode(text, start)[0], ensure_ascii=False).encode()
    except json.JSONDecodeError:
        pass
    except UnicodeEncodeError:
        return True
    return False


def damaged(rng, text):
    for _ in range(rng.randrange(1, 3)):
        at = rng.randrange(len(text) + 1)
        text = text[:at] + rng.choice(["", ",", "}", "]", "{", "[", ":", '"', "\\", "\n", " ", "x", "-", "1", "é", "\x01",
                                       "\\u00e9", "\\ud83c", "\\udfae", "\\u12"]) + text[at + rng.randrange(3):]
    return text


def public():
    rng = random.Random(1987)
    known = characters()
    for name, change in (("casefold", str.casefold), ("title", str.title), ("capitalize", str.capitalize),
                         ("lower", str.lower), ("upper", str.upper)):
        yield "characters", "changes", name, [[ord(c), change(c)] for c in known if change(c) != c]
    for name, test in (("space", str.isspace), ("alpha", str.isalpha), ("alnum", str.isalnum),
                       ("digit", str.isdigit), ("upper only", str.isupper), ("printable", str.isprintable)):
        yield "characters", "class", name, ranges(known, test)
    yield "characters", "digits", None, [[ord(c), int(c)] for c in known if c.isdecimal()]
    yield "characters", "known", None, [[run[0], run[-1]] for run in runs(map(ord, known))]

    texts = ["", " ", "HELLO wORLD", "they're bill's", "ΌΣΟΣ ΟΣ Σ ΑΣ.Β ΑΣ. ΑΣ\u0301", "ǆabc ǅ", "12abc 3D x2", "ﬁne ﬂag",
             "a\r\nb\n\rc\n", "  1_000 ", "1__0", "_1", "+7", "-٤٢", "- 1", "--1", "٣४", "9" * 25, "'", "\"'", "\\n"]
    texts += [mixed(rng) for _ in range(700)] + [words(rng, 6) for _ in range(100)]
    for text in texts:
        yield "text", "text", text, text_facts(text)

    for found in [*FLOATS, *(number(rng) for _ in range(1000))]:
        yield "numbers", "number", found, number_facts(found)
    for found in [0, 7, 999, 1000, -1000, 123456, 1234567, -987654321, 2**63 - 1]:
        yield "numbers", "commas", found, f"{found:,}"

    samples = [{}, [], [[], {}], {"b": 1, "a": {"d": [], "c": [1, 2.0]}}, {"é": "ü", "Z": 1, "z": 2, "😀": 3, "\uffff": 4}]
    for found in samples + [value(rng) for _ in range(300)]:
        yield "json", "dumps", found, {name: json.dumps(found, **style) for name, style in STYLES.items()}
        yield "json", "value", found, {"str": str(found), "true": bool(found), "type": type(found).__name__}
    texts = ["", " ", "nul", "-", "-a", "01", "1.", "1.e5", "1e", "1e+", "-0", "-0.0", "1E5", "[1,]", '{"a":1,}', "[1 2]",
             '{"a" 1}', "{a:1}", '{"a":1 "b"}', '"abc', '"a\nb"', '"\\x"', '"\\u12"', '"\\u00g0"', '"\\ud83c\\udfae"',
             '"\\', '"\\u1234', '"\\ud83c\\u12"', '\ufeff{}', "[1] 2", '{"a":1,"a":2,"b":3,"a":4}', "[", "{", "[1,", '{"a":',
             "\u00a01", "tru", "truex", " \t\r\n[ 1 , 2 ] ", "0.1e-7", "123456789012345678"]
    for _ in range(500):
        text = json.dumps(value(rng), indent=rng.choice([None, None, 1]), ensure_ascii=rng.random() < .5)
        texts.append(damaged(rng, text) if rng.random() < .8 else text)
    for text in texts:
        # Half a surrogate pair, NaN and integers beyond 64 bits are the known differences, so all are left out.
        if not halved(text):
            yield "json", "loads", text, loaded(text)
        start = text.find("{")
        if start >= 0 and not halved(text, start):
            yield "json", "decode", [text, start], decoded(text, start)

    for index in range(600):
        size = (3, 6, 40, 80)[index % 4]
        first = words(rng, size)
        second = list(first)
        for _ in range(rng.randrange(1 + len(second) // 3)):
            at = rng.randrange(len(second))
            second[at:at + rng.randrange(3)] = rng.choice(["", "e", "l", " ", "I"])
        second = "".join(second) if rng.random() < .8 else words(rng, size)
        yield "compare", "ratio", [first, second], difflib.SequenceMatcher(None, first, second).ratio()
    for _ in range(200):
        items = [rng.choice(WORDS[:7]) for _ in range(rng.randrange(1, 14))]
        counted = Counter(items)
        yield "compare", "count", items, {
            "common": counted.most_common(), "two": counted.most_common(2), "best": max(counted, key=counted.get),
            "longest": max(items, key=len), "unique": list(dict.fromkeys(items))}


def private(library):
    """Everything the real library stored, read and written again, and its own text lines."""
    for stage in ("hud", "synthesis", "probe", "vision", "game-identification", "vision-segment-%"):
        for _, stored in library.artifacts(stage):
            yield "stored", "again", stored, json.dumps(json.loads(stored))
            if stage in ("hud", "probe"):
                yield "stored", "sorted", stored, json.dumps(json.loads(stored), sort_keys=True)
    lines = []
    for _, stored in library.artifacts("vision-segment-%"):
        lines += json.loads(stored).get("onscreen_text", [])
    lines = list(dict.fromkeys(map(str, lines)))
    for line in lines[:20000]:
        yield "lines", "text", line, text_facts(line)
    rng = random.Random(7)
    for _ in range(20000):
        pair = rng.sample(lines, 2)
        yield "lines", "ratio", pair, difflib.SequenceMatcher(None, *pair).ratio()
