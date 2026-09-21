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
