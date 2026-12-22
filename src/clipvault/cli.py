from __future__ import annotations

import argparse
import json
import os
import sys
from collections import Counter
from pathlib import Path
from typing import Any, Sequence, TextIO

from clipvault.domain import JobState
from clipvault.server import Backend, default_data_dir, fake_provider_factory
from clipvault.storage import Storage


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="clipvault",
        description="Index and search game clips with the standalone Clipvault engine.",
    )
    parser.add_argument("--data-dir", type=Path, default=default_data_dir())
    parser.add_argument("--json", action="store_true", help="Write machine-readable JSON.")
    commands = parser.add_subparsers(dest="command", required=True)

    commands.add_parser("status", help="Show engine, library, queue, and model status.")

    configure = commands.add_parser("configure", help="Configure the source clip folder.")
    configure.add_argument("clips_folder", type=Path)
    configure.add_argument(
        "--game-bundle-id",
        action="append",
        default=None,
        help="macOS game bundle identifier; repeat for multiple games.",
    )

    scan = commands.add_parser("scan", help="Discover completed clips in a source folder.")
    scan.add_argument("folder", type=Path, nargs="?")

    index = commands.add_parser("index", help="Process queued clips locally.")
    index.add_argument(
        "--scan",
        action="store_true",
        help="Scan the configured folder immediately before indexing.",
    )
    index.add_argument("--folder", type=Path, help="Source folder to save and scan first.")

    jobs = commands.add_parser("jobs", help="List durable indexing jobs.")
    jobs.add_argument(
        "--state",
        action="append",
        choices=[state.value for state in JobState],
        help="Filter by job state; repeat to include multiple states.",
    )

    search = commands.add_parser("search", help="Search indexed clips.")
    search.add_argument("query")
    search.add_argument("--limit", type=int, default=20)

    models = commands.add_parser("models", help="Inspect or download local models.")
    model_commands = models.add_subparsers(dest="models_command", required=True)
    model_commands.add_parser("status", help="Show local model readiness.")
    download = model_commands.add_parser("download", help="Download missing local models.")
    download.add_argument("keys", nargs="*", help="Optional model keys; default is all models.")
    return parser


def _make_backend(data_dir: Path) -> Backend:
    factory = fake_provider_factory if os.environ.get("CLIPVAULT_FAKE_PROVIDERS") == "1" else None
    return Backend(Storage(data_dir), factory)


def _write_json(stream: TextIO, value: Any) -> None:
    stream.write(json.dumps(value, indent=2, sort_keys=True, default=str) + "\n")


def _human_output(command: str, value: Any) -> str:
    if command == "configure":
        return f"Clip folder: {value['clipsFolder']}"
    if command == "scan":
        count = int(value.get("newCount", 0))
        return "\n".join([f"Discovered {count} new clip{'s' if count != 1 else ''}.",
                          *value.get("notices", [])])
    if command == "index":
        if not value.get("started", False):
            return f"Indexing did not start: {value.get('reason', 'unknown reason')}"
        states = Counter(job.get("state", "unknown") for job in value.get("jobs", []))
        details = ", ".join(f"{count} {state}" for state, count in sorted(states.items()))
        return f"Processed {sum(states.values())} clip{'s' if sum(states.values()) != 1 else ''}" + (
            f" ({details})." if details else "."
        )
    if command == "jobs":
        if not value:
            return "No indexing jobs."
        return "\n".join(
            f"[{job['id']}] {job['state']}: {job['filename']}"
            + (f" — {job['error_message']}" if job.get("error_message") else "")
            for job in value
        )
    if command == "search":
        if not value:
            return "No matching clips."
        return "\n".join(
            f"[{clip['id']}] {clip.get('game', 'Unknown')} — {clip['filename']}\n"
            f"    {clip.get('summary', '')}"
            for clip in value
        )
    if command == "models":
        rows = value.get("models", value) if isinstance(value, dict) else value
        return "\n".join(
            f"{row['key']}: {row['state']} — {row['display_name']}" for row in rows
        )
    if command == "status":
        jobs = ", ".join(
            f"{state}={count}" for state, count in sorted(value["jobs"].items())
        ) or "none"
        ready = sum(row["state"] == "ready" for row in value["models"])
        return "\n".join((
            f"Data: {value['dataDir']}",
            f"Clip folder: {value['settings'].get('clipsFolder') or 'not configured'}",
            f"Indexed clips: {value['library']['clipCount']}",
            f"Jobs: {jobs}",
            f"Models ready: {ready}/{len(value['models'])}",
            f"FFmpeg: {'ready' if value['system']['ffmpeg'] else 'missing'}",
        ))
    return str(value)


def run(
    argv: Sequence[str] | None = None,
    *,
    backend: Backend | None = None,
    stdout: TextIO = sys.stdout,
    stderr: TextIO = sys.stderr,
) -> int:
    args = _parser().parse_args(argv)
    backend = backend or _make_backend(args.data_dir)
    backend.emit = lambda event, payload: stderr.write(
        json.dumps({"event": event, "payload": payload}, separators=(",", ":")) + "\n"
    )

    if args.command == "status":
        jobs = backend.dispatch("listJobs", {})
        value = {
            "dataDir": str(backend.storage.data_dir),
            "system": backend.dispatch("getSystemStatus", {}),
            "settings": backend.dispatch("getSettings", {}),
            "library": backend.dispatch("getLibraryStats", {}),
            "jobs": dict(Counter(job["state"] for job in jobs)),
            "models": backend.dispatch("getModelStatus", {}),
        }
    elif args.command == "configure":
        folder = args.clips_folder.expanduser().resolve()
        if not folder.is_dir():
            raise ValueError(f"clip folder does not exist: {folder}")
        settings: dict[str, Any] = {"clipsFolder": str(folder)}
        if args.game_bundle_id is not None:
            settings["gameBundleIDs"] = list(dict.fromkeys(args.game_bundle_id))
        value = backend.dispatch("updateSettings", settings)
    elif args.command == "scan":
        params = {"assumeStable": True}
        if args.folder is not None:
            params["folder"] = str(args.folder.expanduser().resolve())
        value = backend.dispatch("scanLibrary", params)
    elif args.command == "index":
        folder = args.folder.expanduser().resolve() if args.folder else None
        if folder is not None:
            if not folder.is_dir():
                raise ValueError(f"clip folder does not exist: {folder}")
            backend.dispatch("updateSettings", {"clipsFolder": str(folder)})
        if args.scan or folder is not None:
            backend.dispatch("scanLibrary", {
                "folder": str(folder) if folder else "",
                "assumeStable": True,
            })
        value = backend.dispatch("processQueueNow", {})
    elif args.command == "jobs":
        value = backend.dispatch("listJobs", {"states": args.state} if args.state else {})
    elif args.command == "search":
        if args.limit < 1:
            raise ValueError("search limit must be positive")
        value = backend.dispatch("search", {"query": args.query, "limit": args.limit})
    elif args.command == "models" and args.models_command == "status":
        value = backend.dispatch("getModelStatus", {})
    elif args.command == "models" and args.models_command == "download":
        value = backend.dispatch("downloadModels", {"keys": args.keys or None})
    else:  # pragma: no cover - argparse prevents this branch.
        raise ValueError(f"unsupported command: {args.command}")

    if args.json:
        _write_json(stdout, value)
    else:
        stdout.write(_human_output(args.command, value) + "\n")
    return 0


def main() -> int:
    try:
        return run()
    except (OSError, RuntimeError, ValueError, KeyError) as error:
        print(f"clipvault: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
