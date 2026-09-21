from clipvault.decision_providers import (
    EmbeddingCandidateRetriever,
    GLiClassDecisionProvider,
    LayaMLXDecisionProvider,
)
from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity
from clipvault.taxonomy import EvidenceContext, TagDefinition


def context():
    return EvidenceContext.from_clip(
        ClipEvidence(action="Combat with visible shooting", onscreen_text=["ELIMINATED"]),
        "Valorant",
    )


def test_laya_adapter_maps_noul_probabilities_to_controlled_decisions():
    class Agent:
        def predict(self, state, questions):
            assert "visible shooting" in state
            assert set(questions) == {"gameplay/combat", "gameplay/exploration"}
            return {"answers": {
                "gameplay/combat": {"noul": 0.94},
                "gameplay/exploration": {"noul": 0.12},
            }}

    decisions = LayaMLXDecisionProvider(agent=Agent()).decide(
        "gameplay",
        (
            TagDefinition("gameplay/combat", ("combat",)),
            TagDefinition("gameplay/exploration", ("exploration",)),
        ),
        context(),
    )

    assert [(value.path, value.confidence) for value in decisions] == [
        ("gameplay/combat", 0.94)
    ]


def test_gliclass_adapter_maps_dynamic_label_scores():
    def pipeline(text, labels, threshold):
        assert threshold == 0.0
        return [[
            {"label": "gameplay/combat", "score": 0.91},
            {"label": "gameplay/exploration", "score": 0.2},
        ]]

    decisions = GLiClassDecisionProvider(pipeline=pipeline).decide(
        "gameplay",
        (
            TagDefinition("gameplay/combat", ("combat",)),
            TagDefinition("gameplay/exploration", ("exploration",)),
        ),
        context(),
    )

    assert [value.path for value in decisions] == ["gameplay/combat"]


def test_embedding_retriever_ranks_candidates_by_cosine_similarity():
    class Embeddings:
        identity = ProviderIdentity("fake", "semantic")

        def embed(self, texts):
            vectors = []
            for text in texts:
                if text.startswith("combat"):
                    vectors.append([1.0, 0.0])
                elif text.startswith("exploration"):
                    vectors.append([0.0, 1.0])
                else:
                    vectors.append([0.9, 0.1])
            return EmbeddingBatch(vectors, 2)

    ranked = EmbeddingCandidateRetriever(Embeddings()).rank(
        "gameplay",
        (
            TagDefinition("gameplay/combat", ("combat",)),
            TagDefinition("gameplay/exploration", ("exploration",)),
        ),
        context(),
    )

    assert [value.path for value in ranked] == [
        "gameplay/combat", "gameplay/exploration"
    ]
    assert ranked[0].score > ranked[1].score
