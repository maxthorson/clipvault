# Clipvault evaluation corpus

The evaluation suite compares indexing and retrieval against reviewed local
clips. The source media, drive inventory, derived paths and raw speech are
private. The checked-in annotations and queries refer to the original control
ordinals. A newly generated selection needs its own aligned reviews and split.
Keep held-out clips separate from training and tuning.

## Authoritative files

- `source_manifest.csv`: local inventory and media metadata.
- `control_selection.csv`: local deterministic control membership.
- `full_review_observations.csv`: human-reviewed visual summaries, event tags,
  approximate timestamps, observed game, and filename mismatches.
- `control_annotations.csv`: assembled comparison table containing the visual
  truth plus explicitly draft ASR output. It is generated locally and ignored by
  Git because it can contain private voice chat.
- `benchmark_queries.csv`: initial retrieval checks and their relevant control
  ordinals.
- `CONTROL_SCHEMA.md`: tag vocabulary, review states, and scoring rules.
- `BASELINE_SMOKE.md`: first real-MLX full-timeline result, failures found, and
  the calibration decision taken before the 100-clip run.

## Rebuild

Run from the repository root in a separate checkout for a new evaluation set.
The first command replaces the local inventory, control selection and
`manifest_summary.json`. Git ignores these files because they contain private
recording details. Replace the example directory with your own source folder.

```bash
python3 tools/build_control_manifest.py "/path/to/evaluation-clips"
python3 tools/extract_control_assets.py
python3 tools/extract_full_timelines.py
python3 tools/build_full_overviews.py
python3 tools/transcribe_control_set.py
python3 tools/assemble_control_annotations.py
python3 tools/validate_control_corpus.py
```

The large frame, overview, audio, and raw-transcript artifacts are intentionally
local-only. Do not publish them without reviewing privacy and source-media rights.

## MVP comparison policy

Visual retrieval and tagging may be scored now against the 100 full-duration
visual reviews. Transcription word-error rate must wait until the candidate audio
is listened to and corrected by a person; model output cannot validate itself.
The hallucination rate on low-speech clips should be tracked as a separate MVP
failure metric.
