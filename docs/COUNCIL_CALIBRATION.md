# Decision Council Calibration

Last updated: 2026-09-21

## Decision

Keep `controlled-visual-v1` as the active searchable taxonomy and keep the local
model council in shadow mode. The current off-the-shelf council does not meet
the keyword baseline's quality on the four processed development controls.
Do not consume ordinals 5–10 as validation examples until a materially improved
configuration has been frozen.

## Development result

The saved evidence for controls 1–4 contains 25 expected controlled tags. These
experiments reuse that evidence; they do not read or modify source clips.

| Variant | Change | Configured precision | Configured recall | Best observed agreement |
| --- | --- | ---: | ---: | --- |
| v1 | General Laya, original evidence/questions | 1.00 | 0.08 | P 0.70 / R 0.28 at 0.60 |
| v2 | General Laya, bounded evidence, typed exclusive families, all candidates | 1.00 | 0.04 | P 0.86 / R 0.24 at 0.50 |
| v3 | Specialized typed-decisions Laya checkpoint | 0.00 | 0.00 | P 1.00 / R 0.12 at 0.60 |

The active keyword baseline across the same controls remains substantially
better: precision 0.95 and recall 0.76. Threshold reduction creates too many
false positives, while strict agreement loses too much recall. A hybrid that
requires either classifier to validate keyword tags also reduces recall.

The v2 runtime shape is retained for further shadow experiments because its
input is bounded, exclusive families use typed choices, and every candidate's
raw score is auditable. The general `aac6fef/laya-mlx` checkpoint remains the
configured primary; the specialized checkpoint is rejected for the current
task. No threshold from this four-clip sample is promoted to production.

Machine-readable results are in `evaluation/council_calibration_v1.json`,
`evaluation/council_calibration_v2.json`, and
`evaluation/council_calibration_v3.json`.

## Next experiment

When the clip drive is available, build a larger labeled development split
without touching the reserved validation clips, then evaluate whether a
task-specific classifier or fine-tuned Laya model can improve recall while
holding precision at or above the active baseline. Freeze the model, prompt,
candidate policy, and thresholds before running ordinals 5–10 exactly once as
an unseen validation set.

Use `tools/evaluate_decision_council.py` to capture per-provider raw scores and
threshold sweeps from already-saved evidence. Calibration reports may be
committed; media, extracted frames, transcripts, databases, and model weights
must remain local and ignored.
