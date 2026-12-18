import json

from clipvault.decision_providers import (
    EmbeddingCandidateRetriever,
    GLiClassDecisionProvider,
    LayaMLXDecisionProvider,
    evidence_text,
)
from clipvault.domain import ClipEvidence, EmbeddingBatch, ProviderIdentity
from clipvault.taxonomy import EvidenceContext, TagDefinition


def context():
    return EvidenceContext.from_clip(
        ClipEvidence(action="Combat with visible shooting", onscreen_text=["ELIMINATED"]),
        "Valorant",
    )


def test_decision_providers_defer_model_loading_until_first_decision():
    laya = LayaMLXDecisionProvider("not-loaded-laya")
    gliclass = GLiClassDecisionProvider("not-loaded-gliclass")

    assert laya._agent is None
    assert gliclass._pipeline is None


def test_evidence_text_is_bounded_and_preserves_timeline_tail():
    evidence = ClipEvidence(
        action=" | ".join(f"action {index}" for index in range(20)),
        onscreen_text=["DEAD BODY REPORTED"],
    )

    rendered = evidence_text(EvidenceContext.from_clip(evidence, "Among Us"), max_chars=500)

    assert len(rendered) <= 500
    assert "action 0" in rendered
    assert "action 19" in rendered
    assert "DEAD BODY REPORTED" in rendered
    assert json.loads(rendered)["game"] == "Among Us"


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
        ("gameplay/combat", 0.94),
        ("gameplay/exploration", 0.12),
    ]


def test_laya_adapter_uses_choice_probabilities_for_exclusive_family():
    class Agent:
        def predict(self, state, questions):
            assert list(questions) == ["perspective-choice"]
            assert questions["perspective-choice"]["type"] == "choice"
            return {"answers": {"perspective-choice": {
                "choice": "perspective/cockpit",
                "confidence": 0.3,
                "probabilities": {
                    "perspective/cockpit": 0.72,
                    "perspective/third-person": 0.28,
                },
            }}}

    decisions = LayaMLXDecisionProvider(agent=Agent()).decide(
        "perspective",
        (
            TagDefinition("perspective/cockpit", ("cockpit",)),
            TagDefinition("perspective/third-person", ("third person",)),
        ),
        context(),
    )

    assert [(value.path, value.confidence) for value in decisions] == [
        ("perspective/cockpit", 0.72),
        ("perspective/third-person", 0.28),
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

    assert [(value.path, value.confidence) for value in decisions] == [
        ("gameplay/combat", 0.91),
        ("gameplay/exploration", 0.2),
    ]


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
