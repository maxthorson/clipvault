import sys
import threading
from pathlib import Path
from types import SimpleNamespace

from clipvault.providers.mlx import (
    MLXEmbeddingProvider,
    MLXVisionProvider,
    _ensure_batch_encode_plus,
    _json_object,
)


def test_mlx_providers_defer_model_loading_until_first_inference(monkeypatch):
    vision_loads = []
    embedding_loads = []
    tokenizer = SimpleNamespace(batch_encode_plus=lambda values, **kwargs: values)
    embedding_model = SimpleNamespace(tokenizer=tokenizer)

    monkeypatch.setitem(
        sys.modules,
        "mlx_vlm",
        SimpleNamespace(load=lambda path: vision_loads.append(path) or (object(), object())),
    )
    monkeypatch.setitem(
        sys.modules,
        "mlx_vlm.utils",
        SimpleNamespace(load_config=lambda path: {"path": path}),
    )
    monkeypatch.setitem(
        sys.modules,
        "mlx_embedding_models.embedding",
        SimpleNamespace(EmbeddingModel=SimpleNamespace(
            from_pretrained=lambda path: embedding_loads.append(path) or embedding_model
        )),
    )

    vision = MLXVisionProvider("vision-model")
    embeddings = MLXEmbeddingProvider("embedding-model")

    assert vision_loads == []
    assert embedding_loads == []
    vision._ensure_loaded()
    embeddings._ensure_loaded()
    assert vision_loads == ["vision-model"]
    assert embedding_loads == ["embedding-model"]
    assert vision.is_loaded
    assert embeddings.is_loaded

    vision.unload()
    embeddings.unload()
    assert not vision.is_loaded
    assert not embeddings.is_loaded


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


def test_vision_json_parser_accepts_first_object_and_ignores_trailing_output():
    assert _json_object('preface {"game":"Fortnite"}\n{"repeated":true}') == {
        "game": "Fortnite"
    }


def test_vision_json_parser_skips_an_empty_reasoning_block():
    assert _json_object('<think>\n\n</think>\n\n{"game":"Fortnite"}') == {"game": "Fortnite"}


def test_vision_json_parser_recovers_complete_fields_before_truncation():
    parsed = _json_object(
        '```json\n{"game":"Fortnite","tags":["combat"],'
        '"onscreen_text":["218","218","21'
    )

    assert parsed == {"game": "Fortnite", "tags": ["combat"]}


def test_a_nested_object_never_stands_in_for_a_cut_off_answer():
    parsed = _json_object(
        '{"game":"Valorant","onscreen_text":["WON"],'
        '"notable":[{"type":"kill"},{"type":"de'
    )

    assert parsed == {"game": "Valorant", "onscreen_text": ["WON"]}


def test_vision_provider_abstains_after_two_unparseable_responses(monkeypatch):
    calls, templates = [], []

    def generate(*args, **kwargs):
        calls.append({"images": args[3], **kwargs})
        return SimpleNamespace(text="not json")

    monkeypatch.setitem(sys.modules, "mlx_vlm", SimpleNamespace(generate=generate))
    monkeypatch.setitem(
        sys.modules,
        "mlx_vlm.prompt_utils",
        SimpleNamespace(apply_chat_template=lambda *args, **kwargs: templates.append(kwargs) or args[2]),
    )
    provider = object.__new__(MLXVisionProvider)
    provider._model = object()
    provider._processor = object()
    provider._config = {}
    provider.max_tokens = 320

    evidence = provider.analyze([Path("frame.jpg")], "return json")

    assert len(calls) == 2
    assert all(call["max_tokens"] == 320 for call in calls)
    # The answer is short, so none of it may go to the model's reasoning.
    assert [item["enable_thinking"] for item in templates] == [False, False]
    assert calls[0]["images"] == ["frame.jpg"]
    assert calls[1]["images"] is None
    assert [item["used_images"] for item in provider.last_diagnostics] == [True, False]
    assert [item["valid"] for item in provider.last_diagnostics] == [False, False]
    assert evidence.tags == []
    assert evidence.raw.startswith("[unparsed-model-output]")


def test_embedding_preserves_tail_at_and_beyond_context_boundary(monkeypatch):
    import numpy as np
    from clipvault.providers.mlx import _bge_windows

    tokenizer = SimpleNamespace(cls_token_id=101, sep_token_id=102,
                                encode=lambda t, **kwargs: list(range(int(t))))
    for length in (0, 16, 480, 510, 512, 1401):
        windows = list(_bge_windows(tokenizer, str(length)))
        assert all(len(ids) <= 482 for ids, _ in windows)
        assert [t for ids, _ in windows for t in ids[1:-1]] == list(range(length))
    core = SimpleNamespace(array=np.array, zeros_like=np.zeros_like)
    monkeypatch.setitem(sys.modules, "mlx", SimpleNamespace(core=core))
    monkeypatch.setitem(sys.modules, "mlx.core", core)
    provider = MLXEmbeddingProvider("local")
    def infer(input_ids, token_type_ids):
        return np.array([[[1., float(input_ids[0, -2] >= 480)]]]), None
    provider._model = SimpleNamespace(tokenizer=tokenizer, model=infer)
    a, b = provider.embed(["480", "510"]).vectors
    assert a == [1., 0.] and b[1] > 0 and np.isclose(np.linalg.norm(b), 1.)


def test_two_threads_never_import_the_model_libraries_together(tmp_path, monkeypatch):
    """A search made as a scan starts once failed the clip, because both imported transformers."""
    (tmp_path / "shared_by_models.py").write_text(
        "import threading, time\nbusy = threading.Lock()\nclashes = []\n"
        "def importing(name):\n"
        "    if not busy.acquire(blocking=False):\n        clashes.append(name)\n        return\n"
        "    time.sleep(.2)\n    busy.release()\n")
    for package, module, body in (
        ("mlx_vlm", "utils", "load_config = lambda path: {}"),
        ("mlx_embedding_models", "embedding",
         "from types import SimpleNamespace\nEmbeddingModel = SimpleNamespace("
         "from_pretrained=lambda path: SimpleNamespace(tokenizer=SimpleNamespace(batch_encode_plus=None)))"),
    ):
        folder = tmp_path / package
        folder.mkdir()
        (folder / "__init__.py").write_text(
            f"import shared_by_models\nshared_by_models.importing({package!r})\nload = lambda path: (1, 1)\n")
        (folder / f"{module}.py").write_text(body)
    for name in [name for name in sys.modules if name.split(".")[0] in {"mlx_vlm", "mlx_embedding_models"}]:
        monkeypatch.delitem(sys.modules, name)
    monkeypatch.syspath_prepend(str(tmp_path))
    together, failed = threading.Barrier(2), []

    def load(provider):
        together.wait()
        try:
            provider.load()
        except Exception as error:
            failed.append(error)

    threads = [threading.Thread(target=load, args=(provider,))
               for provider in (MLXVisionProvider("vision"), MLXEmbeddingProvider("search"))]
    try:
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(10)
        import shared_by_models
        assert not failed
        assert shared_by_models.clashes == []
    finally:
        for name in [name for name in sys.modules
                     if name.split(".")[0] in {"mlx_vlm", "mlx_embedding_models", "shared_by_models"}]:
            del sys.modules[name]
