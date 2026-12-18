"""First-person signals only. Never count the other team's feed changes."""
from __future__ import annotations

from functools import lru_cache


@lru_cache(maxsize=1)
def _rings():
    import numpy as np
    y, x = np.ogrid[-85:85, -85:85]
    d = np.sqrt(x*x + y*y)
    return [np.flatnonzero((d >= r) & (d < r + 4)) for r in range(43, 80, 2)]


def valorant(image):
    """Read local portrait trim, not team membership. Pair kills with a medal."""
    import numpy as np
    panel = np.asarray(image.crop((1300, 90, 1910, 290)), dtype=np.int16)
    kill_rows = death_rows = 0
    for i in range(5):
        y = 6 + 39*i
        row = panel[y:y+33]
        r, g, b = row.transpose(2, 0, 1)
        red = (r-g > 55) & (r-b > 45) & (r > 139) & (abs(g-b) < 50)
        teal = (g-r > 39) & (b-r > 28) & (g > 128) & (abs(g-b) < 52)
        if min(red.sum(), teal.sum()) < 400 or (row.min(axis=2) > 210).sum() < 180:
            continue
        gold = (r > 183) & (g > 160) & (r-b > 45) & (g-b > 42) & (abs(r-g) < 38)
        if gold[:, 593:605].sum(axis=0).max() >= 24 and gold[:, 593:605].sum() >= 105:
            death_rows += 1
        elif red[:, 510:550].mean() > .3 and gold[:, :380].sum(axis=0).max() >= 24:
            kill_rows += 1
    # Suppress the medal of a different player while spectating.
    patch = np.asarray(image.crop((875, 774, 1045, 944))).min(axis=2).ravel() > 188
    medal = bool(kill_rows and any(patch[ring].mean() >= .16 for ring in _rings()))
    return {"kills": kill_rows, "deaths": death_rows, "medal": medal}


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
