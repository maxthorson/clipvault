# Clipvault performance plan

Status: active development plan, 2026-09-22.

The optimization target is the complete local indexing pipeline on the M5 Pro
reference machine. Every 0.5-second timeline sample must still be inspected;
speedups may remove redundant expensive inference, but may not return to sparse
six-frame spot sampling. Controls 5–10 remain untouched until the configuration
is frozen.

## Chunk 1 — measurement

- Benchmark frame extraction and every vision segment independently.
- Record model load time, output size, median/tail segment latency, failures,
  total clip latency, and controlled-tag differences.
- Use development controls only and change one major variable at a time.

Exit: a reproducible report explains where a one-minute clip spends its time.

Result: complete for the initial control. `tools/benchmark_vision.py` records
extraction, load, segment latency, generation tokens, retries, and tag deltas.
Frame extraction takes about one second; MLX vision dominates clip latency.

## Chunk 2 — bound generation

- Find the smallest output-token limit that consistently returns valid compact
  evidence without reducing development-set tag quality.
- Treat malformed or truncated JSON as an abstention and measure its frequency.
- Include generation settings in provider provenance so caches remain correct.

Exit: output generation is bounded and quality is no worse than the current
development baseline.

Result: initial pass complete. Production generation is capped at 320 tokens.
The compact OCR-safe prompt reduced retries from five to zero on control 12,
while preserving 5 true positives and 0 false positives. Complete-prefix JSON
recovery prevents a repeated final field from discarding earlier evidence.

## Chunk 3 — reduce model calls

- Benchmark larger chronological groups, starting with 12 and 18 frames versus
  the current six-frame groups.
- Preserve frame order, the 0.5-second sampling interval, and the 36 GB memory
  ceiling.
- Reject a group size if small events disappear or malformed output increases.

Exit: select the fastest chunk size that passes quality and memory gates.

Result: six frames remains the selected size. Twelve-frame prefill took 37.3
seconds for its first segment, versus roughly 8–11 seconds for normal six-frame
segments. Four-frame groups projected slower because of the extra calls. The
winning compact six-frame run completed vision in 210.3 seconds, down from
297.8 seconds (29% faster), with identical controlled-tag results.

Frame width is now part of checkpoint provenance and 640 pixels is the selected
production default. On control 12 it cut vision from 210.3 to 90.2 seconds and
improved the tag result from 5 to 6 true positives with no false positives. Four
additional games completed at 63–86 seconds with no retries. On the most
detail-sensitive clip, DayZ, 640 and 1280 produced the same tags while 1280 took
203.3 seconds versus 75.4 seconds. A 960-wide compromise cost 129.5 seconds and
added both `inventory` and a false `combat` tag, so it was not clearly better.

Follow-up resolution result: 512 pixels is the new production default. Across
eight development clips spanning Fortnite, Forza, Gamble With Your Friends,
Marvel Rivals, Minecraft, Overwatch, Roblox, and Valorant, mean vision time fell
from 76.1 to 59.5 seconds (21.8% faster). All 160 segments parsed on the first
attempt. Aggregate controlled-tag results improved from 33 true positives, 15
false positives, and 26 misses at 640 pixels to 46 true positives, 13 false
positives, and 13 misses at 512 pixels. The historical 640-pixel frozen configs
remain unchanged so their recorded validation results stay reproducible.

## Chunk 4 — segment-level resume

- Persist each completed vision segment with its frame range, model identity,
  generation settings, prompt version, and source fingerprint.
- On retry, re-extract inexpensive frames but reuse every matching completed
  segment. Never repeat successful expensive inference.
- Garbage-collect obsolete segment checkpoints only after a replacement full
  vision artifact is safely committed.

Exit: an injected mid-vision failure resumes after the last completed segment.

Result: complete. Segment artifacts are committed immediately and matched on
source fingerprint, provider identity, prompt, filename-derived game context,
chunk size, and sample interval. An injected segment-2 interruption resumes
with segment 1 cached and calls the provider only for segments 2 and 3.

## Chunk 5 — redundant-frame efficiency

- Compute a cheap visual-change fingerprint for every sampled frame.
- Collapse only consecutive near-identical samples into runs while retaining
  their complete timestamp coverage.
- Send representative frames plus run timing to the model; use stricter behavior
  around scene changes, UI changes, and short events.

Exit: every sample is inspected, fewer frames require expensive VLM inference,
and labeled short events remain detectable.

Measurement: across 1,657 samples from all 14 development clips, conservative
near-duplicate thresholds would remove 2.7% (strict) to 7.4% (moderate) of
frames; most savings come from static Among Us and DayZ stretches. This is a
smaller and riskier lever than resolution, so production collapsing remains off
until a targeted short-event quality comparison is complete.

## Chunk 6 — lifecycle and downstream work

- Keep heavy models loaded for a batch but release them predictably afterward.
- Avoid re-running transcription, taxonomy, synthesis, or embedding when their
  exact upstream inputs and versions are unchanged.
- Measure initial indexing separately from incremental one-clip indexing.

Exit: no redundant stage work and no unbounded memory growth over a soak run.

Result: initial end-to-end check complete. A cold optimized control-12 run took
91.5 seconds including vision, transcription, taxonomy, synthesis, and
embedding, down from roughly 311.6 seconds before optimization (about 71%
faster). MLX peak memory was 8.24 GB. Re-running the completed clip took 0.012
seconds of clip work and skipped vision, transcription, and synthesis; provider
startup was about three seconds and is amortized by the long-lived server.

Five-clip soak result: pass. The cold batch processed 594 timeline samples in
100 first-pass vision segments with no failures. Mean end-to-end time was 86.9
seconds (median 83.2, range 77.3–100.6). MLX active memory was exactly 7.393 GB
after both the first and fifth clips; peak MLX memory reached 8.381 GB and peak
RSS reached 8.475 GB, with no evidence of per-clip model-memory growth.

The soak exposed and fixed two lifecycle costs. SQLite context blocks now close
their connections after commit or rollback instead of leaving handles for
garbage collection. MLX vision, embedding, Laya, and GLiClass providers now load
their models only on first inference. A five-clip cached batch averaged 0.025
seconds per clip, allocated zero MLX bytes, and peaked near 73 MB RSS; before
lazy loading, the same cached work allocated 5.64 GB of MLX memory. Active and
shadow taxonomy artifacts also use upstream-aware checkpoints, so a late retry
does not rerun the council, while changes to the evidence, game context, model,
or taxonomy definition still invalidate synthesis and embeddings.

Stage telemetry on a fresh 58-second clip measured 74.2 seconds end to end:
67.4 seconds vision, 4.8 transcription, 1.5 media extraction, 0.35 embedding,
0.04 probing, and 0.002 synthesis. Its immediate repeat completed in 0.037
seconds with zero MLX allocation. Vision therefore accounts for about 91% of
remaining cold-run latency and is the only material throughput target.

## Chunk 7 — freeze and validate

- Re-run the 14-clip development comparison and several additional development
  games outside the reserved holdout.
- Freeze sample policy, chunk size, token bound, prompts, model revisions, and
  taxonomy thresholds.
- Run controls 5–10 exactly once, then proceed to the 100-clip soak only if the
  frozen configuration passes quality, memory, restart, and throughput gates.

Exit: measured throughput is practical for the drive and validation quality does
not regress.

Development result: pass and frozen in
`evaluation/FROZEN_MVP_CONFIG_2026-09-22.json`. All 280 vision segments across
the 14 development clips completed without a retry. Mean vision time was 81.7
seconds per clip. Precision improved from 0.806 to 0.826, recall moved from
0.552 to 0.543, and F1 remained effectively unchanged (0.65537 to 0.65517).
The projected 614-clip end-to-end runtime is about 15.6 hours before additional
soak-run effects. Controls 5–10 were still untouched when the configuration was
frozen.

Holdout result: fail on taxonomy generalization, despite healthy performance.
All 120 segments completed without a retry at a mean 86.5 seconds of vision per
clip, but controlled-tag precision was 0.667, recall 0.318, and F1 0.431. The
largest gaps were generic mode, perspective, and event families on previously
unrepresented games. Controls 5–10 are now consumed and must not be used as an
unseen gate again. Broaden development coverage using other clips, then select
and lock a new holdout before another validation attempt.

Taxonomy recovery: `validation-split-v2` expands development to 86 annotated
clips and locks eight new game-stratified holdout clips before evaluation.
Versioned game profiles include only tags present in every development example
for a title; single-example profiles use lower confidence and have unseen
same-title clips in the new holdout where available. Conservative event aliases
raised the 86-summary proxy to 0.968 precision, 0.736 recall, and 0.836 F1. On a
diverse 12-clip real-MLX subset, saved-evidence reclassification reached 0.750
precision, 0.759 recall, and 0.754 F1 with no additional inference. This second
configuration is frozen in `evaluation/FROZEN_MVP_CONFIG_V2_2026-09-22.json`.

Second holdout result: pass. All 160 segments across eight game-stratified
holdout clips completed on the first attempt at a mean 69.8 seconds per clip.
Controlled-tag precision was 0.683, recall 0.741, and F1 0.711, an absolute F1
gap of 0.044 from the diverse development subset. The one-example Minecraft,
PEAK, and Roblox profiles were tested on unseen same-title clips; Minecraft and
PEAK generalized strongly, while Roblox remains the largest precision target.
