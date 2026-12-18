from __future__ import annotations

import json
import re
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Protocol

from clipvault.domain import ClipEvidence


TAXONOMY_VERSION = "controlled-visual-v3"
COUNCIL_TAXONOMY_VERSION = "controlled-visual-council-v2"
DECISION_PROVIDER_ID = "keyword-decision-v1"


@dataclass(frozen=True, slots=True)
class TagDefinition:
    path: str
    aliases: tuple[str, ...]
    minimum_confidence: float = 0.8

    @property
    def family(self) -> str:
        return self.path.split("/", 1)[0]

    @property
    def name(self) -> str:
        return self.path.rsplit("/", 1)[-1]


@dataclass(frozen=True, slots=True)
class TagDecision:
    path: str
    confidence: float
    evidence: tuple[str, ...]
    provider: str = DECISION_PROVIDER_ID
    member_votes: tuple["DecisionVote", ...] = ()


@dataclass(frozen=True, slots=True)
class DecisionVote:
    path: str
    confidence: float
    provider: str
    role: str
    evidence: tuple[str, ...] = ()


@dataclass(frozen=True, slots=True)
class CandidateScore:
    path: str
    score: float
    provider: str


@dataclass(frozen=True, slots=True)
class DecisionReview:
    family: str
    path: str
    reason: str
    member_votes: tuple[DecisionVote, ...]


@dataclass(frozen=True, slots=True)
class TagProposal:
    normalized_name: str
    parent_path: str
    definition: str
    aliases: tuple[str, ...] = ()
    evidence: tuple[str, ...] = ()
    state: str = "proposed"


@dataclass(slots=True)
class TaxonomyResult:
    version: str
    assignments: list[TagDecision] = field(default_factory=list)
    proposals: list[TagProposal] = field(default_factory=list)
    reviews: list[DecisionReview] = field(default_factory=list)

    @property
    def tags(self) -> list[str]:
        return list(dict.fromkeys(decision.path.rsplit("/", 1)[-1] for decision in self.assignments))

    def to_dict(self) -> dict:
        return {
            "version": self.version,
            "tags": self.tags,
            "assignments": [asdict(value) for value in self.assignments],
            "proposals": [asdict(value) for value in self.proposals],
            "reviews": [asdict(value) for value in self.reviews],
        }


@dataclass(frozen=True, slots=True)
class EvidenceContext:
    game: str
    fields: dict[str, tuple[str, ...]]

    @classmethod
    def from_clip(cls, evidence: ClipEvidence, game: str) -> "EvidenceContext":
        return cls(game=game, fields={
            "scene": (evidence.scene,),
            "action": (evidence.action,),
            "characters": tuple(evidence.characters),
            "locations": tuple(evidence.locations),
            "onscreen_text": tuple(evidence.onscreen_text),
            "notable": tuple(evidence.notable),
            "tags": tuple(evidence.tags),
        })


class DecisionProvider(Protocol):
    identity: str

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]: ...


class CandidateRetriever(Protocol):
    identity: str

    def rank(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[CandidateScore]: ...


class NoveltyProvider(Protocol):
    identity: str

    def propose(
        self, context: EvidenceContext, assignments: tuple[TagDecision, ...]
    ) -> list[TagProposal]: ...


class NoopNoveltyProvider:
    """Safe MVP default: no generative provider means no new tag proposals."""

    identity = "none"

    def propose(
        self, context: EvidenceContext, assignments: tuple[TagDecision, ...]
    ) -> list[TagProposal]:
        return []


class CouncilDecisionProvider:
    """Require agreement between two classifiers, with retrieval as supporting evidence.

    The retriever narrows large families and contributes a small amount to the
    final confidence, but it is deliberately not treated as a third classifier.
    Disagreements produce no assignment and therefore remain available to the
    governed novelty/review path.
    """

    def __init__(
        self,
        primary: DecisionProvider,
        challenger: DecisionProvider,
        retriever: CandidateRetriever,
        *,
        max_candidates: int = 32,
        primary_weight: float = 0.5,
        challenger_weight: float = 0.4,
        retrieval_weight: float = 0.1,
    ):
        if max_candidates < 1:
            raise ValueError("max_candidates must be positive")
        if abs(primary_weight + challenger_weight + retrieval_weight - 1.0) > 1e-9:
            raise ValueError("council weights must sum to 1")
        self.primary = primary
        self.challenger = challenger
        self.retriever = retriever
        self.max_candidates = max_candidates
        self.weights = (primary_weight, challenger_weight, retrieval_weight)
        self.identity = (
            f"council-v2[{primary.identity}|{challenger.identity}|{retriever.identity}]"
        )
        self.last_reviews: list[DecisionReview] = []

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
        self.last_reviews = []
        ranked = self.retriever.rank(family, candidates, context)
        valid_paths = {candidate.path for candidate in candidates}
        support = {
            value.path: max(0.0, min(1.0, float(value.score)))
            for value in ranked
            if value.path in valid_paths
        }
        shortlist_paths = {
            value.path
            for value in sorted(
                (value for value in ranked if value.path in valid_paths),
                key=lambda value: value.score,
                reverse=True,
            )[: self.max_candidates]
        }
        # A broken or empty retriever must not prevent the classifiers from
        # operating; small families also remain intact.
        shortlist = tuple(
            candidate for candidate in candidates
            if not shortlist_paths or candidate.path in shortlist_paths
        )
        primary = self._strongest(self.primary.decide(family, shortlist, context), valid_paths)
        challenger = self._strongest(
            self.challenger.decide(family, shortlist, context), valid_paths
        )
        primary_weight, challenger_weight, retrieval_weight = self.weights
        accepted = []
        for candidate in shortlist:
            first = primary.get(candidate.path)
            second = challenger.get(candidate.path)
            if first is None or second is None:
                present = tuple(
                    vote for vote in (
                        self._vote(first, "primary"),
                        self._vote(second, "challenger"),
                        DecisionVote(
                            candidate.path, support.get(candidate.path, 0.0),
                            self.retriever.identity, "retrieval",
                        ),
                    )
                    if vote is not None
                )
                if first is not None or second is not None:
                    self.last_reviews.append(DecisionReview(
                        family, candidate.path, "classifier-disagreement", present
                    ))
                continue
            retrieval_score = support.get(candidate.path, 0.0)
            if (
                first.confidence < candidate.minimum_confidence
                or second.confidence < candidate.minimum_confidence
            ):
                self.last_reviews.append(DecisionReview(
                    family, candidate.path, "member-confidence-below-threshold", (
                        self._vote(first, "primary"),
                        self._vote(second, "challenger"),
                        DecisionVote(
                            candidate.path, retrieval_score, self.retriever.identity, "retrieval"
                        ),
                    )
                ))
                continue
            confidence = (
                primary_weight * first.confidence
                + challenger_weight * second.confidence
                + retrieval_weight * retrieval_score
            )
            if confidence < candidate.minimum_confidence:
                self.last_reviews.append(DecisionReview(
                    family, candidate.path, "combined-confidence-below-threshold", (
                        self._vote(first, "primary"),
                        self._vote(second, "challenger"),
                        DecisionVote(
                            candidate.path, retrieval_score, self.retriever.identity, "retrieval"
                        ),
                    )
                ))
                continue
            votes = (
                DecisionVote(
                    candidate.path, first.confidence, first.provider, "primary", first.evidence
                ),
                DecisionVote(
                    candidate.path, second.confidence, second.provider, "challenger", second.evidence
                ),
                DecisionVote(
                    candidate.path, retrieval_score, self.retriever.identity, "retrieval"
                ),
            )
            evidence = tuple(dict.fromkeys(
                (*first.evidence, *second.evidence, f"retrieval:{retrieval_score:.3f}")
            ))[:12]
            accepted.append(TagDecision(
                path=candidate.path,
                confidence=round(confidence, 3),
                evidence=evidence,
                provider=self.identity,
                member_votes=votes,
            ))
        return accepted

    @staticmethod
    def _vote(decision: TagDecision | None, role: str) -> DecisionVote | None:
        if decision is None:
            return None
        return DecisionVote(
            decision.path, decision.confidence, decision.provider, role, decision.evidence
        )

    @staticmethod
    def _strongest(
        decisions: list[TagDecision], valid_paths: set[str]
    ) -> dict[str, TagDecision]:
        values: dict[str, TagDecision] = {}
        for decision in decisions:
            if decision.path not in valid_paths or not 0.0 <= decision.confidence <= 1.0:
                continue
            current = values.get(decision.path)
            if current is None or decision.confidence > current.confidence:
                values[decision.path] = decision
        return values


FIELD_WEIGHTS = {
    "onscreen_text": 0.95,
    "action": 0.9,
    "scene": 0.86,
    "notable": 0.84,
    "tags": 0.82,
    "locations": 0.82,
    "characters": 0.8,
}


BASE_GAME_PRIORS: dict[str, dict[str, float]] = {
    "astroneer": {"perspective/third-person": 0.92},
    "among us": {
        "gameplay/social-deduction": 0.98,
        "perspective/top-down": 0.95,
    },
}


def _game_key(value: str) -> str:
    return re.sub(r"[^a-z0-9]+", " ", value.casefold()).strip()


def _load_game_priors() -> dict[str, dict[str, float]]:
    profiles = {key: dict(value) for key, value in BASE_GAME_PRIORS.items()}
    path = Path(__file__).with_name("game_profiles_v1.json")
    if not path.is_file():
        return profiles
    data = json.loads(path.read_text(encoding="utf-8"))
    for game, value in data.get("games", {}).items():
        priors = value.get("priors", {}) if isinstance(value, dict) else {}
        profiles.setdefault(_game_key(game), {}).update({
            str(tag): float(confidence)
            for tag, confidence in priors.items()
            if isinstance(tag, str) and isinstance(confidence, (int, float))
        })
    return profiles


GAME_PRIORS = _load_game_priors()


EVENT_EXTRA_FIELDS: dict[str, set[str]] = {
    # These concepts are commonly visible as UI/state rather than described as
    # an action. Other events stay limited to action and readable screen text.
    "event/dialogue": {"scene", "notable", "locations"},
    "event/objective": {"notable"},
}


def _contains(value: str, alias: str) -> bool:
    pattern = r"(?<![a-z0-9])" + re.escape(alias.casefold()) + r"(?![a-z0-9])"
    return re.search(pattern, value.casefold()) is not None


def _slug(value: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", value.casefold()).strip("-")


class KeywordDecisionProvider:
    """Deterministic local baseline implementing the decision-provider seam."""

    identity = DECISION_PROVIDER_ID

    def decide(
        self, family: str, candidates: tuple[TagDefinition, ...], context: EvidenceContext
    ) -> list[TagDecision]:
        priors = GAME_PRIORS.get(_game_key(context.game), {})
        decisions = []
        for candidate in candidates:
            matches: list[tuple[float, str]] = []
            prior = priors.get(candidate.path)
            if prior is not None:
                matches.append((prior, f"game-context:{context.game}"))
            for field_name, values in context.fields.items():
                event_fields = {"action", "onscreen_text"} | EVENT_EXTRA_FIELDS.get(
                    candidate.path, set()
                )
                if family == "event" and field_name not in event_fields:
                    continue
                weight = FIELD_WEIGHTS[field_name]
                for value in values:
                    for alias in candidate.aliases:
                        if _contains(value, alias):
                            matches.append((weight, f"{field_name}:{alias}"))
                            break
            if not matches:
                continue
            confidence = min(0.99, max(score for score, _ in matches) + 0.02 * (len(matches) - 1))
            if confidence >= candidate.minimum_confidence:
                decisions.append(TagDecision(
                    path=candidate.path,
                    confidence=round(confidence, 3),
                    evidence=tuple(dict.fromkeys(item for _, item in matches))[:8],
                    provider=self.identity,
                ))
        return decisions


DEFAULT_TAGS = (
    TagDefinition("gameplay/combat", ("combat", "fighting", "shooting", "attacking")),
    TagDefinition(
        "gameplay/exploration",
        ("exploration", "exploring", "explores", "discovering", "traversal", "traverses"),
    ),
    TagDefinition("gameplay/driving", ("driving", "driving vehicle", "rover movement")),
    TagDefinition(
        "gameplay/building",
        ("construction", "placing blocks", "build fight", "building edits"),
    ),
    TagDefinition("gameplay/platforming", ("platforming", "obstacle course")),
    TagDefinition("gameplay/puzzle", ("puzzle", "solving")),
    TagDefinition(
        "gameplay/card-game",
        ("card game", "playing cards", "deck building", "blackjack"),
    ),
    TagDefinition("gameplay/social-deduction", ("social deduction",)),
    TagDefinition(
        "gameplay/menu",
        (
            "menu", "main menu", "settings menu", "character menu", "buy menu", "shop menu",
            "lobby", "locker", "storefront", "selection screen",
        ),
    ),
    TagDefinition("gameplay/loading", ("loading screen", "loading")),
    TagDefinition("gameplay/desktop", ("desktop capture", "desktop ui")),
    TagDefinition("perspective/first-person", ("first person", "first-person")),
    TagDefinition("perspective/third-person", ("third person", "third-person")),
    TagDefinition("perspective/top-down", ("top down", "top-down")),
    TagDefinition("perspective/side-view", ("side view", "side-view")),
    TagDefinition("perspective/cockpit", ("cockpit", "driver view", "dashboard", "steering wheel")),
    TagDefinition("perspective/desktop-ui", ("desktop ui", "desktop capture")),
    TagDefinition("perspective/unknown", ()),
    TagDefinition("mode/solo", ("solo", "single player", "single-player")),
    TagDefinition("mode/co-op", ("co-op", "cooperative")),
    TagDefinition("mode/team-pvp", ("team pvp", "team-pvp")),
    TagDefinition("mode/free-for-all", ("free for all", "free-for-all")),
    TagDefinition("mode/spectating", ("spectating", "spectator")),
    TagDefinition("mode/unknown", ()),
    TagDefinition("setting/indoor", ("interior", "corridor", "storage area", "engine room", "chat room")),
    TagDefinition("setting/outdoor", ("outdoor", "planet surface", "landscape", "terrain", "forest", "field", "sky")),
    TagDefinition("setting/urban", ("urban", "city street", "city")),
    TagDefinition("setting/natural", ("natural environment", "wilderness", "cave", "mountain")),
    TagDefinition("setting/space", ("space environment", "planet surface", "space exploration", "spacecraft")),
    TagDefinition("setting/race-track", ("race track", "racetrack")),
    TagDefinition("setting/arena", ("arena",)),
    TagDefinition("setting/menu-screen", ("menu screen", "main menu", "character menu")),
    TagDefinition("setting/desktop", ("desktop capture", "desktop ui")),
    TagDefinition("setting/unknown", ()),
    TagDefinition(
        "event/kill",
        (
            "kill confirmed", "eliminated", "elimination", "eliminations",
            "eliminates", "knocked out", "enemy defeated",
        ),
        0.86,
    ),
    TagDefinition(
        "event/death",
        ("dead body reported", "dead body", "you died", "death", "dies", "dying"),
        0.86,
    ),
    TagDefinition("event/assist", ("assist",)),
    TagDefinition(
        "event/win",
        ("victory", "you win", "winner", "wins", "won", "first place"),
        0.86,
    ),
    TagDefinition(
        "event/loss",
        ("defeat", "you lose", "lost round", "round is lost", "lost result"),
        0.86,
    ),
    TagDefinition(
        "event/round-start",
        ("round start", "buy phase", "next round", "another round", "new round"),
    ),
    TagDefinition(
        "event/round-end",
        (
            "round end", "round complete", "round result", "placement result",
            "round-ending",
        ),
    ),
    TagDefinition(
        "event/objective",
        (
            "new mission", "mission", "task list", "tasks completed", "task",
            "refuel station", "reboot van", "objective", "objective capture",
            "capture point", "capture", "payload", "escort",
        ),
    ),
    TagDefinition("event/vehicle-crash", ("vehicle crash", "car crash", "collision")),
    TagDefinition("event/jump", ("jumping", "jump")),
    TagDefinition("event/fall", ("falling", "fall")),
    TagDefinition(
        "event/construction",
        (
            "construction", "building placed", "placing blocks", "build fight",
            "building edits", "place a road", "place a path",
        ),
    ),
    TagDefinition("event/discovery", ("discovered", "discovery", "new area")),
    TagDefinition("event/dialogue", ("chat message", "chat room", "dialogue")),
    TagDefinition("event/inventory", ("inventory", "backpack menu")),
    TagDefinition(
        "event/scoreboard",
        (
            "scoreboard", "results screen", "result screen", "match results",
            "team stats", "team lineup",
            "voting screen", "voting begins", "who is the impostor",
        ),
    ),
    TagDefinition("event/character-select", ("character select", "character selection")),
    TagDefinition(
        "event/menu",
        (
            "main menu", "settings menu", "character menu", "buy menu", "shop menu",
            "lobby", "locker", "storefront", "selection screen",
        ),
    ),
    TagDefinition("event/loading", ("loading screen",)),
    TagDefinition("event/respawn", ("respawn", "respawning")),
    TagDefinition("event/none-observed", ()),
)


class TaxonomyEngine:
    def __init__(
        self,
        tags: tuple[TagDefinition, ...] = DEFAULT_TAGS,
        decision_provider: DecisionProvider | None = None,
        novelty_provider: NoveltyProvider | None = None,
        version: str = TAXONOMY_VERSION,
    ):
        self.tags = tags
        self.decision_provider = decision_provider or KeywordDecisionProvider()
        self.novelty_provider = novelty_provider or NoopNoveltyProvider()
        self.version = version

    def definition(self) -> dict:
        return {
            "version": self.version,
            "decision_provider": self.decision_provider.identity,
            "novelty_provider": self.novelty_provider.identity,
            "tags": [asdict(tag) for tag in self.tags],
        }

    def classify(self, evidence: ClipEvidence, game: str) -> TaxonomyResult:
        context = EvidenceContext.from_clip(evidence, game)
        families = list(dict.fromkeys(tag.family for tag in self.tags))
        assignments = []
        reviews = []
        for family in families:
            candidates = tuple(tag for tag in self.tags if tag.family == family)
            decisions = self.decision_provider.decide(family, candidates, context)
            reviews.extend(getattr(self.decision_provider, "last_reviews", ()))
            if family == "perspective" and decisions:
                game_priors = [
                    value for value in decisions
                    if any(item.startswith("game-context:") for item in value.evidence)
                ]
                if game_priors:
                    decisions = game_priors
                else:
                    strongest = max(value.confidence for value in decisions)
                    decisions = [
                        value for value in decisions if value.confidence == strongest
                    ]
            if family == "mode" and decisions:
                decisions = [max(decisions, key=lambda value: value.confidence)]
            if family == "setting":
                exclusive = {
                    "setting/indoor", "setting/outdoor", "setting/menu-screen", "setting/desktop"
                }
                base = [value for value in decisions if value.path in exclusive]
                modifiers = [value for value in decisions if value.path not in exclusive]
                game_prior_base = [
                    value for value in base
                    if any(item.startswith("game-context:") for item in value.evidence)
                ]
                selected_base = (
                    game_prior_base
                    if game_prior_base
                    else ([max(base, key=lambda value: value.confidence)] if base else [])
                )
                decisions = modifiers + selected_base
            assignments.extend(decisions)
        proposals = self._govern_proposals(
            self.novelty_provider.propose(context, tuple(assignments)), families
        )
        return TaxonomyResult(self.version, assignments, proposals, reviews)

    def _govern_proposals(
        self, proposals: list[TagProposal], families: list[str]
    ) -> list[TagProposal]:
        existing = {
            _slug(value)
            for tag in self.tags
            for value in (tag.name, *tag.aliases)
            if value
        }
        rejected = {"game", "gaming", "clip", "moment", "thing", "unknown", "other"}
        accepted = []
        seen = set()
        for proposal in proposals:
            name = _slug(proposal.normalized_name)
            parent = _slug(proposal.parent_path)
            if (
                not 2 <= len(name) <= 48
                or name in rejected
                or name in existing
                or name in seen
                or parent not in families
                or not proposal.definition.strip()
            ):
                continue
            seen.add(name)
            accepted.append(TagProposal(
                normalized_name=name,
                parent_path=parent,
                definition=proposal.definition.strip()[:200],
                aliases=tuple(dict.fromkeys(_slug(value) for value in proposal.aliases if _slug(value)))[:8],
                evidence=tuple(dict.fromkeys(proposal.evidence))[:8],
                state="proposed",
            ))
            if len(accepted) >= 5:
                break
        return accepted
