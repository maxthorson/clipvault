from __future__ import annotations

import json
from pathlib import Path

from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity, Transcript


VISION_MODEL = "mlx-community/Qwen2.5-VL-7B-Instruct-4bit"
WHISPER_MODEL = "mlx-community/whisper-large-v3-turbo"
EMBEDDING_MODEL = "bge-small"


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
    start, end = candidate.find("{"), candidate.rfind("}")
    if start < 0 or end < start:
        raise ValueError("vision model did not return a JSON object")
    return json.loads(candidate[start : end + 1])


class MLXVisionProvider:
    identity = ProviderIdentity("mlx-vlm", VISION_MODEL, quantization="4bit")

    def __init__(self):
        from mlx_vlm import load
        from mlx_vlm.utils import load_config

        self._model, self._processor = load(VISION_MODEL)
        self._config = load_config(VISION_MODEL)

    def analyze(self, images: list[Path], prompt: str) -> ClipEvidence:
        from mlx_vlm import generate
        from mlx_vlm.prompt_utils import apply_chat_template

        image_paths = [str(path) for path in images]
        formatted = apply_chat_template(
            self._processor, self._config, prompt, num_images=len(image_paths)
        )
        output = generate(
            self._model,
            self._processor,
            formatted,
            image_paths,
            verbose=False,
            temperature=0.0,
            max_tokens=700,
        )
        text = output.text if hasattr(output, "text") else str(output)
        parsed = _json_object(text)
        return ClipEvidence(
            game=str(parsed.get("game", "Unknown")),
            scene=str(parsed.get("scene", "")),
            action=str(parsed.get("action", "")),
            characters=_clean_list(parsed.get("characters", [])),
            locations=_clean_list(parsed.get("locations", [])),
            onscreen_text=_clean_list(parsed.get("onscreen_text", [])),
            notable=_clean_list(parsed.get("notable", [])),
            tags=_clean_list(parsed.get("tags", [])),
            raw=text,
        )


class MLXTranscriptionProvider:
    identity = ProviderIdentity("mlx-whisper", WHISPER_MODEL)

    def transcribe(self, audio: Path, language: str = "en") -> Transcript:
        import mlx_whisper

        result = mlx_whisper.transcribe(
            str(audio), path_or_hf_repo=WHISPER_MODEL, language=language,
            condition_on_previous_text=False, word_timestamps=True, verbose=None,
        )
        return Transcript(
            text=str(result.get("text", "")).strip(), language=language,
            segments=result.get("segments", []),
        )


class MLXEmbeddingProvider:
    identity = ProviderIdentity("mlx-embedding-models", EMBEDDING_MODEL)

    def __init__(self):
        from mlx_embedding_models.embedding import EmbeddingModel

        self._model = EmbeddingModel.from_registry(EMBEDDING_MODEL)

    def embed(self, texts: list[str]) -> EmbeddingBatch:
        rows = self._model.encode(texts).tolist()
        return EmbeddingBatch(vectors=rows, dimension=len(rows[0]) if rows else 0)
