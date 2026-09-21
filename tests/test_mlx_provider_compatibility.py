from clipvault.providers.mlx import _ensure_batch_encode_plus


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
