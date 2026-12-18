from pathlib import Path

from clipvault.domain import JobState, ProviderIdentity
from clipvault.fingerprint import fingerprint_file
from clipvault.providers.fake import FakeEmbeddingProvider
from clipvault.search import SearchService
from clipvault.storage import Storage


def test_search_fuses_keyword_and_semantic_results(tmp_path: Path):
    storage = Storage(tmp_path / "data")
    source = tmp_path / "VALORANT__2026-09-20__12-00-00.mp4"
    source.write_bytes(b"clip")
    fingerprint = fingerprint_file(source)
    clip_id, job_id, _ = storage.discover_clip(source, fingerprint)
    embedding = FakeEmbeddingProvider().embed(["Valorant clutch spoken ace"]).vectors[0]
    metadata = {
        "game": "Valorant", "summary": "Valorant clutch spoken ace",
        "transcript": "ace", "tags": "valorant, clutch",
    }
    storage.put_artifact(
        clip_id, "embedding", fingerprint, ProviderIdentity("fake", "fake-embedding-v1"),
        {"dimension": len(embedding)}, vector=embedding,
    )
    storage.complete_clip(clip_id, metadata, embedding)
    storage.transition_job(job_id, JobState.COMPLETE)

    results = SearchService(storage, FakeEmbeddingProvider()).search("valorant clutch")
    assert results[0]["id"] == clip_id
    assert "keyword" in results[0]["matched_by"]
    assert "semantic" in results[0]["matched_by"]


def test_phrases_speech_ranking_filtering_and_offline_fallback(tmp_path):
    storage = Storage(tmp_path / "db")
    for index, transcript in enumerate(["Blue sky today.", "Blue, clear sky.", "Moon"]):
        source = tmp_path / f"{index}.mp4"
        source.write_bytes(bytes([index]))
        fp = fingerprint_file(source)
        clip_id, job_id, _ = storage.discover_clip(source, fp)
        storage.put_artifact(clip_id, "embedding", fp, ProviderIdentity("test", "test"),
                             {}, vector=[1., 0.])
        storage.complete_clip(clip_id, {"transcript": transcript, "summary": "sunset"}, [1., 0.])
        if index != 2:
            storage.transition_job(job_id, JobState.COMPLETE)

    class Offline:
        def embed(self, texts):
            raise RuntimeError("no device")

    service = SearchService(storage, Offline())
    results = service.search('"blue sky"')
    assert len(results) == 1 and results[0]["matched_speech"]
    assert not service.warning
    assert service.search("BLUE sky")[0]["transcript"] == "Blue sky today."
    assert "Keyword search only" in service.warning
    assert not service.search("Moon")
    assert not service.search("?!")
    assert not service.search("zzzzxyz")

    class Semantic:
        def embed(self, texts):
            from clipvault.domain import EmbeddingBatch
            return EmbeddingBatch([[1., 0.]] if texts == ["evening light"] else [[0., 1.]], 2)

    service = SearchService(storage, Semantic())
    assert len(service.search("evening light")) == 2
    assert not service.search("unrelated noise")
    assert not service.search('"evening light"')
