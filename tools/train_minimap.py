"""Compile numeric reference features from transparent Valorant-API map icons.

Run PYTHONPATH=src python tools/train_minimap.py build/context/refs after
placing <displayName>.png for each callout map in the input directory.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from clipvault import minimap, places


def main(folder):
    arrays = {}
    for name in sorted(places.CORPUS["callouts"]):
        with Image.open(folder / f"{name}.png") as icon:
            image = Image.new("RGB", icon.size, (50, 50, 50))
            image.paste(icon, (0, 0), icon)
        for width in (240, 360):
            key = f"{name}_{width}"
            pixels = np.array(image.convert("L").resize((width, width)))
            points, vectors = minimap.features(pixels)
            arrays[key] = points
            arrays[key + "_desc"] = vectors.astype(np.uint8)
    np.savez_compressed(Path(minimap.__file__).with_name("minimap_features.npz"), **arrays)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
