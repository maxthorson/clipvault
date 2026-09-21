from clipvault.domain import ClipEvidence
from clipvault.taxonomy import TagProposal, TaxonomyEngine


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
        "exploration", "driving", "third-person", "outdoor", "space", "objective"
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
