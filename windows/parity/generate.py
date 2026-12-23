"""Record answers of the Python engine for the Rust tests to compare with.

    python windows/parity/generate.py              public cases, for every package
    python windows/parity/generate.py cv-rules     public cases of one package
    python windows/parity/generate.py --private    cases from real data

Public cases go to <package>/golden and into git, so they may only hold invented
text and pictures. Private cases go to CLIPVAULT_PARITY_DIR, which must lie outside
every git work tree. They read the library backup named by CLIPVAULT_PARITY_LIBRARY
and leave out the holdout clips that CLIPVAULT_PARITY_SELECTION names. Pictures come from
CLIPVAULT_PARITY_FRAMES, if set: a folder for each clip, with the clip's file name.

Each <package>/cases.py defines public() and, if needed, private(library). Both yield
(file name, kind, input, output). The matching cases.rs answers the same kinds.
"""
from __future__ import annotations

import argparse
import csv
import importlib.util
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
PACKAGES = ("cv-core", "cv-vision", "cv-rules", "cv-library", "cv-engine")
# Clips kept back to judge the finished product. Nothing may be tuned on them.
HOLDOUT = {5, 6, 7, 8, 9, 10, 32, 38, 48, 50, 55, 57, 60, 99}


class Library:
    """A finished library, opened so that nothing can change it, without the holdout clips."""

    def __init__(self, database: Path, selection: Path):
        rows = list(csv.DictReader(selection.open(encoding="utf-8")))
        if len(rows) < max(HOLDOUT):
            raise SystemExit("The selection file is too short to name the holdout clips.")
        names = self.held = {row["filename"] for number, row in enumerate(rows, 1) if number in HOLDOUT}
        self.db = sqlite3.connect(f"{database.resolve().as_uri()}?immutable=1", uri=True)
        self.db.row_factory = sqlite3.Row
        clips = self.db.execute("SELECT id,filename,fingerprint FROM clips").fetchall()
        held = {row["fingerprint"] for row in clips if row["filename"] in names}
        self.clips = [row["id"] for row in clips if row["fingerprint"] not in held]

    def artifacts(self, stage: str):
        """(clip id, stored text) for each allowed clip. The stage may be a LIKE pattern."""
        allowed = set(self.clips)
        for row in self.db.execute(
                "SELECT clip_id,payload_json FROM artifacts WHERE stage LIKE ? ORDER BY clip_id,stage", (stage,)):
            if row["clip_id"] in allowed:
                yield row["clip_id"], row["payload_json"]

    def frames(self):
        """(clip's file name, its JPEG files) for each allowed clip that has pictures."""
        if folder := os.environ.get("CLIPVAULT_PARITY_FRAMES"):
            for clip in sorted(Path(folder).iterdir()):
                if clip.is_dir() and clip.name not in self.held:
                    yield clip.name, sorted(clip.glob("*.jpg"))


def in_git(folder: Path) -> bool:
    while not folder.exists():
        folder = folder.parent
    found = subprocess.run(["git", "-C", str(folder), "rev-parse", "--is-inside-work-tree"],
                           capture_output=True, text=True)
    return found.returncode == 0


def load(package: str):
    path = HERE / package / "cases.py"
    spec = importlib.util.spec_from_file_location(f"cases_{package.replace('-', '_')}", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def write(folder: Path, cases) -> None:
    files: dict[str, list[str]] = {}
    for name, kind, value, answer in cases:
        files.setdefault(name, []).append(json.dumps(
            {"kind": kind, "input": value, "output": answer}, separators=(",", ":"), allow_nan=False))
    folder.mkdir(parents=True, exist_ok=True)
    for name, lines in files.items():
        (folder / f"{name}.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
        print(f"{folder.name if folder.name != 'golden' else folder.parent.name}: {name}: {len(lines)} cases")


def main() -> None:
    parser = argparse.ArgumentParser(description="Record answers of the Python engine.")
    parser.add_argument("packages", nargs="*", metavar="package", help=", ".join(PACKAGES))
    parser.add_argument("--private", action="store_true", help="use real data, outside git")
    options = parser.parse_args()
    if unknown := set(options.packages) - set(PACKAGES):
        parser.error(f"unknown package: {', '.join(sorted(unknown))}")
    # The engine opens the real library unless this is set, so it always is.
    with tempfile.TemporaryDirectory(prefix="clipvault-parity-") as data:
        os.environ["CLIPVAULT_DATA_DIR"] = data
        os.environ["CLIPVAULT_FAKE_PROVIDERS"] = "1"
        sys.path[:0] = [str(HERE.parents[1] / "src"), str(HERE)]
        library = target = None
        if options.private:
            wanted = {key: os.environ.get(key) for key in (
                "CLIPVAULT_PARITY_DIR", "CLIPVAULT_PARITY_LIBRARY", "CLIPVAULT_PARITY_SELECTION")}
            if missing := [key for key, value in wanted.items() if not value]:
                parser.error(f"set {', '.join(missing)} first")
            target, database, selection = (Path(value).expanduser().resolve() for value in wanted.values())
            if in_git(target):
                parser.error("CLIPVAULT_PARITY_DIR lies inside a git work tree. Real data must stay out of git")
            library = Library(database, selection)
        for package in options.packages or PACKAGES:
            module = load(package)
            if not options.private:
                write(HERE / package / "golden", module.public())
            elif hasattr(module, "private"):
                write(target / package, module.private(library))


if __name__ == "__main__":
    main()
