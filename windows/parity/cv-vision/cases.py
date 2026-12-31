"""Asks Python. See ../generate.py for the format.

Public pictures are drawn from a few numbers, the same way here and in cases.rs, so
none has to be stored. Exact operations compare a hash. The others compare how far the
answer is from Python's, which is then part of the input.
"""
import base64
import hashlib
from contextlib import contextmanager

import numpy as np
from PIL import Image, ImageFilter

FILTERS = {"bilinear": Image.Resampling.BILINEAR, "bicubic": Image.Resampling.BICUBIC,
           "lanczos": Image.Resampling.LANCZOS}
SIZES = ((37, 29), (120, 90), (333, 222), (512, 288))


def picture(width, height, channels, seed):
    """Overlapping rectangles with some noise."""
    state = seed

    def draw(limit):
        nonlocal state
        state = (state * 1103515245 + 12345) % 2**31
        return (state >> 12) % limit

    pixels = np.zeros((height, width, channels), np.int64)
    for _ in range(40):
        left, top, wide, high = draw(width), draw(height), draw(width) // 3 + 1, draw(height) // 3 + 1
        for channel in range(channels):
            pixels[top:top + high, left:left + wide, channel] = draw(224)
    index = np.arange(pixels.size).reshape(pixels.shape)
    pixels = (pixels + (index * index * 31 + index * 17 + seed >> 3 & 31)).astype(np.uint8)
    return Image.fromarray(pixels[:, :, 0] if channels == 1 else pixels)


def pixels(image):
    return hashlib.sha256(np.asarray(image).tobytes()).hexdigest()


def packed(array):
    return base64.b64encode(np.ascontiguousarray(array).tobytes()).decode()


def public():
    from clipvault import minimap, player_events

    for name in ("score_digits.npz", "minimap_features.npz"):
        path = player_events.__file__.replace("player_events.py", name)
        with np.load(path, allow_pickle=False) as data:
            yield "data", "npz", name, [[key, list(data[key].shape), content(data[key])] for key in data.files]

    for seed, (width, height) in enumerate(SIZES, 1):
        for channels in (1, 3):
            spec = [width, height, channels, seed]
            image = picture(*spec)
            yield "pictures", "picture", spec, pixels(image)
            if channels == 3:
                yield "pictures", "gray", spec, pixels(image.convert("L"))
            for name, method in FILTERS.items():
                for size in ((384, 216), (width // 2 + 1, height // 3 + 1), (width, height * 2), (width * 3, height)):
                    yield "pictures", "resize", [spec, size, name], pixels(image.resize(size, method))
            for box in ((-13, 7, width // 2, height + 9), (3, 5, width - 4, height - 6)):
                yield "pictures", "crop", [spec, box], pixels(image.crop(box))
            if channels == 1:
                for radius in (14, 5.5, 2):
                    yield "pictures", "blur", [spec, radius], pixels(image.filter(ImageFilter.GaussianBlur(radius)))
            if width <= 120:
                turned = image.rotate(-6, Image.Resampling.BICUBIC)
                yield "near", "rotate", [spec, -6, packed(turned)], True
                for slope in (.2, .25, .31):
                    matrix = (1, -slope, slope * height / 2, 0, 1, 0)
                    slanted = image.transform(image.size, Image.Transform.AFFINE, matrix, Image.Resampling.BICUBIC,
                                              fillcolor=255 if channels == 1 else (255,) * 3)
                    yield "near", "affine", [spec, matrix, 255, packed(slanted)], True
    for width, height, size in ((6, 8, (9, 12)), (6, 8, (13, 17)), (40, 30, (7, 9)), (6, 8, (6, 20))):
        spec = [width, height, 1, 9]
        image = Image.fromarray(np.asarray(picture(*spec), np.float32) / 255)
        yield "near", "resize float", [spec, size, packed(np.asarray(image.resize(size, FILTERS["bilinear"])))], True

    for seed in range(1, 7):
        spec = [372, 342, 1, seed]
        yield "pictures", "map", spec, minimap.match(framed(picture(*spec)))
    for seed in range(1, 4):
        spec = [160, 120, 1, seed]
        points, descriptors = minimap.features(np.asarray(picture(*spec)))
        yield "near", "points", [spec, packed(points), packed(descriptors.astype(np.uint8))], True


    yield from drawn()
    yield from still()
    yield from tables()


def scene(back, boxes=(), text=(), digits=()):
    """What a frame shows: a color or the seed of a picture, then boxes [left, top, right,
    bottom, red, green, blue], numbers in Minecraft's font, and digits of a Valorant score."""
    return [back, list(boxes), list(text), list(digits)]


def frame(spec):
    from clipvault import pixelfont, screen
    back, boxes, text, digits = spec
    if isinstance(back, int):
        a = np.asarray(picture(480, 270, 3, back)).repeat(4, axis=0).repeat(4, axis=1).copy()
    else:
        a = np.full((1080, 1920, 3), back, np.uint8)
    for x0, y0, x1, y1, *color in boxes:
        a[y0:y1, x0:x1] = color
    for line, left, top, size in text:  # The size of a font pixel in quarters.
        for i, mark in enumerate(line):
            code = pixelfont.GLYPHS[mark]
            for y in range(7 * size // 4):
                for x in range(5 * size // 4):
                    if int(code[y * 4 // size * 2:][:2], 16) >> (4 - x * 4 // size) & 1:
                        a[top + y, left + i * 6 * size // 4 + x] = 250
    for digit, left, top in digits:
        a[top:top + 24, left:left + 16][screen._digits()[digit] > 0] = 235
    return Image.fromarray(a)


# Invented text for crops, by page mode and size. A "|" parts lines.
SAID = {
    "overwatch": {"7 556x80": "ESCORT THE PAYLOAD", "7 450x120": "40 % 32 %", "7 764x88": "PUSH | TOYBOX",
                  "7 660x76": "TOYBOX|--", "7 480x60": "HYBRID"},
    "overwatch other": {"7 450x120": "4O % 32 %"},
    "marvel rivals": {"6 1236x126": "DEFEND THE LANTERN| . ", "6 680x148": "VICTORY", "6 920x310": "READY|| CANCEL"},
    "fortnite": {"6 1300x124": "ZONE LOBBY", "6 1060x306": "READY UP", "11 1220x140": "ROUND 2",
                 "6 1050x120": "PAPER DOCKS|x", "7 376x56": "NEAR"},
    "minecraft": {"6 1120x380": "Day 12", "6 388x80": "Paper Trail", "6 584x120": "Paper Trail"},
    "minecraft other": {"6 388x80": "Paper Trail", "6 584x120": "Paper Trall"},
    "forza horizon 5": {"6 1320x420": "LAP 1/3", "6 660x230": "SPEED", "7 700x80": "PAPER SPRINT",
                        "7 1920x60": "TOY CAR"},
    "marathon": {"7 840x102": "PAPER YARD"},
    "among us": {"7 1040x116": " Engine Room "},
    "valorant": {"7 484x76": "THE RANGE"},
    "gamble with your friends": {"7 414x96": "$ 120"},
}


def scenes():
    """Frames that hold what each game's readers look for, and near misses."""
    plain, white, red, teal = [30, 32, 35], [240, 240, 240], [200, 60, 60], [60, 200, 180]
    gold = [235, 215, 90]
    yield "noise", scene(3)
    yield "noise", scene(4)
    yield "plain", scene(plain)
    yield "white", scene(white)
    # A kill, a death and a teammate's kill, with outlines on the local side only.
    def row(i, left, seam, first, second, mine=0):
        top = 96 + 39 * i
        boxes = [[left, top, seam, top + 33, *first], [seam, top, 1904, top + 33, *second]]
        x0, x1 = (left, seam) if mine > 0 else (seam, 1904)
        lines = [[x0, top, x1, top + 2, *gold], [x0, top + 31, x1, top + 33, *gold]] if mine else []
        name = [[left + 40 + 14 * k, top + 9, left + 48 + 14 * k, top + 24, *white] for k in range(7)]
        return boxes + lines + name
    # The game trims the portrait on the local side, too.
    trim = [[1420, 96, 1423, 129, *gold], [1901, 135, 1904, 168, *gold]]
    feed = row(0, 1420, 1660, teal, red, 1) + row(1, 1500, 1700, red, teal, -1) + row(2, 1450, 1640, teal, red) + trim
    medal = [[916, 815, 1004, 819, *white], [916, 899, 1004, 903, *white],
             [916, 815, 920, 903, *white], [1000, 815, 1004, 903, *white]]
    yield "valorant", scene(plain, feed + medal, digits=[[7, 814, 38], [1, 1080, 38], [2, 1094, 38]])
    yield "valorant", scene(plain, feed[7:], digits=[[0, 814, 38], [0, 1089, 38]])
    yield "valorant", scene(5, feed + medal, digits=[[3, 814, 38]])
    banner = [[860 + 24 * k, 165, 871 + 24 * k, 232, *white] for k in range(8)]
    result = [[620 + 40 * k, 490, 632 + 40 * k, 590, *white] for k in range(17)]
    label = [[70 + 9 * k, 17, 75 + 9 * k, 31, *white] for k in range(9)]
    strip = [[830 + 12 * k, 304, 837 + 12 * k, 321, 150, 150, 150] for k in range(15)]
    yield "valorant", scene([60, 70, 80], banner + result + label + strip)
    # Fortnite: medal, heading, notice, death panel, health bar and feed.
    notice = [[780 + 11 * k, 664, 785 + 11 * k, 684, *white] for k in range(14)]
    for color in ([230, 60, 70], [230, 210, 60]):
        name = [[936 + 11 * k, 664, 942 + 11 * k, 684, *color] for k in range(12)]
        heading = [[870 + 12 * k, 784, 876 + 12 * k, 800, *white] for k in range(16)]
        award = [[848, 812, 884, 850, 210, 60, 70], [1036, 812, 1072, 850, 210, 60, 70]]
        cross = [[46, 970, 54, 992, *white], [72, 968, 396, 992, 70, 230, 80]]
        lines = [[28 + 12 * k, 600, 34 + 12 * k, 614, 60, 220, 120] for k in range(12)]
        lines += [[260 + 12 * k, 600, 268 + 12 * k, 614, 220, 60, 70] for k in range(7)]
        killer = [[840 + 14 * k, 405, 850 + 14 * k, 445, 220, 50, 60] for k in range(16)]
        yield "fortnite", scene(plain, notice + name + heading + award + cross + lines + killer)
    yield "fortnite", scene([150, 180, 200], [[46, 970, 54, 992, *white], [72, 968, 396, 992, 80, 30, 40]])
    banner = [[640 + 50 * k, 180, 662 + 50 * k, 260, *white] for k in range(12)]
    yield "fortnite", scene(plain, banner)
    # Overwatch: red and white notices, round counters, a check mark and a flat scoreboard.
    credit = [[860, 750, 1060, 782, 210, 60, 90], [780, 800, 1140, 832, 235, 235, 235]]
    credit += [[885 + 12 * k, 758, 892 + 12 * k, 774, *white] for k in range(13)]
    share = [[850 + 12 * k, 74, 856 + 12 * k, 94, *white] for k in range(4)]
    check = [[708 + k, 112 + k, 713 + k, 117 + k, *white] for k in range(6)]
    check += [[713 + k, 117 - k, 718 + k, 122 - k, *white] for k in range(12)]
    counter = [[1158, 72, 1184, 94, *white], [1162, 68, 1180, 98, *white]]
    yield "overwatch 2", scene([20, 22, 26], credit + share + check)
    yield "overwatch", scene([90, 100, 110], [[880, 750, 1060, 782, 210, 60, 90]] + counter)
    yield "overwatch", scene(plain, [[700, 745, 1220, 775, 225, 120, 60]])
    # Marvel Rivals: a white feed row with a blue name before a red one, and the other order.
    def plate(top, one, two):
        boxes = [[1560, top, 1860, top + 26, 225, 225, 225]]
        boxes += [[1580 + 12 * k, top + 6, 1586 + 12 * k, top + 18, *one] for k in range(7)]
        return boxes + [[1750 + 12 * k, top + 6, 1756 + 12 * k, top + 18, *two] for k in range(7)]
    blue, crimson = [30, 50, 110], [170, 30, 40]
    yield "marvel rivals", scene(plain, plate(38, blue, crimson) + plate(76, crimson, blue))
    # Minecraft: coordinates, a day, and the flat panel of an advancement.
    yield "minecraft", scene([45, 60, 50], [[1620, 5, 1912, 70, 33, 33, 33]],
                             [["-120,64,3071", 176, 214, 15], ["12", 262, 260, 15]])
    yield "minecraft", scene([110, 140, 90], (), [["18,70,-245", 1700, 294, 6]])
    # Forza: the letterboxed introduction, and the player's row in a leaderboard.
    yield "forza horizon 5", scene([90, 90, 90], [[0, 0, 1920, 100, 10, 10, 10], [1832, 210, 1870, 236, 240, 220, 40]])
    yield "marathon", scene(plain, [[830 + 14 * k, 92, 838 + 14 * k, 110, 190, 230, 40] for k in range(12)])
    yield "among us", scene(plain, [[760 + 14 * k, 975, 768 + 14 * k, 1005, *white] for k in range(20)])
    # Counter-Strike: a red frame around a kill, a dark red row for a death, and a plain row.
    def dark(top, left, fill, outline=None):
        lines = [[left, top, 1911, top + 2], [left, top + 29, 1911, top + 31], [left, top, left + 2, top + 31],
                 [1909, top, 1911, top + 31]] if outline else []
        names = [[left + x, top + 9, left + x + 50, top + 21, 200, 200, 210] for x in (12, 130, 220)]
        return [[left, top, 1911, top + 31, *fill]] + [[*line, *outline] for line in lines] + names
    for ground in ([70, 80, 90], [196, 170, 128]):
        shade = [round(c * .3) for c in ground]
        yield "counter strike", scene(ground, dark(75, 1500, shade) + dark(109, 1560, shade, [225, 0, 0])
                                      + dark(143, 1480, shade, [225, 0, 0]) + dark(177, 1600, [90, 25, 25]))
    # The same rows a little lower, as another screen shape puts them.
    lower = [[x0, y0 + 13, x1, y1 + 13, *color] for x0, y0, x1, y1, *color in feed]
    yield "valorant", scene(plain, lower + medal)
    yield "marvel rivals", scene(plain, plate(51, blue, crimson) + plate(96, blue, crimson))
    # Strokes as large as the lettering of the Marvel Rivals result, on a yellow slash.
    yield "marvel rivals", scene(plain, [[350, 520, 1650, 700, 240, 210, 40]]
        + [[480 + 135 * k, 465, 540 + 135 * k, 670, *white] for k in range(7)])
    yield "gamble with your friends", scene(plain, [[1790 + 14 * k, 38, 1798 + 14 * k, 55, *white] for k in range(6)])


# What the crops of the feed readers say, for every scene.
NAMES = {
    "valorant": {"7 1200x128": "ELIMINATED", "8 508x214": "W.O.N", "7 448x108": "VICTORY!", "7 640x220": "ROUND 4",
                 "6 924x219": "Paper Fox|SWITCH  PLAYEP", "11 400x170": "KILLED BY Rayna 120", "7 1068x135": "paper-fox"},
    "fortnite": {"6 960x321": "DOUBLE ELIM|ELlMINATION", "6 608x224": "VICT0RY R0YALE victory royal",
                 "7 840x180": "ELIMINATED 8Y", "7 1708x256": "PaperFox", "7 498x156": "ELIMINATED",
                 "7 648x156": "KNOCKED DOWN"},
    "overwatch": {"7 1360x130": "ELIMINATED BY", "7 2128x248": "Paper_Fox 12",
                  "7 1336x160": "You were el1minated by", "7 636x160": "ASSlST Paper Fox"},
    "marvel rivals": {"7 555x55": "DEFEATED BY", "7 1040x180": "Paper.Fox", "8 446x147": "'yICTORY"},
    "minecraft": {"6 2000x640": "You died!|Fox was slain by Zomble|Score 4"},
    "forza horizon 5": {"6 535x230": "TIME REMAINING 1:02|TARGET: 01:30.250", "6 1120x450": "PAPER SPRINT FINISHED",
                        "6 780x75": "1ST"},
}


class Said:
    """A reader with invented answers. It keeps each one under the crop it belongs to."""

    def __init__(self, texts, rest=""):
        self.texts, self.rest, self.said = texts, rest, {}

    def __call__(self, image, mode=6):
        text = self.texts.get(f"{mode} {image.width}x{image.height}", self.rest)
        lines = self.said[name_of(image, mode)] = text.split("|") if text else []
        return list(lines)


def drawn():
    """Every reader on every scene it could meet. Rust has to ask for the same crops."""
    from clipvault import hud, pixelfont, player_events, screen
    texts = [(name.removesuffix(" other"), said) for name, said in SAID.items()]
    readers = {name: getattr(player_events, name) for name in (
        "valorant_feed", "valorant_owner", "valorant_spectated", "valorant_killer", "fortnite",
        "fortnite_killer", "overwatch", "overwatch_killer", "rivals_killer", "rivals_result")}
    for shows, spec in scenes():
        image = frame(spec)
        yield "scenes", "frame", spec, pixels(image)
        yield "scenes", "signals", spec, [
            player_events.valorant(image), player_events.fortnite_health(image),
            player_events.fortnite_feed(image), player_events.rivals_feed(image),
            [player_events.counter_strike(image)[key] for key in ("feed", "fallen")]]
        yield "scenes", "numbers", spec, [pixelfont.read(image, box, size) for box, size in (
            ((168, 205, 440, 255), 3.75), ((1640, 284, 1912, 326), 1.5), ((250, 252, 440, 300), 3.75))]
        general = shows in ("noise", "plain", "white")
        for game, said in texts:
            if general or shows.split()[0] == game.split()[0]:
                read = Said(said)
                yield "scenes", "context", [spec, game, read.said], unsure(screen.observe(image, game, read))
        for name, reader in readers.items():
            if general or shows.split()[0] in name or name.startswith("rivals_") and "rivals" in shows:
                said = NAMES[next(g for g in NAMES if g.split()[-1] == name.split("_")[0])]
                read = Said(said, "Paper Fox")
                yield "scenes", "reader", [spec, name, read.said], reader(image, read)
        played = list(NAMES) if general else [shows]
        for game in played:
            read = Said({**SAID.get(game, {}), **NAMES.get(game, NAMES["overwatch"])}, "Paper Fox")
            lines, signals, label = hud._observe(saved(image), game, read, True)
            yield "frames", "observe", [spec, game, read.said], [lines, unsure(signals), label and pixels(label)]
    for text in ("12,64,-300", ",0,320,7,", "1,321,1", "1234567,1,1", "12,64", "?1,2,3", "-5,-64,-5"):
        yield "scenes", "position", text, pixelfont.position(text)
    for code in ("Straße 9", "K\u0130LL", "A-b c"):
        yield "scenes", "letters", code, "".join(c for c in code.casefold() if "a" <= c <= "z")


def saved(image):
    """`_observe` opens a file. A lossless one keeps the scene as it is."""
    from io import BytesIO
    file = BytesIO()
    image.save(file, "PNG")
    file.seek(0)
    return file


def unsure(signals):
    """A likeness can differ in the last places of a float."""
    return {k: round(v, 4) if k == "point_taken" else v for k, v in signals.items()}


def jpeg(image):
    from io import BytesIO
    file = BytesIO()
    image.save(file, "JPEG", quality=80)
    return base64.b64encode(file.getvalue()).decode()


def files(folder, pictures, order):
    from pathlib import Path
    paths = []
    for i, at in enumerate(order):
        paths.append(Path(folder) / f"frame-{i + 1:06}.jpg")
        paths[-1].write_bytes(base64.b64decode(pictures[at]))
    return paths


def still():
    """Whole clips of drawn frames, from JPEG files to samples."""
    from io import BytesIO
    from tempfile import TemporaryDirectory
    from PIL import Image
    from clipvault import games, hud, ocr
    from clipvault.media import picture_detail
    small = [jpeg(picture(160, 90, 3, seed)) for seed in (11, 12)]
    known = {}
    for shows, spec in scenes():
        known.setdefault(shows, []).append(spec)
    clips = [("valorant", known["valorant"][:2] + known["valorant"][3:], [1] * 2 + [0] * 9 + [1] * 3 + [2] * 14),
             ("fortnite", known["fortnite"], [2, 2, 0, 0, 0, 1, 3]),
             ("minecraft", known["minecraft"], [1, 1, 0]), ("chess", known["plain"], [0])]
    with TemporaryDirectory() as folder:
        looks = [*small, jpeg(picture(1280, 720, 3, 13)), jpeg(Image.new("RGB", (320, 180), (90, 90, 90)))]
        looks += [jpeg(Image.open(BytesIO(base64.b64decode(looks[2]))).point(lambda p: min(255, p + 4))),
                  base64.b64encode(b"not a picture").decode()]
        shades = [*looks, jpeg(Image.new("RGB", (640, 360), (0, 0, 0)))]
        for path in files(folder, shades, range(len(shades))):
            shown = shades[int(path.stem[6:]) - 1]
            yield "clips", "detail", [shown, picture_detail(path)], True
        for order in ([0, 0, 1, 1, 0], [3, 2, 3, 2, 4, 2], [5, 0, 5, 0], [i // 9 % 3 for i in range(130)], []):
            paths = files(folder, looks, order)
            yield "clips", "distinct", [looks, order], [paths.index(path) for path in games.distinct_frames(paths)]
        for game, specs, order in clips:
            pictures = [jpeg(frame(spec)) for spec in specs]
            read = Said({**SAID.get(game, {}), **NAMES.get(game, {})}, "CLUTCH" if game == "valorant" else "Paper Fox")
            pages, stacked = ocr.read_pages, ocr.read_rows

            def rows(sheet, height, near=None):
                read.said[name_of(sheet, "rows")] = labels = [
                    ["Paper Yard", "", "B  Main"][i % 3] for i in range(sheet.height // height)]
                return labels
            ocr.read_pages, ocr.read_rows = lambda images, mode, near=None: [read(i, mode) for i in images], rows
            try:
                samples, callouts = hud.collect(files(folder, pictures, order), game)
            finally:
                ocr.read_pages, ocr.read_rows = pages, stacked
            samples = [dict(sorted(unsure(sample).items())) for sample in samples]
            yield "clips", "collect", [pictures, order, game, read.said], [samples, list(callouts.items())]


def tables():
    """What Tesseract prints for a sheet of labels, and which text belongs to which row."""
    from clipvault import ocr
    head = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n"
    def line(level, top, tall, text):
        return f"{level}\t1\t1\t1\t1\t1\t5\t{top}\t50\t{tall}\t90.5\t{text}\n"
    run = ocr._run
    for table in ("", head, head + line(5, 10, 30, "Paper") + line(5, 12, 30, "Yard") + line(4, 90, 30, "")
                  + line(5, 170, 41, "a\tb") + line(5, 400, 30, "out") + line(5, 0, 84, "x") + "5\tshort\n"):
        ocr._run = lambda *_, **__: table
        try:
            yield "scenes", "table", [table, 4, 84], ocr.read_rows(Image.new("L", (675, 336)), 84)
        finally:
            ocr._run = run


def content(array):
    """Text as it is, numbers as a hash of what Rust reads them as."""
    if array.dtype.kind == "U":
        return array.tolist()
    return hashlib.sha256(array.astype(np.uint8 if array.dtype.kind == "u" else "<f4").tobytes()).hexdigest()


def framed(gray):
    """A frame with this minimap in its place. The three equal channels stay the same gray."""
    frame = Image.new("RGB", (1920, 1080))
    frame.paste(gray.convert("RGB"), (0, 28))
    return frame


def private(library):
    """Real frames. A folder of CLIPVAULT_PARITY_FRAMES holds one clip, half a second apart.

    Pictures are not stored, only where they are. What Tesseract said is stored under a hash
    of the crop, so Rust gets an answer only for exactly the same crop.
    """
    from clipvault import hud, minimap, ocr

    titles = dict(library.db.execute("SELECT filename,game FROM clips"))
    for clip, files in library.frames():
        game = titles.get(clip, "")
        for file in files[::20]:
            yield "maps", "map of", [clip, file.name], minimap.match(hud._load(file))
        with recorded(ocr) as said:
            samples, callouts = hud.collect(files, game)
        yield "clips", "clip", [clip, game, said, samples, list(callouts.items())], True


@contextmanager
def recorded(ocr):
    """Keeps every answer of Tesseract under the crop it belongs to."""
    said, pages, rows = {}, ocr.read_pages, ocr.read_rows

    def read_pages(images, mode, near=None):
        answers = pages(images, mode, near)
        said.update((name_of(image, mode), lines) for image, lines in zip(images, answers))
        return answers

    def read_rows(sheet, height, near=None):
        said[name_of(sheet, "rows")] = answer = rows(sheet, height, near)
        return answer

    ocr.read_pages, ocr.read_rows = read_pages, read_rows
    try:
        yield said
    finally:
        ocr.read_pages, ocr.read_rows = pages, rows


def name_of(image, mode):
    return f"{mode} {image.width}x{image.height}x{len(image.getbands())} {pixels(image)}"
