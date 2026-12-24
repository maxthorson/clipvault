"""Keep the made-up answers of the test models out of real libraries.

CLIPVAULT_FAKE_PROVIDERS=1 is for tests and interface work. Only a library that was
started with the test models may use them, and a real engine throws their results away.
"""
from __future__ import annotations

from pathlib import Path

MARK = "testModels"
_MODEL_STAGES = "('transcript','vision','game-identification','embedding')"


def standard_folders() -> tuple[Path, Path]:
    """Where the app keeps the library: the current name, then the earlier one."""
    support = Path.home() / "Library" / "Application Support"
    return support / "Clipvault", support / "ClipVault"


def refusal(storage) -> str:
    """Why the test models may not be used here, or nothing."""
    if storage.data_dir in [folder.resolve() for folder in standard_folders()]:
        return "This is the app's own library. Set CLIPVAULT_DATA_DIR to a temporary folder to use test models."
    with storage.connect() as db:
        if db.execute(f"SELECT 1 FROM artifacts WHERE stage IN {_MODEL_STAGES} AND provider<>'fake' LIMIT 1").fetchone():
            return "This library holds results from the real models."
        if not storage.get_setting(MARK, False) and db.execute("SELECT 1 FROM clips LIMIT 1").fetchone():
            return "This library was not started with test models."
    return ""


def discard_results(storage) -> int:
    """Remove everything the test models made, and queue the clips that showed it.

    Files, folders, favorites and names stay. Results the real models made earlier come
    back into use. Returns how many clips have to be analyzed again.
    """
    with storage.connect() as db:
        if not db.execute("SELECT 1 FROM artifacts WHERE provider='fake' LIMIT 1").fetchone():
            return 0
        db.execute("BEGIN IMMEDIATE")
        clips = [(row[0],) for row in db.execute(f"""
            SELECT DISTINCT clip_id FROM artifacts WHERE provider='fake' AND id IN
            (SELECT MAX(id) FROM artifacts WHERE stage IN {_MODEL_STAGES} GROUP BY clip_id,stage)""").fetchall()]
        db.execute("DELETE FROM artifacts WHERE provider='fake'")
        # The summary and tags name the models they were made from.
        db.execute("DELETE FROM artifacts WHERE stage='synthesis' AND instr(prompt_version,'|fake|')")
        db.executemany("DELETE FROM artifacts WHERE clip_id=? AND stage IN ('taxonomy','taxonomy-shadow')", clips)
        db.executemany("DELETE FROM tag_assignments WHERE clip_id=?", clips)
        db.executemany("""UPDATE clips SET transcript='',summary='',tags='',onscreen_text='',
            characters='',locations='',notable='' WHERE id=?""", clips)
        db.executemany("DELETE FROM clips_fts WHERE clip_id=?", clips)
        db.executemany("""UPDATE jobs SET state='queued',error_code='',error_message='',
            updated_at=CURRENT_TIMESTAMP WHERE clip_id=? AND state='complete'""", clips)
    return len(clips)


def repair(storage, log) -> None:
    """Called when an engine with real models opens a library."""
    def clips(count):
        return f"{count} clip{'s' if count != 1 else ''}"

    if count := discard_results(storage):
        log.add("warning", "library", "test_results_removed",
                f"The transcript and description of {clips(count)} came from test models, so they were removed. "
                "Scan the library to analyze them again.",
                "Clip files, folders and favorites were not changed.", action="rescan")
    if storage.get_setting(MARK, False):
        storage.set_setting(MARK, False)
