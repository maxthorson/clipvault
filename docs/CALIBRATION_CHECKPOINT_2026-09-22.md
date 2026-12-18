# Calibration checkpoint — 2026-09-22

## Development split

- Real pipeline completed controls 1–4 and 11–20: 14 clips total.
- Controls 5–10 remain untouched as the reserved validation split.
- All 14 completed jobs identified the reviewed game correctly.
- Source clips on the source drive were read only. Generated artifacts remain in
  the ignored `evaluation/baseline_runs/` directory.

## Active deterministic taxonomy

The original four-clip result did not generalize. On the 14-clip development
set, `controlled-visual-v1` scored 0.66 micro precision and 0.54 micro recall
with 29 false-positive controlled tags and no uncontrolled tags.

`controlled-visual-v2` keeps the existing vision evidence and makes two narrow
changes:

1. Event assignments normally require evidence from the action description or
   readable on-screen text. Dialogue and objectives retain limited UI/state
   evidence fields because those concepts are not always actions.
2. The generic literal `loss` trigger is removed; explicit `defeat` and
   `you lose` remain.

Reclassifying the same saved v3 evidence produced 57 true positives, 14 false
positives, and 48 false negatives: 0.80 precision, 0.54 recall, and 0.65 F1.
This is a development result, not a validation result or promotion gate.

## Council result

The v2 Laya/GLiClass/BGE shadow council remains unsuitable for active tags.
Across the 14 development clips and 105 expected tags, the configured council
accepted one correct tag and no false positives (0.01 recall). At a 0.5 common
threshold, agreement reached 0.71 precision and 0.19 recall. Neither setting
outperformed the deterministic baseline.

## Rejected structured-vision experiment

A structured perspective/mode prompt was tested on development controls only.
DayZ was classified correctly, but Qwen repeatedly described Fortnite's visible
third-person aiming view as first-person and inferred multiplayer modes without
enough evidence. A conservative consensus safely abstained but still failed to
recover third-person, while the larger prompt degraded unrelated visual tags.

The experiment was rolled back. The active vision prompt remains
`clip-evidence-v3-known-game`. Perspective and mode need a separate calibrated
classifier or a more focused vision strategy rather than extra fields in the
main evidence prompt.

## Performance finding

Controls 11–20 took 3,796.7 seconds in total, averaging 379.7 seconds per
approximately one-minute clip. Individual clips ranged from 181.5 to 580.7
seconds. Peak MLX allocation remained below 9.3 GB, safely under the 36 GB gate,
but throughput is not acceptable for indexing the full 614-clip drive: a simple
linear estimate is roughly 65 hours.

## Next step

Do not consume controls 5–10 yet. First:

1. Preserve `controlled-visual-v2` as the precision improvement and add a
   focused perspective/mode evaluation path that can abstain.
2. Profile vision generation by segment and test throughput improvements that
   still inspect the complete timeline; do not return to six-frame spot checks.
3. Expand the development set across more games only after reducing the cost of
   each run, then freeze the prompt, taxonomy, and thresholds before evaluating
   controls 5–10 exactly once.
