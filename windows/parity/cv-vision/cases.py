"""Asks Python. See ../generate.py for the format.

Public pictures are drawn from a few numbers, the same way here and in cases.rs, so
none has to be stored. Exact operations compare a hash. The others compare how far the
answer is from Python's, which is then part of the input.
"""
import base64
import hashlib
from io import BytesIO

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
    from clipvault import games, minimap, player_events

    yield "data", "layouts", None, [str(label) for label in games._layouts()["labels"]]
    for name in ("game_layouts.npz", "score_digits.npz", "minimap_features.npz"):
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
    """The map in real frames. Only the gray minimap is stored."""
    from clipvault import minimap

    for _, files in library.frames():
        for file in files:
            frame = Image.open(BytesIO(file.read_bytes())).convert("RGB").resize((1920, 1080))
            gray = np.asarray(frame.crop((0, 28, 372, 370)).convert("L"))
            yield "maps", "map of", packed(gray), minimap.match(frame)
