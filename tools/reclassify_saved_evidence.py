#!/usr/bin/env python3
"""Apply the governed taxonomy to saved vision evidence without rerunning MLX."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
if str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))

from clipvault.domain import ClipEvidence, ProviderIdentity
from clipvault.model_downloads import ModelDownloadManager
from clipvault.storage import Storage
from clipvault.taxonomy import COUNCIL_TAXONOMY_VERSION, CouncilDecisionProvider, TaxonomyEngine


def build_taxonomy(provider: str, models_root: Path) -> TaxonomyEngine:
    if provider == "keyword":
        return TaxonomyEngine()
    from clipvault.decision_providers import (
        EmbeddingCandidateRetriever,
        GLiClassDecisionProvider,
        LayaMLXDecisionProvider,
    )
    from clipvault.providers.mlx import MLXEmbeddingProvider

    manager = ModelDownloadManager(models_root)
    embeddings = MLXEmbeddingProvider(manager.local_path("embedding"))
    council = CouncilDecisionProvider(
        LayaMLXDecisionProvider(manager.local_path("decision-primary")),
        GLiClassDecisionProvider(manager.local_path("decision-challenger")),
        EmbeddingCandidateRetriever(embeddings),
    )
    return TaxonomyEngine(
        decision_provider=council, version=COUNCIL_TAXONOMY_VERSION
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--data-dir", type=Path,
        default=ROOT / "evaluation" / "baseline_runs" / "data",
    )
    parser.add_argument("--clip-id", action="append", type=int, dest="clip_ids")
    parser.add_argument("--provider", choices=("keyword", "council"), default="keyword")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument(
        "--models-root", type=Path,
        default=Path.home() / "Library" / "Application Support" / "ClipVault" / "models",
    )
    args = parser.parse_args()

    storage = Storage(args.data_dir)
    taxonomy = build_taxonomy(args.provider, args.models_root)
    if not args.dry_run:
        storage.register_taxonomy(taxonomy.version, taxonomy.definition())
    with storage.connect() as connection:
        sql = """SELECT c.* FROM clips c JOIN jobs j ON j.clip_id=c.id
        WHERE j.state='complete'"""
        params: list[int] = []
        if args.clip_ids:
            sql += f" AND c.id IN ({','.join('?' for _ in args.clip_ids)})"
            params.extend(args.clip_ids)
        sql += " ORDER BY c.id"
        clips = [dict(row) for row in connection.execute(sql, params)]

    output = []
    identity = ProviderIdentity("clipvault-taxonomy", taxonomy.decision_provider.identity)
    for clip in clips:
        artifact = storage.get_artifact(clip["id"], "vision")
        if not artifact:
            output.append({"clip_id": clip["id"], "state": "missing-vision"})
            continue
        payload = artifact["payload"]
        evidence = ClipEvidence(**{
            key: payload[key]
            for key in ClipEvidence.__dataclass_fields__
            if key in payload
        })
        result = taxonomy.classify(evidence, clip["game"])
        rendered = result.to_dict()
        if not args.dry_run:
            storage.replace_tag_assignments(clip["id"], taxonomy.version, rendered["assignments"])
            storage.record_tag_proposals(clip["id"], taxonomy.version, rendered["proposals"])
            storage.put_artifact(
                clip["id"], "taxonomy", clip["fingerprint"], identity, rendered,
                prompt_version=taxonomy.version,
            )
            storage.update_clip_tags(clip["id"], result.tags)
        output.append({
            "clip_id": clip["id"],
            "filename": clip["filename"],
            "state": "classified",
            "tags": result.tags,
            "assignments": rendered["assignments"],
            "reviews": rendered["reviews"],
            "proposal_count": len(result.proposals),
        })
    print(json.dumps({"taxonomy": taxonomy.version, "clips": output}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
