from clipvault.domain import ClipEvidence
from clipvault.synthesis import synthesize


def test_governed_synthesis_does_not_reintroduce_raw_or_reaction_tags():
    result = synthesize(
        "Game__2026-09-21__12-00-00.mp4",
        ClipEvidence(tags=["invented-tag"]),
        "let's go omg",
        60.0,
        "/tmp/thumb.jpg",
        governed_tags=["exploration"],
    )

    assert result["tags"] == "exploration"
