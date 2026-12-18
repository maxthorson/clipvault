from clipvault.domain import ClipEvidence
from clipvault.taxonomy import (
    CandidateScore,
    CouncilDecisionProvider,
    TagDecision,
    TagProposal,
    TaxonomyEngine,
)


def test_governed_taxonomy_assigns_only_active_controlled_tags():
    evidence = ClipEvidence(
        scene="Exploration",
        action="Driving vehicle towards a structure",
        locations=["planet surface", "space environment"],
        onscreen_text=["NEW MISSION: discover a gateway chamber"],
        tags=["random-machine", "space"],
    )

    result = TaxonomyEngine().classify(evidence, "Astroneer")

    assert set(result.tags) == {
        "exploration", "driving", "third-person", "solo", "outdoor", "space", "objective"
    }
    assert "random-machine" not in result.tags
    assert result.proposals == []
    assert all(decision.confidence >= 0.8 for decision in result.assignments)


def test_game_context_and_visible_ui_drive_among_us_tags():
    evidence = ClipEvidence(
        scene="Dead Body Reported | Chat Room | Voting",
        action="Voting screen",
        locations=["Storage", "engine room"],
        onscreen_text=["DEAD BODY REPORTED", "Who Is The Impostor?", "Voting Begins In: 10s"],
        notable=["Chat Message", "Task list is visible"],
    )

    result = TaxonomyEngine().classify(evidence, "Among Us")

    assert set(result.tags) == {
        "social-deduction", "top-down", "indoor", "death", "objective", "dialogue", "scoreboard"
    }


def test_weak_visual_fields_cannot_confirm_events():
    result = TaxonomyEngine().classify(
        ClipEvidence(
            scene="loss while falling",
            notable=["scoreboard"],
            tags=["character selection", "construction"],
        ),
        "Unknown",
    )

    assert not [
        decision for decision in result.assignments if decision.path.startswith("event/")
    ]


def test_novelty_provider_can_only_return_quarantined_proposals():
    class Novelty:
        identity = "test-generator"

        def propose(self, context, assignments):
            return [
                TagProposal("Gravity Globe", "event", "Entering a gravity globe", state="active"),
                TagProposal("exploration", "event", "Duplicate of an active tag"),
                TagProposal("extra", "event", "Second proposal"),
            ]

    result = TaxonomyEngine(novelty_provider=Novelty()).classify(
        ClipEvidence(action="Entering a gravity globe"), "Astroneer"
    )

    assert result.proposals
    assert all(proposal.state == "proposed" for proposal in result.proposals)
    assert [proposal.normalized_name for proposal in result.proposals] == ["gravity-globe", "extra"]
    assert "gravity-globe" not in result.tags


def test_mutually_exclusive_setting_uses_strongest_evidence():
    result = TaxonomyEngine().classify(
        ClipEvidence(
            locations=["interior", "landscape", "rocky terrain", "field", "sky"],
            action="Driving vehicle",
        ),
        "Astroneer",
    )

    assert "outdoor" in result.tags
    assert "indoor" not in result.tags


def test_versioned_game_profile_adds_stable_zero_cost_priors():
    result = TaxonomyEngine().classify(ClipEvidence(), "VALORANT")

    assert set(result.tags) == {
        "combat", "first-person", "team-pvp", "indoor", "outdoor", "urban"
    }


def test_equal_strength_profile_perspectives_preserve_camera_switching():
    result = TaxonomyEngine().classify(ClipEvidence(), "Forza Horizon 6")

    assert {"cockpit", "third-person"} <= set(result.tags)


def test_development_event_phrasing_maps_to_controlled_events():
    result = TaxonomyEngine().classify(
        ClipEvidence(
            action=(
                "Combat ends in death and respawn, then the lost round opens a buy menu "
                "before the next round."
            )
        ),
        "Unknown",
    )

    assert {"death", "respawn", "loss", "menu", "round-start"} <= set(result.tags)


def test_council_accepts_only_classifier_agreement_and_records_votes():
    class Provider:
        def __init__(self, identity, values):
            self.identity = identity
            self.values = values

        def decide(self, family, candidates, context):
            return [
                TagDecision(path, confidence, (f"{self.identity}:{path}",), self.identity)
                for path, confidence in self.values.items()
            ]

    class Retriever:
        identity = "retriever"

        def rank(self, family, candidates, context):
            return [CandidateScore(candidate.path, 0.9, self.identity) for candidate in candidates]

    council = CouncilDecisionProvider(
        Provider("primary", {"gameplay/combat": 0.92, "gameplay/exploration": 0.9}),
        Provider("challenger", {"gameplay/combat": 0.88}),
        Retriever(),
    )
    result = TaxonomyEngine(decision_provider=council).classify(
        ClipEvidence(action="Combat while exploring"), "Unknown"
    )

    assert result.tags == ["combat"]
    decision = result.assignments[0]
    assert decision.confidence == 0.902
    assert [vote.role for vote in decision.member_votes] == [
        "primary", "challenger", "retrieval"
    ]
    assert decision.provider.startswith("council-v2")
    assert [review.path for review in result.reviews] == ["gameplay/exploration"]
    assert result.reviews[0].reason == "classifier-disagreement"


def test_council_rejects_low_confidence_agreement():
    class Provider:
        identity = "low-confidence"

        def decide(self, family, candidates, context):
            return [TagDecision("gameplay/combat", 0.79, (), self.identity)]

    class Retriever:
        identity = "retriever"

        def rank(self, family, candidates, context):
            return [CandidateScore(candidate.path, 1.0, self.identity) for candidate in candidates]

    result = TaxonomyEngine(
        decision_provider=CouncilDecisionProvider(Provider(), Provider(), Retriever())
    ).classify(ClipEvidence(action="combat"), "Unknown")

    assert result.assignments == []
