# Real MLX full-timeline smoke test

The early local run exercised end-to-end vision, transcript processing,
synthesis, embedding and retrieval. Individual filenames, timestamps and
per-recording measurements are excluded from this public summary.

## Failures found and corrected

- `mlx-embedding-models` 0.0.11 called a tokenizer method removed by
  Transformers 5. A compatibility bridge is now covered by a regression test.
- Synthesis and embedding checkpoints originally failed to invalidate when the
  upstream vision prompt changed. Their checkpoint key now includes vision and
  transcription provenance.
- Byte-level model download events were too frequent. They are now throttled.
- Indexing gave no feedback during the long vision phase. Segment progress is
  now emitted to the SwiftUI status line.

## Calibration follow-up

Free-form model tags proved inconsistent across clips. The follow-up used
controlled labels and reclassified saved evidence to avoid repeating expensive
vision inference. Unsupported labels stay empty. See the
[calibration notes](../docs/COUNCIL_CALIBRATION.md) for the subsequent work.
