from __future__ import annotations

import json
import math
import sys
import threading
import time
from pathlib import Path

from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity, Transcript
from clipvault.providers.base import LOADING, no_event


VISION_MODEL = "lmstudio-community/Qwen3.5-9B-MLX-4bit"
VISION_REVISION = "b455506b0f574c74616dbcd56879bde38fafcff3"
WHISPER_MODEL = "mlx-community/whisper-large-v3-turbo"
EMBEDDING_MODEL = "bge-small"


class _Reporting:
    on_event = staticmethod(no_event)

    def _report(self, kind: str, **facts) -> None:
        try:
            if kind == "loaded":
                measure = getattr(sys.modules.get("mlx.core"), "get_active_memory", None)
                facts["memory"] = measure() if measure else None
            self.on_event(kind, **facts)
        except Exception:
            pass  # A report must never disturb the model that made it.


def _ensure_batch_encode_plus(tokenizer) -> None:
    """Bridge the Transformers 5 tokenizer API for mlx-embedding-models 0.0.11."""
    if not hasattr(tokenizer, "batch_encode_plus"):
        tokenizer.batch_encode_plus = tokenizer.__call__


def _clean_list(value) -> list[str]:
    if isinstance(value, str):
        value = value.split(",")
    if not isinstance(value, list):
        return []
    return list(dict.fromkeys(str(item).strip() for item in value if str(item).strip()))


def _json_object(text: str) -> dict:
    """Accept plain JSON or the fenced JSON that chat-tuned models may return."""
    candidate = text.strip()
    if candidate.startswith("```"):
        candidate = candidate.split("\n", 1)[-1].rsplit("```", 1)[0].strip()
    decoder = json.JSONDecoder()
    for start, character in enumerate(candidate):
        if character != "{":
            continue
        try:
            value, _ = decoder.raw_decode(candidate[start:])
        except json.JSONDecodeError:
            pass
        else:
            if isinstance(value, dict):
                return value
        # If generation hit its token limit inside the final field, preserve only
        # complete top-level fields. This is deterministic and cannot invent data.
        # Do this before looking further in, where a nested object would pass for
        # the whole answer.
        stack = []
        boundaries = []
        in_string = False
        escaped = False
        for index, current in enumerate(candidate[start:], start=start):
            if in_string:
                if escaped:
                    escaped = False
                elif current == "\\":
                    escaped = True
                elif current == '"':
                    in_string = False
                continue
            if current == '"':
                in_string = True
            elif current in "[{":
                stack.append(current)
            elif current in "]}":
                if not stack:
                    break
                expected = "[" if current == "]" else "{"
                if stack[-1] != expected:
                    break
                stack.pop()
            elif current == "," and stack == ["{"]:
                boundaries.append(index)
        for boundary in reversed(boundaries):
            try:
                value = json.loads(candidate[start:boundary].rstrip() + "}")
            except json.JSONDecodeError:
                continue
            if isinstance(value, dict):
                return value
    raise ValueError("vision model did not return a valid JSON object")


class MLXVisionProvider(_Reporting):
    identity = ProviderIdentity("mlx-vlm", VISION_MODEL, quantization="4bit")

    def __init__(self, model_path: str | Path, *, max_tokens: int = 320):
        if max_tokens < 64:
            raise ValueError("max_tokens must be at least 64")
        self._model_path = str(model_path)
        self._model = None
        self._processor = None
        self._config = None
        self._load_lock = threading.Lock()
        self.max_tokens = max_tokens
        self.identity = ProviderIdentity(
            "mlx-vlm", VISION_MODEL,
            model_revision=f"{VISION_REVISION[:12]}-no-thinking-text-repair-max-{max_tokens}",
            quantization="4bit",
        )

    def _ensure_loaded(self) -> None:
        if getattr(self, "_model", None) is not None:
            return
        with self._load_lock:
            if self._model is not None:
                return
            with LOADING:
                from mlx_vlm import load
                from mlx_vlm.utils import load_config

            began = time.monotonic()
            self._model, self._processor = load(self._model_path)
            self._config = load_config(self._model_path)
        self._report("loaded", model=VISION_MODEL, seconds=time.monotonic() - began)

    @property
    def is_loaded(self) -> bool:
        return self._model is not None

    def load(self) -> None:
        self._ensure_loaded()

    def unload(self) -> None:
        with self._load_lock:
            loaded = self._model is not None
            self._model = None
            self._processor = None
            self._config = None
        if loaded:
            self._report("unloaded", model=VISION_MODEL)

    def analyze(self, images: list[Path], prompt: str) -> ClipEvidence:
        with LOADING:
            from mlx_vlm import generate
            from mlx_vlm.prompt_utils import apply_chat_template

        self._ensure_loaded()
        image_paths = [str(path) for path in images]
        text = ""
        parsed = None
        diagnostics = []
        for attempt in range(2):
            attempt_images = image_paths if attempt == 0 else None
            instruction = prompt
            if attempt:
                instruction = (
                    "Repair the following malformed response into exactly one JSON object. "
                    "Preserve only information already present. Do not add prose or a Markdown "
                    f"fence.\nMalformed response:\n{text}"
                )
            formatted = apply_chat_template(
                self._processor,
                self._config,
                instruction,
                num_images=len(attempt_images or ()),
                # Left on, the reasoning uses up the tokens meant for the answer.
                enable_thinking=False,
            )
            output = generate(
                self._model,
                self._processor,
                formatted,
                attempt_images,
                verbose=False,
                temperature=0.0,
                max_tokens=getattr(self, "max_tokens", 320),
            )
            text = output.text if hasattr(output, "text") else str(output)
            try:
                parsed = _json_object(text)
                diagnostics.append({
                    "valid": True,
                    "characters": len(text),
                    "finish_reason": getattr(output, "finish_reason", None),
                    "generation_tokens": getattr(output, "generation_tokens", None),
                    "used_images": bool(attempt_images),
                })
                break
            except ValueError as error:
                diagnostics.append({
                    "valid": False,
                    "characters": len(text),
                    "error": str(error),
                    "finish_reason": getattr(output, "finish_reason", None),
                    "generation_tokens": getattr(output, "generation_tokens", None),
                    "used_images": bool(attempt_images),
                    "output_preview": text[:2000],
                })
                continue
        self.last_diagnostics = tuple(diagnostics)
        self._report_output(diagnostics)
        if parsed is None:
            # A single malformed segment must not discard an otherwise healthy
            # full-timeline run. Preserve the diagnostic, but abstain from
            # deriving any structured evidence or tags from unparseable text.
            return ClipEvidence(raw=f"[unparsed-model-output]\n{text}")
        return ClipEvidence(
            game=str(parsed.get("game", "Unknown")),
            scene=", ".join(_clean_list(parsed.get("scene", []))) if isinstance(parsed.get("scene"), list) else str(parsed.get("scene") or ""),
            action=", ".join(_clean_list(parsed.get("action", []))) if isinstance(parsed.get("action"), list) else str(parsed.get("action") or ""),
            characters=_clean_list(parsed.get("characters", [])),
            locations=_clean_list(parsed.get("locations", [])),
            onscreen_text=_clean_list(parsed.get("onscreen_text", [])),
            notable=_clean_list(parsed.get("notable", [])),
            tags=_clean_list(parsed.get("tags", [])),
            raw=text,
        )

    def _report_output(self, diagnostics: list[dict]) -> None:
        last = diagnostics[-1]
        tokens = last["generation_tokens"]
        cut = last["finish_reason"] == "length" or (
            isinstance(tokens, int) and tokens >= getattr(self, "max_tokens", 320))
        kind = ("ignored" if not last["valid"] else "truncated" if cut
                else "repaired" if len(diagnostics) > 1 else "")
        if kind:
            self._report(kind, model=VISION_MODEL, attempts=len(diagnostics), tokens=tokens,
                         characters=last["characters"], finish=last["finish_reason"])


class MLXTranscriptionProvider(_Reporting):
    identity = ProviderIdentity("mlx-whisper", WHISPER_MODEL)

    def __init__(self, model_path: str | Path):
        self._model_path = str(model_path)
        self._loaded = False

    @property
    def is_loaded(self) -> bool:
        return self._loaded

    def load(self) -> None:
        with LOADING:
            import mlx.core as mx
            from mlx_whisper.transcribe import ModelHolder

        began, loaded = time.monotonic(), self._loaded
        ModelHolder.get_model(self._model_path, mx.float16)
        self._loaded = True
        if not loaded:
            self._report("loaded", model=WHISPER_MODEL, seconds=time.monotonic() - began)

    def unload(self) -> None:
        if not self._loaded:
            return
        from mlx_whisper.transcribe import ModelHolder

        if ModelHolder.model_path == self._model_path:
            ModelHolder.model = None
            ModelHolder.model_path = None
        self._loaded = False
        self._report("unloaded", model=WHISPER_MODEL)

    def transcribe(self, audio: Path, language: str = "en") -> Transcript:
        with LOADING:
            import mlx_whisper

        self.load()
        result = mlx_whisper.transcribe(
            str(audio), path_or_hf_repo=self._model_path, language=language,
            condition_on_previous_text=False, word_timestamps=True, verbose=None,
        )
        return Transcript(
            text=str(result.get("text", "")).strip(), language=language,
            segments=result.get("segments", []),
        )


def _bge_windows(tokenizer, text: str):
    # The pinned encoder's batch padder wraps a 512-token input to 16.
    # Feed BERT unpadded windows directly, including the final partial window.
    ids = tokenizer.encode(text, add_special_tokens=False, truncation=False, verbose=False)
    for start in range(0, max(1, len(ids)), 480):
        chunk = ids[start:start + 480]
        yield [tokenizer.cls_token_id, *chunk, tokenizer.sep_token_id], max(1, len(chunk))


def _unit(values):
    norm = math.sqrt(sum(x * x for x in values))
    if not norm or not math.isfinite(norm):
        raise ValueError("invalid embedding norm")
    return [x / norm for x in values]


class MLXEmbeddingProvider(_Reporting):
    identity = ProviderIdentity("mlx-embedding-models", EMBEDDING_MODEL, "bge-window480-v2")

    def __init__(self, model_path: str | Path):
        self._model_path = str(model_path)
        self._model = None
        self._load_lock = threading.Lock()

    def _ensure_loaded(self) -> None:
        if self._model is not None:
            return
        with self._load_lock:
            if self._model is not None:
                return
            with LOADING:
                from mlx_embedding_models.embedding import EmbeddingModel

            began = time.monotonic()
            self._model = EmbeddingModel.from_pretrained(self._model_path)
            # mlx-embedding-models 0.0.11 still calls the Transformers 4.x
            # compatibility name, which was removed in Transformers 5.
            _ensure_batch_encode_plus(self._model.tokenizer)
        self._report("loaded", model=EMBEDDING_MODEL, seconds=time.monotonic() - began)

    @property
    def is_loaded(self) -> bool:
        return self._model is not None

    def load(self) -> None:
        self._ensure_loaded()

    def unload(self) -> None:
        with self._load_lock:
            loaded, self._model = self._model is not None, None
        if loaded:
            self._report("unloaded", model=EMBEDDING_MODEL)

    def embed(self, texts: list[str]) -> EmbeddingBatch:
        self._ensure_loaded()
        import mlx.core as mx

        rows = []
        for text in texts:
            total = None
            for ids, weight in _bge_windows(self._model.tokenizer, text):
                tokens = mx.array([ids])
                hidden, _ = self._model.model(input_ids=tokens, token_type_ids=mx.zeros_like(tokens))
                # BGE Small uses the first token of the last hidden layer.
                vector = _unit(hidden[0, 0, :].tolist())
                if total is None:
                    total = [0.0] * len(vector)
                for i, value in enumerate(vector):
                    total[i] += weight * value
            rows.append(_unit(total))
        return EmbeddingBatch(vectors=rows, dimension=len(rows[0]) if rows else 0)
