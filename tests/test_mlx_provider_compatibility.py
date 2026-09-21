import sys
from pathlib import Path
from types import SimpleNamespace

from clipvault.providers.mlx import MLXVisionProvider, _ensure_batch_encode_plus


def test_transformers_five_tokenizer_gets_legacy_batch_method():
    class Tokenizer:
        def __call__(self, values, **kwargs):
            return {"values": values, "kwargs": kwargs}

    tokenizer = Tokenizer()
    _ensure_batch_encode_plus(tokenizer)

    assert tokenizer.batch_encode_plus(["clip"], padding=False) == {
        "values": ["clip"],
        "kwargs": {"padding": False},
    }


def test_vision_provider_abstains_after_two_unparseable_responses(monkeypatch):
    calls = []

    def generate(*args, **kwargs):
        calls.append(kwargs)
        return SimpleNamespace(text="not json")

    monkeypatch.setitem(sys.modules, "mlx_vlm", SimpleNamespace(generate=generate))
    monkeypatch.setitem(
        sys.modules,
        "mlx_vlm.prompt_utils",
        SimpleNamespace(apply_chat_template=lambda *args, **kwargs: args[2]),
    )
    provider = object.__new__(MLXVisionProvider)
    provider._model = object()
    provider._processor = object()
    provider._config = {}

    evidence = provider.analyze([Path("frame.jpg")], "return json")

    assert len(calls) == 2
    assert evidence.tags == []
    assert evidence.raw.startswith("[unparsed-model-output]")
