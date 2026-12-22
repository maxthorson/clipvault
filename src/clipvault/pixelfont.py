"""Read numbers drawn in Minecraft's fixed bitmap font."""
from __future__ import annotations

import re
from functools import lru_cache

# Each glyph is seven rows of five font pixels. A comma and its space fill the
# same six-pixel advance as a digit, so a coordinate line sits on one grid.
GLYPHS = {
    "0": "0e11131519110e", "1": "040c040404041f", "2": "0e11010608111f", "3": "0e11010601110e",
    "4": "030509111f0101", "5": "1f101e0101110e", "6": "0608101e11110e", "7": "1f110102040404",
    "8": "0e11110e11110e", "9": "0e11110f01020c", "-": "0000001f000000", ",": "00000000001010",
}


@lru_cache(maxsize=4)
def _templates(scale):
    import numpy as np
    from PIL import Image
    output = []
    for code in GLYPHS.values():
        bits = np.array([[int(code[i:i+2], 16) >> (4 - x) & 1 for x in range(5)] for i in range(0, 14, 2)])
        cell = np.zeros((8, 6), np.float32)
        cell[1:, 1:] -= .6 * bits  # the drop shadow
        cell[:7, :5] = np.where(bits, 1, cell[:7, :5])
        glyph = np.asarray(Image.fromarray(cell).resize((round(6 * scale), round(8 * scale)), Image.Resampling.BILINEAR))
        glyph = glyph - glyph.mean()
        output.append(glyph / np.linalg.norm(glyph))
    return np.stack(output)


def read(image, rect, scale, *, floor=.6, weak=.42):
    """Return the one line of digits, commas and minus signs in this strip."""
    import numpy as np
    from numpy.lib.stride_tricks import sliding_window_view
    strip = np.asarray(image.crop(rect).convert("L"), dtype=np.float32)
    marks = _templates(scale)
    patches = sliding_window_view(strip, marks.shape[1:])
    patches = patches - patches.mean(axis=(2, 3), keepdims=True)
    norm = np.sqrt((patches ** 2).sum(axis=(2, 3))) + 40
    score = np.einsum("yxhw,dhw->dyx", patches, marks, optimize=True) / norm
    digits = score[:10].max(axis=0)
    y, x = np.unravel_index(int(digits.argmax()), digits.shape)
    if digits[y, x] < floor:
        return ""

    def cell(center):
        left, top = max(0, round(center) - 1), max(0, y - 1)
        if center < -1 or center > score.shape[2]:
            return "", center
        window = score[:, top:y+2, left:round(center)+2]
        if not window.size:
            return "", center
        k, _, dx = np.unravel_index(int(window.argmax()), window.shape)
        if window.max() < weak:
            # A faint minus must not silently change the sign of a number.
            return ("?" if k == 10 and window.max() > .3 else ""), center
        return list(GLYPHS)[k], left + dx

    text, step = [cell(x)[0]], 6 * scale
    for direction in (-1, 1):
        at = float(x)
        while len(text) < 26:
            mark, at = cell(at + direction * step)
            if not mark:
                break
            text = [mark, *text] if direction < 0 else [*text, mark]
    return "".join(text)


def position(text):
    match = re.fullmatch(r",?(-?\d{1,6}),(-?\d{1,3}),(-?\d{1,6}),?", text)
    return ", ".join(match.groups()) if match and -64 <= int(match[2]) <= 320 else ""
