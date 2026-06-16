"""
ai_analyzer.py
Handles all AI processing:
  - LLaVA (via Ollama) for frame analysis
  - Whisper for speech transcription
  - sentence-transformers for semantic search embeddings
GPU memory is managed carefully: LLaVA and Whisper never run simultaneously.
"""

import base64
import json
import re
import requests
import numpy as np
from pathlib import Path

OLLAMA_URL     = "http://localhost:11434/api/generate"
OLLAMA_TAGS    = "http://localhost:11434/api/tags"
DEFAULT_MODEL  = "llava"
DEFAULT_WHISPER = "large-v2"

# Globals — models are loaded lazily and cached
_whisper_model      = None
_whisper_model_name = None
_embed_model        = None


# ── Health checks ─────────────────────────────────────────────────────────────

def check_ollama(required_model: str = "llava") -> tuple:
    """Returns (ok: bool, message: str)"""
    try:
        res = requests.get(OLLAMA_TAGS, timeout=5)
        if res.status_code != 200:
            return False, "Ollama running but returned unexpected response"
        models = res.json().get("models", [])
        names  = [m["name"] for m in models]
        vision = [n for n in names if "llava" in n.lower() or "bakllava" in n.lower() or "vision" in n.lower()]
        if not vision:
            return False, "No vision model found. Run: ollama pull llava"
        return True, f"Ollama ready — vision model: {vision[0]}"
    except requests.exceptions.ConnectionError:
        return False, "Ollama not running. Start it from the system tray or run: ollama serve"
    except Exception as e:
        return False, f"Ollama check error: {e}"


def check_ffmpeg() -> tuple:
    import shutil
    if shutil.which("ffmpeg"):
        return True, "ffmpeg found"
    return False, "ffmpeg not installed or not on PATH"


# ── LLaVA frame analysis ──────────────────────────────────────────────────────

def analyze_frame(image_path: str, prompt: str, model: str = DEFAULT_MODEL) -> dict:
    """
    Send a single frame to LLaVA via Ollama. Returns parsed dict.
    """
    with open(image_path, "rb") as f:
        img_b64 = base64.b64encode(f.read()).decode()

    try:
        res = requests.post(OLLAMA_URL, json={
            "model":      model,
            "prompt":     prompt,
            "images":     [img_b64],
            "stream":     False,
            "keep_alive": "30m",   # keep model hot during indexing phase
        }, timeout=180)

        if res.status_code != 200:
            return {"error": f"Ollama HTTP {res.status_code}"}

        text = res.json().get("response", "")
        return _parse_llava_response(text)

    except requests.exceptions.ConnectionError:
        return {"error": "Ollama connection lost"}
    except requests.exceptions.Timeout:
        return {"error": "Ollama timed out (180s)"}
    except Exception as e:
        return {"error": str(e)}


def _parse_llava_response(text: str) -> dict:
    """Parse structured LLaVA response into a dict."""
    fields = [
        "GAME", "SCENE", "ACTION", "CHARACTER", "LOCATION",
        "ONSCREEN_TEXT", "ROUND_INFO", "UI_ELEMENTS",
        "COLORS", "EMOTION", "NOTABLE", "TAGS",
    ]
    result = {f.lower(): "" for f in fields}
    result["raw"] = text

    for line in text.strip().splitlines():
        line = line.strip()
        for field in fields:
            prefix = field + ":"
            if line.upper().startswith(prefix):
                value = line[len(prefix):].strip()
                # Remove surrounding brackets if present
                value = re.sub(r"^\[|\]$", "", value).strip()
                result[field.lower()] = value
                break

    return result


def unload_llava(model: str = DEFAULT_MODEL):
    """Tell Ollama to immediately evict the model from VRAM."""
    try:
        requests.post(OLLAMA_URL, json={
            "model":      model,
            "prompt":     "",
            "keep_alive": 0,
        }, timeout=15)
    except Exception:
        pass  # Best-effort


# ── Whisper transcription ─────────────────────────────────────────────────────

def load_whisper(model_name: str = DEFAULT_WHISPER):
    global _whisper_model, _whisper_model_name
    if _whisper_model is None or _whisper_model_name != model_name:
        import whisper
        _whisper_model      = whisper.load_model(model_name)
        _whisper_model_name = model_name
    return _whisper_model


def transcribe(audio_path: str, model_name: str = DEFAULT_WHISPER) -> str:
    """Transcribe audio file. Returns transcript string."""
    if not Path(audio_path).exists():
        return ""
    try:
        model  = load_whisper(model_name)
        result = model.transcribe(str(audio_path), fp16=True, language="en")
        return result.get("text", "").strip()
    except RuntimeError as e:
        if "CUDA out of memory" in str(e):
            return "[transcription skipped: GPU out of memory — try a smaller Whisper model]"
        return f"[transcription error: {e}]"
    except Exception as e:
        return f"[transcription error: {e}]"


def unload_whisper():
    global _whisper_model, _whisper_model_name
    if _whisper_model is not None:
        del _whisper_model
        _whisper_model      = None
        _whisper_model_name = None
    try:
        import torch
        if torch.cuda.is_available():
            torch.cuda.empty_cache()
    except Exception:
        pass


# ── Semantic embeddings ───────────────────────────────────────────────────────

def load_embed_model():
    global _embed_model
    if _embed_model is None:
        from sentence_transformers import SentenceTransformer
        # Runs on CPU, ~90MB, no VRAM needed
        _embed_model = SentenceTransformer("all-MiniLM-L6-v2", device="cpu")
    return _embed_model


def get_embedding(text: str) -> np.ndarray:
    """Generate 384-dim semantic embedding for text."""
    model = load_embed_model()
    vec   = model.encode([text], normalize_embeddings=True)[0]
    return vec.astype(np.float32)


def cosine_similarity_matrix(query_vec: np.ndarray, matrix: np.ndarray) -> np.ndarray:
    """
    Compute cosine similarity between one query vector and a matrix of embeddings.
    Both assumed to be L2-normalized (sentence-transformers does this by default).
    Returns array of shape [N] with similarity scores.
    """
    if matrix.ndim == 1:
        matrix = matrix.reshape(1, -1)
    return matrix @ query_vec  # dot product = cosine sim when both are normalized
