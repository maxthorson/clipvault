"""Match minimap geometry using scale- and rotation-invariant reference features."""
from __future__ import annotations

from collections import Counter
from functools import lru_cache
from pathlib import Path


def features(gray):
    import cv2
    import numpy as np

    extractor = cv2.SIFT_create(contrastThreshold=.015, edgeThreshold=14, sigma=1.2)
    points, descriptors = extractor.detectAndCompute(gray, None)
    return np.array([p.pt for p in points], np.float32), descriptors


@lru_cache(maxsize=1)
def references():
    import numpy as np

    with np.load(Path(__file__).with_name("minimap_features.npz"), allow_pickle=False) as data:
        return [(name.split("_")[0], data[name], data[name + "_desc"].astype(np.float32))
                for name in data.files if not name.endswith("_desc")]


def match(image):
    import cv2
    import numpy as np

    points, query = features(np.array(image.crop((0, 28, 372, 370)).convert("L")))
    if query is None or len(query) < 12:
        return ""
    scores = Counter()
    matcher = cv2.BFMatcher()
    for name, ref, desc in references():
        # Reject ambiguous patches and require one consistent rotation/scale.
        pairs = [(a.queryIdx, a.trainIdx) for a,b in matcher.knnMatch(desc, query, k=2)
                 if a.distance < .83 * b.distance]
        if len(pairs) < 12:
            continue
        src, dst = np.array(pairs).T
        transform, mask = cv2.estimateAffinePartial2D(ref[src], points[dst], ransacReprojThreshold=3)
        if transform is None or not .35 < np.linalg.norm(transform[0, :2]) < 2:
            continue
        hits = points[dst[mask.ravel() > 0]]
        if len(hits) < 12 or hits.std(axis=0).min() < 14:
            continue
        cells = len(np.unique((hits / 7).astype(int), axis=0))
        scores[name] = max(scores[name], cells)
    top = scores.most_common(2)
    if top and top[0][1] >= 12 and (len(top) == 1 or top[0][1] >= 2 * top[1][1]):
        return top[0][0]
    return ""


def consensus(samples):
    votes = Counter(s["minimap"] for s in samples if s.get("minimap"))
    best = votes.most_common()
    if len(best) == 1 and best[0][1] >= 2:
        return best[0][0]
    return ""
