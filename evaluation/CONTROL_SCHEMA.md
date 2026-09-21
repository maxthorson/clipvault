# ClipVault Control Corpus Schema

This corpus is an evaluation set, not ClipVault output. Source clips remain
unchanged on `/Volumes/LEXAR`. Each annotation must be traceable to visible or
audible evidence and carries a review state.

## Review states

- `draft`: generated from filenames, media metadata, or automated transcription.
- `verified`: a reviewer confirmed the full-duration visual timeline and audio.
- `verified-full-duration-timeline-0.5s`: a reviewer inspected chronological
  frames spanning the entire clip at 0.5-second intervals. This is not a claim
  that every encoded frame was inspected.
- `uncertain`: evidence is ambiguous; do not score the field as a hard failure.

## Controlled tag families

- `gameplay`: `combat`, `exploration`, `driving`, `building`, `platforming`,
  `puzzle`, `card-game`, `social-deduction`, `menu`, `loading`, `desktop`.
- `perspective`: `first-person`, `third-person`, `top-down`, `side-view`,
  `cockpit`, `desktop-ui`, `unknown`.
- `mode`: `solo`, `co-op`, `team-pvp`, `free-for-all`, `spectating`, `unknown`.
- `event`: `combat`, `exploration`, `driving`, `platforming`, `kill`, `death`, `assist`, `win`,
  `loss`, `round-start`, `round-end`, `objective`, `vehicle-crash`, `jump`,
  `fall`, `construction`, `discovery`,
  `dialogue`, `inventory`, `scoreboard`, `character-select`, `menu`, `loading`,
  `respawn`, `none-observed`.
- `setting`: `indoor`, `outdoor`, `urban`, `natural`, `space`, `race-track`,
  `arena`, `menu-screen`, `desktop`, `unknown`.
- `audio`: `speech`, `multiple-speakers`, `music`, `game-sfx`, `silence`,
  `unclear-speech`.

Tags must use these spellings. Multiple tags are pipe-separated. Six-frame
contact sheets are navigation aids only and cannot establish ground truth. Do not infer a
kill, win, named character, location, or speaker identity unless the evidence
shows it. Transcriptions preserve spoken wording, omit non-speech sounds, use
`[inaudible]` for unclear segments, and must not invent punctuation-sensitive
meaning. Empty speech is represented by an empty transcript plus `speech=false`.

Automated transcripts must stay `draft`. `suspected-hallucination` marks strong
repetition/compression warning signs; `candidate-needs-audio-review` is still
not gold text. Visual review cannot verify spoken wording.

## Scoring

- Retrieval: a query is successful when a `verified` relevant clip appears in
  the top five. Visual relevance requires full-duration review.
- Tags: micro precision/recall over verified controlled tags; uncertain fields
  are excluded.
- Speech: normalized word error rate over verified transcript text.
- Game: exact match after converting filename hyphens to spaces and case-folding.
