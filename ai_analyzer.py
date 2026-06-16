"""
ai_analyzer.py
Handles all AI processing:
  - LLaVA (via Ollama) for frame analysis
  - Whisper for speech transcription
  - sentence-transformers for semantic search embeddings
GPU memory is managed carefully: LLaVA and Whisper never run simultaneously.
"""

import base64
import importlib.util
import json
import re
import shutil
import subprocess
import sys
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
    if shutil.which("ffmpeg"):
        return True, "ffmpeg found"
    return False, "ffmpeg not installed or not on PATH"


def get_system_report() -> dict:
    """Return dependency and GPU details for onboarding/status screens."""
    ffmpeg_ok, ffmpeg_msg = check_ffmpeg()
    ollama_ok, ollama_msg = check_ollama()
    packages = {
        "customtkinter": "customtkinter",
        "Pillow": "PIL",
        "openai-whisper": "whisper",
        "requests": "requests",
        "sentence-transformers": "sentence_transformers",
        "numpy": "numpy",
        "torch": "torch",
    }

    package_status = []
    for display, module in packages.items():
        package_status.append({
            "name": display,
            "ok": importlib.util.find_spec(module) is not None,
        })

    gpu = {
        "available": False,
        "name": "No CUDA GPU detected",
        "vram_gb": "",
        "source": "",
    }
    try:
        import torch
        if torch.cuda.is_available():
            props = torch.cuda.get_device_properties(0)
            gpu = {
                "available": True,
                "name": props.name,
                "vram_gb": f"{props.total_memory / (1024 ** 3):.1f} GB",
                "source": "PyTorch CUDA",
            }
    except Exception:
        pass

    if not gpu["available"] and shutil.which("nvidia-smi"):
        try:
            out = subprocess.check_output([
                "nvidia-smi",
                "--query-gpu=name,memory.total",
                "--format=csv,noheader,nounits",
            ], timeout=5, stderr=subprocess.DEVNULL, text=True)
            first = out.strip().splitlines()[0]
            name, mem_mb = [p.strip() for p in first.split(",", 1)]
            gpu = {
                "available": True,
                "name": name,
                "vram_gb": f"{float(mem_mb) / 1024:.1f} GB",
                "source": "nvidia-smi",
            }
        except Exception:
            pass

    return {
        "python": sys.version.split()[0],
        "executable": sys.executable,
        "gpu": gpu,
        "ffmpeg": {"ok": ffmpeg_ok, "message": ffmpeg_msg},
        "ollama": {"ok": ollama_ok, "message": ollama_msg},
        "packages": package_status,
    }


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
            "format":     "json",
            "keep_alive": "30m",   # keep model hot during indexing phase
            "options": {
                "temperature": 0,
                "top_p": 0.1,
                "top_k": 10,
                "repeat_penalty": 1.15,
                "num_ctx": 2048,
            },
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
        "COLORS", "EMOTION", "NOTABLE", "CONFIDENCE", "TAGS",
    ]
    result = {f.lower(): "" for f in fields}
    result["raw"] = text

    try:
        parsed = json.loads(text)
        if isinstance(parsed, dict):
            lower = {str(k).lower(): v for k, v in parsed.items()}
            for field in fields:
                key = field.lower()
                value = lower.get(key, "")
                if isinstance(value, list):
                    value = ", ".join(str(v).strip() for v in value if str(v).strip())
                result[key] = str(value).strip()
            return result
    except Exception:
        pass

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
