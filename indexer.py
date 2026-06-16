"""
indexer.py
Two-pass indexing pipeline:
  Pass 1 (Vision): extract frames → LLaVA analysis  (GPU via Ollama, LLaVA stays loaded)
  Pass 2 (Audio):  extract audio  → Whisper transcription (GPU via Python, Whisper stays loaded)
  Pass 3 (Embed):  combine data   → semantic embedding (CPU)

LLaVA is unloaded before Whisper loads to avoid VRAM collision on 12GB cards.
"""

import os
import json
import subprocess
import shutil
import threading
from pathlib import Path

import database as db
import ai_analyzer as ai
import game_knowledge as gk

SKIP_FOLDERS = {"thumbs", "thumbnail", "thumbnails", ".recycle", "$recycle.bin", "system volume information"}
FRAME_COUNT  = 6          # frames to extract and analyze per clip
FRAME_TIMES  = [0.10, 0.22, 0.38, 0.55, 0.72, 0.90]  # positions as % of duration


# ── FFmpeg helpers ────────────────────────────────────────────────────────────

def get_duration(filepath: str) -> float:
    try:
        out = subprocess.check_output([
            "ffprobe", "-v", "quiet", "-print_format", "json",
            "-show_format", str(filepath)
        ], timeout=30, stderr=subprocess.DEVNULL)
        data = json.loads(out)
        return float(data.get("format", {}).get("duration", 0))
    except Exception:
        return 0.0


def extract_frame(video: str, output: str, seek_sec: float) -> bool:
    try:
        subprocess.run([
            "ffmpeg", "-ss", str(seek_sec), "-i", video,
            "-frames:v", "1", "-q:v", "2", "-vf", "scale=1280:-1",
            output, "-y", "-loglevel", "quiet"
        ], timeout=60, check=True)
        return Path(output).exists()
    except Exception:
        return False


def extract_thumbnail(video: str, output: str, seek_sec: float) -> bool:
    try:
        subprocess.run([
            "ffmpeg", "-ss", str(seek_sec), "-i", video,
            "-frames:v", "1", "-q:v", "3", "-vf", "scale=320:-1",
            output, "-y", "-loglevel", "quiet"
        ], timeout=60, check=True)
        return Path(output).exists()
    except Exception:
        return False


def extract_audio(video: str, output: str) -> bool:
    """Extract the FIRST audio track only — kept for single-track fallback."""
    try:
        subprocess.run([
            "ffmpeg", "-i", video, "-vn",
            "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1",
            output, "-y", "-loglevel", "quiet"
        ], timeout=120, check=True)
        return Path(output).exists()
    except Exception:
        return False


def get_audio_stream_count(filepath: str) -> int:
    """
    Detect how many separate audio streams exist in the container.
    SteelSeries GG / Moments clips often store 3 tracks: game audio,
    microphone, and Discord/voice chat as independent streams within
    the same MP4 — most video players only play the first one by default.
    """
    try:
        out = subprocess.check_output([
            "ffprobe", "-v", "quiet", "-print_format", "json",
            "-show_streams", "-select_streams", "a", str(filepath)
        ], timeout=30, stderr=subprocess.DEVNULL)
        data = json.loads(out)
        return len(data.get("streams", []))
    except Exception:
        return 0


def extract_audio_track(video: str, output: str, track_index: int) -> bool:
    """
    Extract one specific audio stream by index (0-based) from a
    multi-track container. Uses -map 0:a:N to select the exact stream,
    same approach DaVinci Resolve uses internally to show tracks separately.
    """
    try:
        subprocess.run([
            "ffmpeg", "-i", video,
            "-map", f"0:a:{track_index}",
            "-vn", "-acodec", "pcm_s16le", "-ar", "16000", "-ac", "1",
            output, "-y", "-loglevel", "quiet"
        ], timeout=120, check=True)
        return Path(output).exists()
    except Exception:
        return False


def extract_all_audio_tracks(video: str, fhash: str) -> list:
    """
    Extract every audio stream in the file to its own temp WAV.
    Returns a list of file paths (one per track), in stream order.
    Falls back to single-track extraction if stream detection fails.
    """
    count = get_audio_stream_count(video)

    if count <= 1:
        # Single track (or detection failed) — use the simple path
        single_path = str(db.TEMP_DIR / f"{fhash}_audio.wav")
        if extract_audio(video, single_path):
            return [single_path]
        return []

    paths = []
    for i in range(count):
        track_path = str(db.TEMP_DIR / f"{fhash}_track{i}.wav")
        if extract_audio_track(video, track_path, i):
            paths.append(track_path)
    return paths


def merge_track_transcripts(transcripts: list) -> str:
    """
    Combine transcripts from multiple audio tracks into one searchable string.
    Skips empty/failed transcriptions and removes exact duplicate lines that
    can occur when one track is a mixed-down copy of another.
    """
    cleaned = []
    seen = set()
    for t in transcripts:
        if not t or t.startswith("["):   # skip error placeholders like "[transcription error...]"
            continue
        t = t.strip()
        if not t:
            continue
        key = t.lower()
        if key not in seen:
            seen.add(key)
            cleaned.append(t)
    return " | ".join(cleaned)


# ── File scanning ─────────────────────────────────────────────────────────────

def find_clips(directory: str) -> list:
    """Return list of .mp4 file paths, skipping excluded folders."""
    clips = []
    for root, dirs, files in os.walk(directory):
        # Skip excluded folders in-place (modifies dirs so os.walk won't recurse)
        dirs[:] = [
            d for d in dirs
            if d.lower() not in SKIP_FOLDERS
        ]
        for f in files:
            if f.lower().endswith(".mp4"):
                clips.append(os.path.join(root, f))
    return clips


def find_new_clips(directory: str) -> list:
    """Return only clips not yet fully indexed."""
    all_clips = find_clips(directory)
    new = []
    for filepath in all_clips:
        fhash = db.compute_hash(filepath)
        if not db.is_indexed(fhash):
            new.append(filepath)
    return new


# ── Debug mode: single-clip full pipeline test ────────────────────────────────

def run_debug_single_clip(
    filepath:        str,
    whisper_model:   str,
    ollama_model:    str,
    on_log:          callable,           # on_log(message, level)
    cancel_event:    threading.Event,
    save_to_library: bool = False,
) -> dict:
    """
    DEBUG MODE — runs exactly one clip through the entire pipeline with
    maximum verbosity, regardless of whether it's already indexed.

    Use this to verify vision analysis, multi-audio-track detection,
    transcription, and tag synthesis are all working correctly before
    committing to a multi-hour full library run.

    By default this does NOT touch your library database — pass
    save_to_library=True to also persist the result so it shows up
    in Browse/Search.

    Returns a dict with every intermediate value produced, for inspection.
    """
    result = {
        "filename":          Path(filepath).name,
        "filepath":          filepath,
        "duration":          0.0,
        "audio_track_count": 0,
        "frames":            [],   # [{index, pct, seek_sec, raw_response, parsed}]
        "audio_tracks":      [],   # [{index, transcript}]
        "merged_transcript": "",
        "synthesized":       {},
        "embedding_dims":    0,
        "saved_to_library":  False,
        "errors":            [],
    }

    try:
        on_log(f"━━━━━━━━━━ DEBUG RUN: {result['filename']} ━━━━━━━━━━", "info")

        # ── Pre-flight ──────────────────────────────────────────────────────
        ffmpeg_ok, ffmpeg_msg = ai.check_ffmpeg()
        on_log(f"ffmpeg check: {ffmpeg_msg}", "ok" if ffmpeg_ok else "err")
        ollama_ok, ollama_msg = ai.check_ollama()
        on_log(f"ollama check: {ollama_msg}", "ok" if ollama_ok else "err")
        if not ffmpeg_ok or not ollama_ok:
            result["errors"].append("Pre-flight check failed — fix this before continuing")
            on_log("✗ Aborting debug run — fix the above issue first", "err")
            return result

        if not Path(filepath).exists():
            on_log(f"✗ File not found: {filepath}", "err")
            result["errors"].append("File not found")
            return result

        fhash = "DEBUG_" + db.compute_hash(filepath)
        on_log(f"File hash: {fhash}", "info")

        # ── Filename parsing ───────────────────────────────────────────────
        meta = gk.parse_filename(result["filename"])
        on_log("── Filename parsing ──", "info")
        on_log(f"  Game detected from filename: {meta['game']}", "ok" if meta["game"] != "Unknown" else "warn")
        on_log(f"  Date: {meta['display_date'] or '(none found)'}   Time: {meta['display_time'] or '(none found)'}", "info")

        # ── Duration ────────────────────────────────────────────────────────
        duration = get_duration(filepath)
        result["duration"] = duration
        if duration > 0:
            on_log(f"Duration: {duration:.1f}s ({int(duration//60)}:{int(duration%60):02d})", "ok")
        else:
            on_log("⚠ Could not read duration — frame timing will use fallback offsets", "warn")

        # ── Audio track detection ──────────────────────────────────────────
        on_log("── Audio track detection ──", "info")
        track_count = get_audio_stream_count(filepath)
        result["audio_track_count"] = track_count
        on_log(f"Container reports {track_count} audio stream(s)", "ok" if track_count > 0 else "warn")

        track_paths = extract_all_audio_tracks(filepath, fhash)
        on_log(f"Extracted {len(track_paths)} playable audio track file(s)", "info")

        # ── Vision pass: 6 frames ──────────────────────────────────────────
        on_log("── Vision analysis (LLaVA) ──", "info")
        for fi, pct in enumerate(FRAME_TIMES):
            if cancel_event.is_set():
                on_log("Cancelled by user", "warn")
                break

            seek = duration * pct if duration > 0 else fi * 5
            frame_path = str(db.TEMP_DIR / f"{fhash}_frame{fi}.jpg")
            ok = extract_frame(filepath, frame_path, seek)

            if not ok:
                on_log(f"  Frame {fi+1}/6 ({int(pct*100)}% • {seek:.1f}s): extraction FAILED", "err")
                result["frames"].append({
                    "index": fi + 1, "pct": pct, "seek_sec": seek,
                    "raw_response": "", "parsed": {"error": "frame extraction failed"},
                })
                continue

            on_log(f"  Frame {fi+1}/6 ({int(pct*100)}% • {seek:.1f}s) → sending to LLaVA ({ollama_model})...", "info")
            prompt   = gk.get_llava_prompt(meta["game"], fi + 1, len(FRAME_TIMES))
            raw_analysis = ai.analyze_frame(frame_path, prompt, ollama_model)
            analysis = gk.sanitize_frame_analysis(raw_analysis)

            if "error" in analysis:
                on_log(f"    ✗ LLaVA error: {analysis['error']}", "err")
            else:
                on_log(f"    ✓ game={analysis.get('game','')!r}  action={analysis.get('action','')!r}  character={analysis.get('character','')!r}", "ok")
                on_log(f"      scene: {analysis.get('scene','')}", "info")
                on_log(f"      onscreen_text: {analysis.get('onscreen_text','')}", "info")
                on_log(f"      notable: {analysis.get('notable','')}", "info")
                on_log(f"      tags: {analysis.get('tags','')}", "info")

            result["frames"].append({
                "index": fi + 1, "pct": pct, "seek_sec": seek,
                "raw_response": raw_analysis.get("raw", ""), "parsed": analysis,
            })

            try:
                os.remove(frame_path)
            except Exception:
                pass

        # ── Audio pass: transcribe every track ───────────────────────────────
        on_log("── Audio transcription (Whisper) ──", "info")
        track_transcripts = []
        for ti, track_path in enumerate(track_paths):
            if cancel_event.is_set():
                break
            on_log(f"  Track {ti+1}/{len(track_paths)}: loading Whisper ({whisper_model}) and transcribing...", "info")
            text = ai.transcribe(track_path, whisper_model)
            track_transcripts.append(text)

            if not text:
                on_log(f"    → (empty — no speech detected on this track)", "warn")
            elif text.startswith("["):
                on_log(f"    ✗ {text}", "err")
            else:
                preview = text[:200] + ("..." if len(text) > 200 else "")
                on_log(f'    → "{preview}"', "ok")

            result["audio_tracks"].append({"index": ti, "transcript": text})
            try:
                os.remove(track_path)
            except Exception:
                pass

        merged = merge_track_transcripts(track_transcripts)
        result["merged_transcript"] = merged
        on_log(f"── Merged transcript across all tracks ({len(merged)} chars) ──", "info")
        on_log(merged if merged else "(no speech detected on any track)", "info")

        # ── Synthesis ───────────────────────────────────────────────────────
        on_log("── Tag & summary synthesis ──", "info")
        frame_analyses = [f["parsed"] for f in result["frames"] if "error" not in f["parsed"]]
        synthesized = gk.build_clip_summary(frame_analyses, merged, meta)
        result["synthesized"] = synthesized

        resolved_game = synthesized.get("game", meta["game"])
        on_log(f"Resolved game (filename + LLaVA vote): {resolved_game}", "ok")
        tag_list = [t.strip() for t in synthesized["all_tags"].split(",") if t.strip()]
        on_log(f"Final tag count: {len(tag_list)}", "info")
        on_log(f"Tags: {synthesized['all_tags']}", "info")
        on_log(f"Characters detected: {synthesized['characters'] or '(none)'}", "info")
        on_log(f"Locations detected: {synthesized['locations'] or '(none)'}", "info")
        on_log(f"Notable moments: {synthesized['notable'] or '(none flagged)'}", "info")
        on_log(f"Summary used for semantic search:", "info")
        on_log(f"  {synthesized['summary']}", "info")

        # ── Embedding ───────────────────────────────────────────────────────
        on_log("── Semantic embedding generation ──", "info")
        embedding = None
        try:
            embedding = ai.get_embedding(synthesized["summary"])
            result["embedding_dims"] = len(embedding)
            on_log(f"✓ Embedding generated successfully: {len(embedding)} dimensions", "ok")
        except Exception as e:
            on_log(f"✗ Embedding generation failed: {e}", "err")

        # ── Optional save to library ───────────────────────────────────────
        if save_to_library:
            on_log("── Saving to library ──", "info")
            real_hash = db.compute_hash(filepath)  # use real hash, not DEBUG_-prefixed
            thumb_out = str(db.THUMB_DIR / f"{real_hash}.jpg")
            extract_thumbnail(filepath, thumb_out, duration * 0.3 if duration > 0 else 5)

            db.insert_clip_vision({
                "file_hash":      real_hash,
                "filename":       result["filename"],
                "filepath":       filepath,
                "game":           resolved_game,
                "clip_date":      meta["date_str"],
                "clip_time":      meta["time_str"],
                "display_date":   meta["display_date"],
                "display_time":   meta["display_time"],
                "duration":       duration,
                "frame_analyses": json.dumps([f["parsed"] for f in result["frames"]]),
                "all_tags":       synthesized["all_tags"],
                "summary":        synthesized["summary"],
                "onscreen_text":  synthesized["onscreen_text"],
                "characters":     synthesized["characters"],
                "locations":      synthesized["locations"],
                "actions":        synthesized["actions"],
                "notable":        synthesized["notable"],
                "thumbnail_path": thumb_out if Path(thumb_out).exists() else "",
            })
            db.update_clip_complete(real_hash, merged, synthesized["all_tags"], synthesized["summary"], embedding)
            result["saved_to_library"] = True
            on_log("✓ Saved — this clip now appears in Browse and Search", "ok")
        else:
            on_log("Not saved to library (debug-only run — nothing was written to your database)", "info")

        on_log("━━━━━━━━━━ DEBUG RUN COMPLETE ━━━━━━━━━━", "ok")

    except Exception as e:
        on_log(f"FATAL ERROR: {e}", "err")
        result["errors"].append(str(e))

    return result


# ── Main indexing entry point ─────────────────────────────────────────────────

def run_indexing(
    directory:      str,
    whisper_model:  str,
    ollama_model:   str,
    on_phase:       callable,   # on_phase(phase_name, total)
    on_progress:    callable,   # on_progress(current, total, clip_name, step_detail)
    on_log:         callable,   # on_log(message, level)  level: 'ok','warn','err','info'
    on_complete:    callable,   # on_complete(indexed, errors)
    cancel_event:   threading.Event,
):
    """
    Full two-pass indexing pipeline. Designed to run in a background thread.
    All callbacks are called from this thread — the UI must schedule them on the main thread.
    """
    try:
        # ── Pre-flight checks ──────────────────────────────────────────────
        ffmpeg_ok, ffmpeg_msg = ai.check_ffmpeg()
        if not ffmpeg_ok:
            on_log(f"ERROR: {ffmpeg_msg}", "err")
            on_complete(0, 1)
            return

        ollama_ok, ollama_msg = ai.check_ollama()
        if not ollama_ok:
            on_log(f"ERROR: {ollama_msg}", "err")
            on_complete(0, 1)
            return

        on_log(f"✓ {ollama_msg}", "ok")
        on_log(f"✓ {ffmpeg_msg}", "ok")

        # ── Discover clips ─────────────────────────────────────────────────
        on_phase("Scanning for new clips...", 0)
        new_clips = find_new_clips(directory)

        # Also collect clips that finished vision but not audio (from a previous interrupted run)
        pending_audio = db.get_pending_audio()
        pending_audio_hashes = {p["file_hash"] for p in pending_audio}

        if not new_clips and not pending_audio_hashes:
            on_log("All clips are already indexed!", "info")
            on_complete(0, 0)
            return

        total = len(new_clips)
        on_log(f"Found {total} new clip(s) to index", "info")
        if pending_audio_hashes:
            on_log(f"Resuming {len(pending_audio_hashes)} clip(s) from previous run", "info")

        indexed = 0
        errors  = 0

        # ══════════════════════════════════════════════════════════════════
        # PASS 1 — VISION (LLaVA stays loaded for the entire pass)
        # ══════════════════════════════════════════════════════════════════
        if new_clips:
            on_phase("Pass 1/3: Vision Analysis (LLaVA)", total)
            for i, filepath in enumerate(new_clips):
                if cancel_event.is_set():
                    on_log("Indexing cancelled by user", "warn")
                    break

                filename = Path(filepath).name
                fhash    = db.compute_hash(filepath)
                on_progress(i + 1, total, filename, "Parsing clip metadata...")

                # Parse filename for game/date/time
                meta = gk.parse_filename(filename)

                # Get duration
                on_progress(i + 1, total, filename, "Reading video duration...")
                duration = get_duration(filepath)
                if duration == 0:
                    on_log(f"  ⚠ Could not read duration: {filename}", "warn")

                # Extract frames
                temp_frames = []
                thumb_path  = ""
                on_progress(i + 1, total, filename, f"Extracting {FRAME_COUNT} frames...")

                thumb_out = str(db.THUMB_DIR / f"{fhash}.jpg")
                seek_thumb = duration * 0.3 if duration > 0 else 5
                extract_thumbnail(filepath, thumb_out, seek_thumb)
                if Path(thumb_out).exists():
                    thumb_path = thumb_out

                for fi, pct in enumerate(FRAME_TIMES):
                    seek = duration * pct if duration > 0 else fi * 5
                    frame_out = str(db.TEMP_DIR / f"{fhash}_frame{fi}.jpg")
                    ok = extract_frame(filepath, frame_out, seek)
                    if ok:
                        temp_frames.append(frame_out)

                if not temp_frames:
                    on_log(f"  ✗ No frames extracted: {filename}", "err")
                    errors += 1
                    continue

                # LLaVA analysis of each frame
                frame_analyses = []
                for fi, frame_path in enumerate(temp_frames):
                    if cancel_event.is_set():
                        break
                    on_progress(i + 1, total, filename, f"AI vision — frame {fi+1}/{len(temp_frames)}...")
                    prompt   = gk.get_llava_prompt(meta["game"], fi + 1, len(temp_frames))
                    raw_analysis = ai.analyze_frame(frame_path, prompt, ollama_model)
                    analysis = gk.sanitize_frame_analysis(raw_analysis)
                    if "error" in analysis:
                        on_log(f"  ⚠ Frame {fi+1} error: {analysis['error']}", "warn")
                    else:
                        frame_analyses.append(analysis)
                    # Clean up temp frame
                    try:
                        os.remove(frame_path)
                    except Exception:
                        pass

                # Synthesize partial data from vision
                on_progress(i + 1, total, filename, "Synthesizing vision data...")
                synthesized = gk.build_clip_summary(frame_analyses, "", meta)

                # Use LLaVA-resolved game (falls back to filename-parsed if LLaVA also unsure)
                resolved_game = synthesized.get("game", meta["game"])

                # Store in DB with vision_done status
                db.insert_clip_vision({
                    "file_hash":     fhash,
                    "filename":      filename,
                    "filepath":      filepath,
                    "game":          resolved_game,
                    "clip_date":     meta["date_str"],
                    "clip_time":     meta["time_str"],
                    "display_date":  meta["display_date"],
                    "display_time":  meta["display_time"],
                    "duration":      duration,
                    "frame_analyses": json.dumps(frame_analyses),
                    "all_tags":      synthesized["all_tags"],
                    "summary":       synthesized["summary"],
                    "onscreen_text": synthesized["onscreen_text"],
                    "characters":    synthesized["characters"],
                    "locations":     synthesized["locations"],
                    "actions":       synthesized["actions"],
                    "notable":       synthesized["notable"],
                    "thumbnail_path": thumb_path,
                })

                on_log(f"  ✓ Vision done: {filename} [{resolved_game}]", "ok")

            # Unload LLaVA to free VRAM for Whisper
            on_log("Unloading LLaVA from GPU memory...", "info")
            ai.unload_llava(ollama_model)

        # ══════════════════════════════════════════════════════════════════
        # PASS 2 — AUDIO (Whisper stays loaded for the entire pass)
        # ══════════════════════════════════════════════════════════════════
        all_pending_audio = db.get_pending_audio()
        if all_pending_audio and not cancel_event.is_set():
            total_audio = len(all_pending_audio)
            on_phase("Pass 2/3: Audio Transcription (Whisper)", total_audio)
            on_log(f"Loading Whisper {whisper_model}... (this takes ~30 seconds)", "info")

            for i, clip_row in enumerate(all_pending_audio):
                if cancel_event.is_set():
                    break

                filepath = clip_row["filepath"]
                fhash    = clip_row["file_hash"]
                filename = clip_row["filename"]
                on_progress(i + 1, total_audio, filename, "Detecting audio tracks...")

                track_paths = extract_all_audio_tracks(filepath, fhash)

                if len(track_paths) > 1:
                    on_log(f"  → {filename}: found {len(track_paths)} audio tracks (game/mic/voice chat)", "info")
                elif len(track_paths) == 0:
                    on_log(f"  ⚠ No audio track: {filename}", "warn")

                track_transcripts = []
                for ti, track_path in enumerate(track_paths):
                    if cancel_event.is_set():
                        break
                    label = f"track {ti+1}/{len(track_paths)}" if len(track_paths) > 1 else "audio"
                    on_progress(i + 1, total_audio, filename, f"Transcribing {label} with Whisper...")
                    track_text = ai.transcribe(track_path, whisper_model)
                    track_transcripts.append(track_text)
                    try:
                        os.remove(track_path)
                    except Exception:
                        pass

                transcript = merge_track_transcripts(track_transcripts)

                # Rebuild tags with transcript included
                meta = gk.parse_filename(filename)
                try:
                    raw_fa = db.connect().execute(
                        "SELECT frame_analyses FROM clips WHERE file_hash=?", (fhash,)
                    ).fetchone()
                    frame_analyses = json.loads(raw_fa["frame_analyses"]) if raw_fa else []
                except Exception:
                    frame_analyses = []

                synthesized = gk.build_clip_summary(frame_analyses, transcript, meta)

                # Generate embedding
                on_progress(i + 1, total_audio, filename, "Generating semantic embedding...")
                try:
                    embedding = ai.get_embedding(synthesized["summary"])
                except Exception:
                    embedding = None

                # Finalize in DB
                db.update_clip_complete(
                    fhash,
                    transcript,
                    synthesized["all_tags"],
                    synthesized["summary"],
                    embedding,
                )

                indexed += 1
                on_log(f"  ✓ Complete: {filename}", "ok")

            # Unload Whisper
            on_log("Unloading Whisper from GPU memory...", "info")
            ai.unload_whisper()

        # ══════════════════════════════════════════════════════════════════
        # PASS 3 — Any clips that didn't get embeddings yet
        # ══════════════════════════════════════════════════════════════════
        # (handled implicitly by update_clip_complete above)

        on_log("", "info")
        on_log(f"✔ Indexing complete — {indexed} clips processed, {errors} errors", "ok")
        on_complete(indexed, errors)

    except Exception as e:
        on_log(f"Fatal error: {e}", "err")
        on_complete(0, 1)
