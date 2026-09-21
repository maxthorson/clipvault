# Real MLX full-timeline smoke test

Date: 2026-09-20

Control clip 1 (`ASTRONEER__2025-11-18__16-46-09.mp4`) was processed from the
external source drive without modifying it. The 58.83-second clip produced 118
ordered samples at 0.5-second intervals and 20 bounded vision calls.

## Measurements

- Initial v2 vision pass: 187.517 seconds, 8.461 GB peak process RSS, 8.236 GB
  MLX peak memory.
- Known-game v3 pass: 188.010 seconds, 6.890 GB peak process RSS, 7.424 GB MLX
  peak memory. Both are below the 36 GB stop threshold.
- A retry after a late embedding failure reused vision, transcript, and
  synthesis checkpoints and reached the embedding stage without repeating
  vision.
- After dependency-aware invalidation was added, rebuilding synthesis and the
  embedding from the saved v3 evidence completed in 0.071 seconds, excluding
  the 2.267-second provider load.

## Failures found and corrected

- `mlx-embedding-models` 0.0.11 called a tokenizer method removed by
  Transformers 5. A compatibility bridge is now covered by a regression test.
- Synthesis and embedding checkpoints originally failed to invalidate when the
  upstream vision prompt changed. Their checkpoint key now includes vision and
  transcription provenance.
- Byte-level model download events were too frequent. They are now throttled.
- Indexing gave no feedback during the long vision phase. Segment progress is
  now emitted to the SwiftUI status line.

## Quality result

The v2 prompt invented other game titles (`Fortnite`, `Subnautica`, and
`Robo Recall`) and promoted them to tags. The v3 prompt supplies the
filename-derived game as constrained context; its evidence identifies
`Astroneer` and no longer emits those substitute titles.

The v3 tag set remains too broad and does not yet conform to the controlled
taxonomy. It contains the verified `exploration` concept but misses the
verified `objective` event and includes many ungoverned visual nouns. This is
evidence for the planned decision-provider and taxonomy layer, not a reason to
accept raw vision tags. ASR output remains draft and cannot be scored as truth.

Decision: do not spend a five-hour run on all 100 clips yet. Run a small,
diverse calibration slice and implement controlled-tag scoring first; only then
freeze the prompt/provider configuration for the full baseline.

## Governed taxonomy calibration

`controlled-visual-v1` was applied to the saved evidence for controls 1–3
without rerunning MLX. Compared with the raw tag output, controlled micro recall
rose from 0.20 to 0.85, controlled micro precision reached 1.0, and the number
of ungoverned active tags fell from 86 to zero. Each assignment stores its tag
path, confidence, evidence, provider, and taxonomy version.

The remaining misses are mode labels (`solo` or `unknown`) that cannot safely be
inferred from the current visible evidence. They remain unassigned rather than
being guessed. The next unseen calibration clip is ordinal 4; it remains queued
because `/Volumes/LEXAR` was not mounted when continuation was attempted.
