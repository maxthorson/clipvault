# ClipVault evaluation corpus

This directory is the local source of truth for comparing the Apple Silicon MVP
against the clips on `/Volumes/LEXAR`. The source drive was read only; no source
clip was changed.

## Corpus snapshot

- Source inventory: 614 MP4 files, 42,990,419,190 bytes, 35,982.594 seconds
  (about 10 hours), with no `ffprobe` failures.
- Control set: 100 deterministic, filename-stratified clips spanning all 29
  filename-derived game groups; total duration is about 1.62 hours.
- Visual review: all 100 clips reviewed from start to finish using chronological
  frames every 0.5 seconds (11,636 reviewed timeline frames). This covers the
  entire duration but is not frame-perfect inspection of every encoded frame.
- Audio: all 100 full audio tracks were processed by
  `mlx-community/whisper-large-v3-turbo`. Output is draft only. A repetition and
  compression check flags 53/100 as suspected hallucinations and the other
  47/100 as candidates needing independent audio review.
- Filename mismatches: five control clips show a game or interface inconsistent
  with the filename-derived label. Both labels are retained.

## Authoritative files

- `source_manifest.csv`: immutable inventory and media metadata for all 614 clips.
- `control_selection.csv`: deterministic membership of the 100-clip control set.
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

```bash
python3 tools/build_control_manifest.py /Volumes/LEXAR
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
