from __future__ import annotations

import json
import os
import re
import sqlite3
import struct
import unicodedata
from collections import Counter
from pathlib import Path
from typing import Any, Iterable

from clipvault import PIPELINE_VERSION, activity, details, organize, speech
from clipvault.domain import JobState, ProviderIdentity
from clipvault.media import CLEAR_PICTURE, picture_detail


SCHEMA_VERSION = 5
FAVORITES = "(SELECT id FROM folders WHERE kind='favorites')"


class _ClosingConnection(sqlite3.Connection):
    """Commit or roll back a context block, then release its file handle."""

    def __exit__(self, exc_type, exc_value, traceback):  # type: ignore[no-untyped-def]
        try:
            return super().__exit__(exc_type, exc_value, traceback)
        finally:
            self.close()


# A clip in one of these is being worked on right now, or was when the engine stopped.
RUNNING_STATES = (
    JobState.PROBING, JobState.EXTRACTING_FRAMES, JobState.ANALYZING_VISION, JobState.EXTRACTING_AUDIO,
    JobState.TRANSCRIBING, JobState.SYNTHESIZING, JobState.EMBEDDING,
)


def _filled(path: Path) -> bool:
    try:
        return path.stat().st_size > 0
    except OSError:
        return False


def _still_there(row, other: Path) -> bool:
    """Whether a clip's own file is unchanged, and `other` is a second file."""
    own = Path(row["filepath"])
    try:
        stat = own.stat()
        renamed = str(own).casefold() == str(other.resolve()).casefold() and own.samefile(other)
    except OSError:
        return False
    # On a Mac, Clip.mp4 still opens after it was renamed to clip.mp4.
    return stat.st_size == row["size"] and stat.st_mtime == row["mtime"] and not renamed


class Storage:
    def __init__(self, data_dir: Path):
        self.data_dir = data_dir.expanduser().resolve()
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.db_path = self.data_dir / "clipvault.sqlite3"
        (self.data_dir / "thumbnails").mkdir(exist_ok=True)
        (self.data_dir / "temp").mkdir(exist_ok=True)
        (self.data_dir / "logs").mkdir(exist_ok=True)
        self.migrate()
        self.recover_interrupted_jobs()

    def connect(self) -> sqlite3.Connection:
        connection = sqlite3.connect(self.db_path, timeout=30, factory=_ClosingConnection)
        connection.row_factory = sqlite3.Row
        connection.execute("PRAGMA journal_mode=WAL")
        connection.execute("PRAGMA foreign_keys=ON")
        connection.execute("PRAGMA synchronous=NORMAL")
        return connection

    @staticmethod
    def _step(connection: sqlite3.Connection, script: str) -> None:
        """Apply one schema version completely, or not at all if another engine just did."""
        target = int(re.search(r"user_version=(\d+)", script)[1])
        connection.execute("BEGIN IMMEDIATE")
        if connection.execute("PRAGMA user_version").fetchone()[0] < target:
            for statement in filter(str.strip, script.split(";")):
                connection.execute(statement)
        connection.commit()

    def migrate(self) -> None:
        with self.connect() as connection:
            version = connection.execute("PRAGMA user_version").fetchone()[0]
            if version > SCHEMA_VERSION:
                raise RuntimeError(f"database schema {version} is newer than supported {SCHEMA_VERSION}")
            if version == 0:
                self._step(connection, """
                    CREATE TABLE settings (
                        key TEXT PRIMARY KEY,
                        value_json TEXT NOT NULL
                    );
                    CREATE TABLE clips (
                        id INTEGER PRIMARY KEY,
                        fingerprint TEXT UNIQUE NOT NULL,
                        filepath TEXT UNIQUE NOT NULL,
                        filename TEXT NOT NULL,
                        size INTEGER NOT NULL,
                        mtime REAL NOT NULL,
                        game TEXT NOT NULL DEFAULT 'Unknown',
                        duration REAL NOT NULL DEFAULT 0,
                        transcript TEXT NOT NULL DEFAULT '',
                        summary TEXT NOT NULL DEFAULT '',
                        tags TEXT NOT NULL DEFAULT '',
                        onscreen_text TEXT NOT NULL DEFAULT '',
                        characters TEXT NOT NULL DEFAULT '',
                        locations TEXT NOT NULL DEFAULT '',
                        notable TEXT NOT NULL DEFAULT '',
                        thumbnail_path TEXT NOT NULL DEFAULT '',
                        availability TEXT NOT NULL DEFAULT 'available',
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                    );
                    CREATE TABLE jobs (
                        id INTEGER PRIMARY KEY,
                        clip_id INTEGER NOT NULL UNIQUE REFERENCES clips(id) ON DELETE CASCADE,
                        state TEXT NOT NULL,
                        attempt_count INTEGER NOT NULL DEFAULT 0,
                        error_code TEXT NOT NULL DEFAULT '',
                        error_message TEXT NOT NULL DEFAULT '',
                        pipeline_version TEXT NOT NULL,
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                    );
                    CREATE TABLE artifacts (
                        id INTEGER PRIMARY KEY,
                        clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
                        stage TEXT NOT NULL,
                        input_fingerprint TEXT NOT NULL,
                        provider TEXT NOT NULL,
                        model_id TEXT NOT NULL,
                        model_revision TEXT NOT NULL DEFAULT '',
                        quantization TEXT NOT NULL DEFAULT '',
                        prompt_version TEXT NOT NULL DEFAULT '',
                        payload_json TEXT NOT NULL DEFAULT '{}',
                        vector BLOB,
                        dimension INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        UNIQUE(clip_id, stage, input_fingerprint, model_id, prompt_version)
                    );
                    CREATE VIRTUAL TABLE clips_fts USING fts5(
                        clip_id UNINDEXED, filename, game, transcript, summary,
                        tags, onscreen_text, characters, locations, notable,
                        tokenize='porter unicode61'
                    );
                    CREATE INDEX jobs_state_index ON jobs(state);
                    CREATE INDEX artifacts_clip_stage_index ON artifacts(clip_id, stage);
                    PRAGMA user_version=1;
                """)
                version = 1
            if version == 1:
                self._step(connection, """
                    CREATE TABLE taxonomy_versions (
                        version TEXT PRIMARY KEY,
                        definition_json TEXT NOT NULL,
                        status TEXT NOT NULL DEFAULT 'active',
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                    );
                    CREATE TABLE tag_assignments (
                        clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
                        taxonomy_version TEXT NOT NULL REFERENCES taxonomy_versions(version),
                        tag_path TEXT NOT NULL,
                        confidence REAL NOT NULL,
                        evidence_json TEXT NOT NULL DEFAULT '[]',
                        provider TEXT NOT NULL,
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        PRIMARY KEY (clip_id, taxonomy_version, tag_path)
                    );
                    CREATE TABLE tag_proposals (
                        id INTEGER PRIMARY KEY,
                        taxonomy_version TEXT NOT NULL REFERENCES taxonomy_versions(version),
                        normalized_name TEXT NOT NULL,
                        parent_path TEXT NOT NULL,
                        definition TEXT NOT NULL,
                        aliases_json TEXT NOT NULL DEFAULT '[]',
                        state TEXT NOT NULL DEFAULT 'proposed',
                        support_count INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        UNIQUE(taxonomy_version, parent_path, normalized_name)
                    );
                    CREATE TABLE tag_proposal_support (
                        proposal_id INTEGER NOT NULL REFERENCES tag_proposals(id) ON DELETE CASCADE,
                        clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
                        evidence_json TEXT NOT NULL DEFAULT '[]',
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        PRIMARY KEY (proposal_id, clip_id)
                    );
                    CREATE INDEX tag_assignments_clip_index ON tag_assignments(clip_id);
                    CREATE INDEX tag_proposals_state_index ON tag_proposals(state);
                    PRAGMA user_version=2;
                """)
                version = 2
            if version == 2:
                self._step(connection, """
                    CREATE TABLE folders (
                        id INTEGER PRIMARY KEY,
                        name TEXT NOT NULL COLLATE NOCASE UNIQUE,
                        position INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                    );
                    CREATE TABLE clip_folders (
                        folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
                        clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
                        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        PRIMARY KEY (folder_id, clip_id)
                    );
                    CREATE INDEX clip_folders_clip_index ON clip_folders(clip_id);
                    PRAGMA user_version=3;
                """)

                version = 3
            if version == 3:
                self._step(connection, """
                    CREATE TABLE IF NOT EXISTS highlights (
                        clip_id INTEGER PRIMARY KEY REFERENCES clips(id) ON DELETE CASCADE,
                        facts TEXT NOT NULL
                    );
                    PRAGMA user_version=4;
                """)
                version = 4
            if version == 4:
                self._step(connection, """
                    ALTER TABLE folders ADD COLUMN icon TEXT NOT NULL DEFAULT 'folder';
                    ALTER TABLE folders ADD COLUMN color TEXT NOT NULL DEFAULT '';
                    ALTER TABLE folders ADD COLUMN kind TEXT NOT NULL DEFAULT 'manual';
                    ALTER TABLE folders ADD COLUMN rule TEXT NOT NULL DEFAULT '';
                    UPDATE folders SET kind='favorites',icon='star',color='amber',position=-1
                        WHERE name='Favorites';
                    INSERT INTO folders(name,position,icon,color,kind)
                        SELECT 'Favorites',-1,'star','amber','favorites'
                        WHERE NOT EXISTS(SELECT 1 FROM folders WHERE kind='favorites');
                    CREATE UNIQUE INDEX folders_rule_index ON folders(rule) WHERE rule<>'';
                    CREATE UNIQUE INDEX folders_favorites_index ON folders(kind) WHERE kind='favorites';
                    CREATE TABLE IF NOT EXISTS runs (
                        id INTEGER PRIMARY KEY,
                        clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
                        started_at TEXT NOT NULL,
                        finished_at TEXT,
                        seconds REAL,
                        outcome TEXT NOT NULL DEFAULT 'running',
                        problem TEXT NOT NULL DEFAULT '',
                        stages TEXT NOT NULL DEFAULT '{}'
                    );
                    CREATE INDEX IF NOT EXISTS runs_clip_index ON runs(clip_id,id);
                    CREATE TABLE IF NOT EXISTS logs (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        at TEXT NOT NULL,
                        level TEXT NOT NULL,
                        source TEXT NOT NULL,
                        code TEXT NOT NULL,
                        message TEXT NOT NULL,
                        detail TEXT NOT NULL DEFAULT '',
                        clip_id INTEGER,
                        filename TEXT NOT NULL DEFAULT '',
                        action TEXT NOT NULL DEFAULT '',
                        count INTEGER NOT NULL DEFAULT 1,
                        batch TEXT NOT NULL DEFAULT ''
                    );
                    CREATE INDEX IF NOT EXISTS logs_repeat_index ON logs(batch,code);
                    CREATE INDEX IF NOT EXISTS logs_clip_index ON logs(clip_id,at);
                    CREATE INDEX IF NOT EXISTS logs_time_index ON logs(at,id);
                    PRAGMA user_version=5;
                """)

    def thumbnail_file(self, clip_id: int) -> Path:
        return self.data_dir / "thumbnails" / f"{clip_id}.jpg"

    def with_pictures(self, rows: list[dict], key: str = "id") -> list[dict]:
        """Point each row at its picture as it is on disk now, or at nothing.

        The stored path goes stale when the library's folder is moved or renamed.
        """
        if len(rows) < 20:
            names = {row[key] for row in rows if _filled(self.thumbnail_file(row[key]))}
        else:
            with os.scandir(self.data_dir / "thumbnails") as found:
                names = {int(entry.name[:-4]) for entry in found
                         if re.fullmatch(r"\d+\.jpg", entry.name) and entry.stat().st_size}
        for row in rows:
            if row[key] in names:
                row["thumbnail_path"] = str(self.thumbnail_file(row[key]))
            elif row["thumbnail_path"] and not _filled(Path(row["thumbnail_path"])):
                row["thumbnail_path"] = ""
        return rows

    def _pictured(self) -> list[dict[str, Any]]:
        with self.connect() as connection:
            return self.with_pictures([dict(row) for row in connection.execute(
                """SELECT id,filepath,fingerprint,duration,thumbnail_path FROM clips
                ORDER BY updated_at DESC,id DESC""")])

    def clips_without_picture(self) -> list[dict[str, Any]]:
        return [row for row in self._pictured() if not row["thumbnail_path"]]

    def dark_pictures(self) -> list[dict[str, Any]]:
        """Clips whose picture shows one shade, such as a black loading screen."""
        return [row for row in self._pictured()
                if row["thumbnail_path"] and picture_detail(Path(row["thumbnail_path"])) < CLEAR_PICTURE]

    def with_highlights(self, rows: list[dict]) -> list[dict]:
        if not rows:
            return rows
        keyed = {row["id"]: row for row in rows}
        with self.connect() as db:
            ids = list(keyed)
            for start in range(0, len(ids), 750):
                batch = ids[start:start+750]
                params = ",".join("?" for _ in batch)
                for clip_id, facts in db.execute(
                    f"SELECT clip_id,facts FROM highlights WHERE clip_id IN ({params})", batch
                ):
                    keyed[clip_id].update(json.loads(facts))
            favorites = {row[0] for row in db.execute(
                f"SELECT clip_id FROM clip_folders WHERE folder_id={FAVORITES}")}
        for clip_id, row in keyed.items():
            row["favorite"] = clip_id in favorites
        return rows

    def indexed_facts(self):
        with self.connect() as db:
            return [(row[0], row[1], json.loads(row[2])) for row in db.execute("""
                SELECT c.id,c.game,h.facts FROM highlights h JOIN clips c ON c.id=h.clip_id
                JOIN jobs j ON j.clip_id=c.id WHERE j.state='complete'
            """)]

    def recover_interrupted_jobs(self) -> int:
        values = [state.value for state in RUNNING_STATES]
        placeholders = ",".join("?" for _ in values)
        with self.connect() as connection:
            self.recovered = [dict(row) for row in connection.execute(
                f"""SELECT c.id,c.filename,c.filepath FROM jobs j JOIN clips c ON c.id=j.clip_id
                WHERE j.state IN ({placeholders}) ORDER BY j.id""", values)]
            connection.execute("UPDATE runs SET outcome='interrupted' WHERE outcome='running'")
            # A clip that was being read again keeps its earlier result. Only finished clips are searchable.
            again = connection.execute(
                f"""UPDATE jobs SET state=?,updated_at=CURRENT_TIMESTAMP WHERE state IN ({placeholders})
                AND clip_id IN (SELECT clip_id FROM clips_fts)""", (JobState.COMPLETE.value, *values)).rowcount
            cursor = connection.execute(
                f"""UPDATE jobs SET state=?,error_code='interrupted',
                error_message='Indexing was interrupted; retry will resume from saved checkpoints.',
                updated_at=CURRENT_TIMESTAMP WHERE state IN ({placeholders})""",
                (JobState.FAILED_RETRYABLE.value, *values),
            )
            return cursor.rowcount + again

    def set_setting(self, key: str, value: Any) -> None:
        with self.connect() as connection:
            connection.execute(
                "INSERT INTO settings(key,value_json) VALUES(?,?) "
                "ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
                (key, json.dumps(value)),
            )

    def get_setting(self, key: str, default: Any = None) -> Any:
        with self.connect() as connection:
            row = connection.execute("SELECT value_json FROM settings WHERE key=?", (key,)).fetchone()
        return json.loads(row[0]) if row else default

    def all_settings(self) -> dict[str, Any]:
        with self.connect() as connection:
            rows = connection.execute("SELECT key,value_json FROM settings ORDER BY key").fetchall()
        return {row["key"]: json.loads(row["value_json"]) for row in rows}

    def discover_clip(
        self,
        path: Path,
        fingerprint: str,
        *,
        requeue_unavailable: bool = False,
    ) -> tuple[int, int, bool]:
        stat = path.stat()
        resolved = str(path.resolve())
        with self.connect() as connection:
            row = connection.execute(
                "SELECT id,filepath,size,mtime,availability FROM clips WHERE fingerprint=?", (fingerprint,)
            ).fetchone()
            created = row is None
            there = connection.execute(
                """SELECT c.id,j.state FROM clips c LEFT JOIN jobs j ON j.clip_id=c.id
                WHERE c.filepath=? AND c.fingerprint!=?""", (resolved, fingerprint)).fetchone()
            replaced = False
            if there and row is None:
                # The file grew or was saved again. The clip keeps its folders, and old
                # results no longer match its fingerprint, so it is analyzed again.
                if there["state"] in RUNNING_STATES:
                    return there["id"], self._job_id(connection, there["id"]), False
                clip_id, created, replaced = there["id"], False, True
                connection.execute(
                    """UPDATE clips SET fingerprint=?,size=?,mtime=?,availability='available',
                    updated_at=CURRENT_TIMESTAMP WHERE id=?""",
                    (fingerprint, stat.st_size, stat.st_mtime, clip_id))
                connection.execute(
                    """UPDATE jobs SET state=?,error_code='',error_message='',
                    updated_at=CURRENT_TIMESTAMP WHERE clip_id=?""", (JobState.QUEUED.value, clip_id))
                self.thumbnail_file(clip_id).unlink(missing_ok=True)
            elif there:
                # Another known clip took this name. Its old owner is found again by
                # fingerprint if it turns up elsewhere.
                connection.execute("UPDATE clips SET filepath=? WHERE id=?",
                                   (f"{resolved}#replaced-{there['id']}", there["id"]))
            if row:
                clip_id = row["id"]
                if row["filepath"] != resolved and _still_there(row, path):
                    # This is a second copy. The clip stays with the file it already has.
                    path = Path(row["filepath"])
                    resolved, stat = row["filepath"], path.stat()
                # Polling a stable folder should not move old clips ahead of a fresh import.
                if (row["filepath"] != resolved or row["mtime"] != stat.st_mtime
                        or row["availability"] != "available"):
                    connection.execute(
                        "UPDATE clips SET filepath=?,filename=?,size=?,mtime=?,availability='available',updated_at=CURRENT_TIMESTAMP WHERE id=?",
                        (resolved, path.name, stat.st_size, stat.st_mtime, clip_id),
                    )
            elif not replaced:
                cursor = connection.execute(
                    "INSERT INTO clips(fingerprint,filepath,filename,size,mtime) VALUES(?,?,?,?,?)",
                    (fingerprint, resolved, path.name, stat.st_size, stat.st_mtime),
                )
                clip_id = int(cursor.lastrowid)
            job = connection.execute(
                "SELECT id,state FROM jobs WHERE clip_id=?", (clip_id,)
            ).fetchone()
            revived = False
            if job:
                job_id = job["id"]
                if requeue_unavailable and job["state"] == JobState.UNAVAILABLE.value:
                    connection.execute(
                        """UPDATE jobs SET state=?,error_code='',error_message='',
                        updated_at=CURRENT_TIMESTAMP WHERE id=?""",
                        (JobState.QUEUED.value, job_id),
                    )
                    revived = True
            else:
                cursor = connection.execute(
                    "INSERT INTO jobs(clip_id,state,pipeline_version) VALUES(?,?,?)",
                    (clip_id, JobState.QUEUED.value, PIPELINE_VERSION),
                )
                job_id = int(cursor.lastrowid)
        return clip_id, job_id, created or revived or replaced

    @staticmethod
    def _job_id(connection, clip_id):
        return int(connection.execute("SELECT id FROM jobs WHERE clip_id=?", (clip_id,)).fetchone()["id"])

    def get_job(self, job_id: int) -> dict[str, Any] | None:
        with self.connect() as connection:
            row = connection.execute(
                "SELECT j.*,c.filepath,c.filename,c.fingerprint FROM jobs j JOIN clips c ON c.id=j.clip_id WHERE j.id=?",
                (job_id,),
            ).fetchone()
        return dict(row) if row else None

    def list_jobs(
        self, states: Iterable[JobState | str] | None = None, *, job_id: int | None = None
    ) -> list[dict[str, Any]]:
        return activity.job_rows(
            self, [str(getattr(state, "value", state)) for state in states or ()], job_id)

    def outdated_jobs(self, rules: str) -> list[int]:
        """Finished clips that were read with other rules, those with the least to show first.

        They stay finished, and so stay in the library, until their turn comes. One whose
        file is away is left out, because running it would only hide the clip.
        """
        with self.connect() as connection:
            rows = connection.execute(
                """SELECT j.id,c.filepath,(SELECT prompt_version FROM artifacts WHERE clip_id=c.id AND stage='rules'
                    AND input_fingerprint=c.fingerprint ORDER BY id DESC LIMIT 1) AS used
                FROM jobs j JOIN clips c ON c.id=j.clip_id LEFT JOIN highlights h ON h.clip_id=c.id
                WHERE j.state=? ORDER BY c.game<>'Unknown',
                    COALESCE(json_array_length(h.facts,'$.events'),0)>0, c.id DESC""",
                (JobState.COMPLETE.value,)).fetchall()
        return [row["id"] for row in rows if row["used"] != rules and Path(row["filepath"]).exists()]

    def transition_job(
        self, job_id: int, state: JobState, *, error_code: str = "", error_message: str = "",
        increment_attempt: bool = False,
    ) -> None:
        attempt_sql = ",attempt_count=attempt_count+1" if increment_attempt else ""
        with self.connect() as connection:
            cursor = connection.execute(
                f"UPDATE jobs SET state=?,error_code=?,error_message=?,updated_at=CURRENT_TIMESTAMP{attempt_sql} WHERE id=?",
                (state.value, error_code, error_message, job_id),
            )
            if cursor.rowcount != 1:
                raise KeyError(f"unknown job {job_id}")

    def put_artifact(
        self, clip_id: int, stage: str, fingerprint: str, identity: ProviderIdentity,
        payload: dict[str, Any], *, prompt_version: str = "", vector: list[float] | None = None,
    ) -> None:
        blob = struct.pack(f"<{len(vector)}f", *vector) if vector else None
        with self.connect() as connection:
            connection.execute(
                """INSERT OR REPLACE INTO artifacts
                (clip_id,stage,input_fingerprint,provider,model_id,model_revision,quantization,prompt_version,payload_json,vector,dimension)
                VALUES(?,?,?,?,?,?,?,?,?,?,?)""",
                (clip_id, stage, fingerprint, identity.provider, identity.model_id,
                 identity.model_revision, identity.quantization, prompt_version,
                 json.dumps(payload), blob, len(vector) if vector else 0),
            )

    def get_artifact(self, clip_id: int, stage: str) -> dict[str, Any] | None:
        with self.connect() as connection:
            row = connection.execute(
                "SELECT * FROM artifacts WHERE clip_id=? AND stage=? ORDER BY id DESC LIMIT 1",
                (clip_id, stage),
            ).fetchone()
        if not row:
            return None
        value = dict(row)
        value["payload"] = json.loads(value.pop("payload_json"))
        return value

    def complete_clip(self, clip_id: int, metadata: dict[str, Any], vector: list[float]) -> None:
        with self.connect() as connection:
            connection.execute(
                """UPDATE clips SET game=?,duration=?,transcript=?,summary=?,tags=?,onscreen_text=?,characters=?,locations=?,notable=?,thumbnail_path=?,updated_at=CURRENT_TIMESTAMP WHERE id=?""",
                (metadata.get("game", "Unknown"), metadata.get("duration", 0),
                 metadata.get("transcript", ""), metadata.get("summary", ""),
                 metadata.get("tags", ""), metadata.get("onscreen_text", ""),
                 metadata.get("characters", ""), metadata.get("locations", ""),
                 metadata.get("notable", ""), metadata.get("thumbnail_path", ""), clip_id),
            )
            if "highlights" in metadata:
                connection.execute("INSERT OR REPLACE INTO highlights VALUES(?,?)",
                                   (clip_id, json.dumps(metadata["highlights"])))
            connection.execute("DELETE FROM clips_fts WHERE clip_id=?", (clip_id,))
            clip = connection.execute("SELECT * FROM clips WHERE id=?", (clip_id,)).fetchone()
            connection.execute(
                "INSERT INTO clips_fts VALUES(?,?,?,?,?,?,?,?,?,?)",
                (clip_id, clip["filename"], clip["game"], clip["transcript"],
                 clip["summary"], clip["tags"], clip["onscreen_text"],
                 clip["characters"], clip["locations"], clip["notable"]),
            )

    def register_taxonomy(self, version: str, definition: dict[str, Any]) -> None:
        with self.connect() as connection:
            connection.execute(
                "INSERT INTO taxonomy_versions(version,definition_json) VALUES(?,?) "
                "ON CONFLICT(version) DO UPDATE SET definition_json=excluded.definition_json",
                (version, json.dumps(definition, sort_keys=True)),
            )

    def replace_tag_assignments(
        self, clip_id: int, taxonomy_version: str, assignments: list[dict[str, Any]]
    ) -> None:
        with self.connect() as connection:
            connection.execute(
                "DELETE FROM tag_assignments WHERE clip_id=? AND taxonomy_version=?",
                (clip_id, taxonomy_version),
            )
            connection.executemany(
                """INSERT INTO tag_assignments
                (clip_id,taxonomy_version,tag_path,confidence,evidence_json,provider)
                VALUES(?,?,?,?,?,?)""",
                [
                    (
                        clip_id, taxonomy_version, value["path"], value["confidence"],
                        json.dumps(value.get("evidence", [])), value["provider"],
                    )
                    for value in assignments
                ],
            )

    def list_tag_assignments(self, clip_id: int, taxonomy_version: str) -> list[dict[str, Any]]:
        with self.connect() as connection:
            rows = connection.execute(
                """SELECT * FROM tag_assignments
                WHERE clip_id=? AND taxonomy_version=? ORDER BY tag_path""",
                (clip_id, taxonomy_version),
            ).fetchall()
        result = []
        for row in rows:
            value = dict(row)
            value["evidence"] = json.loads(value.pop("evidence_json"))
            result.append(value)
        return result

    def record_tag_proposals(
        self, clip_id: int, taxonomy_version: str, proposals: list[dict[str, Any]]
    ) -> None:
        with self.connect() as connection:
            for value in proposals:
                connection.execute(
                    """INSERT INTO tag_proposals
                    (taxonomy_version,normalized_name,parent_path,definition,aliases_json,state)
                    VALUES(?,?,?,?,?,?)
                    ON CONFLICT(taxonomy_version,parent_path,normalized_name) DO UPDATE SET
                    definition=excluded.definition,aliases_json=excluded.aliases_json,
                    updated_at=CURRENT_TIMESTAMP""",
                    (
                        taxonomy_version, value["normalized_name"], value["parent_path"],
                        value["definition"], json.dumps(value.get("aliases", [])), "proposed",
                    ),
                )
                proposal_id = connection.execute(
                    """SELECT id FROM tag_proposals
                    WHERE taxonomy_version=? AND parent_path=? AND normalized_name=?""",
                    (taxonomy_version, value["parent_path"], value["normalized_name"]),
                ).fetchone()[0]
                connection.execute(
                    """INSERT OR IGNORE INTO tag_proposal_support
                    (proposal_id,clip_id,evidence_json) VALUES(?,?,?)""",
                    (proposal_id, clip_id, json.dumps(value.get("evidence", []))),
                )
                connection.execute(
                    """UPDATE tag_proposals SET support_count=(
                    SELECT COUNT(*) FROM tag_proposal_support WHERE proposal_id=?
                    ),updated_at=CURRENT_TIMESTAMP WHERE id=?""",
                    (proposal_id, proposal_id),
                )

    def update_clip_tags(self, clip_id: int, tags: list[str]) -> None:
        rendered = ", ".join(dict.fromkeys(tags))
        with self.connect() as connection:
            connection.execute(
                "UPDATE clips SET tags=?,updated_at=CURRENT_TIMESTAMP WHERE id=?",
                (rendered, clip_id),
            )
            connection.execute("DELETE FROM clips_fts WHERE clip_id=?", (clip_id,))
            clip = connection.execute("SELECT * FROM clips WHERE id=?", (clip_id,)).fetchone()
            connection.execute(
                "INSERT INTO clips_fts VALUES(?,?,?,?,?,?,?,?,?,?)",
                (clip_id, clip["filename"], clip["game"], clip["transcript"],
                 clip["summary"], clip["tags"], clip["onscreen_text"],
                 clip["characters"], clip["locations"], clip["notable"]),
            )

    def list_folders(self) -> list[dict[str, Any]]:
        with self.connect() as connection:
            folders = [dict(row) for row in connection.execute(
                """SELECT f.*,(SELECT COUNT(*) FROM clip_folders cf
                    JOIN jobs j ON j.clip_id=cf.clip_id AND j.state='complete'
                    WHERE cf.folder_id=f.id) AS clip_count
                FROM folders f ORDER BY f.kind<>'favorites',f.position,LOWER(f.name),f.id"""
            )]
            automatic = any(folder["kind"] == "auto" for folder in folders)
            counts = Counter(rule for _, _, found in organize.finished(connection)
                             for rule in found) if automatic else {}
        for folder in folders:
            rule = folder.pop("rule")
            if folder["kind"] == "auto":
                folder["clip_count"] = counts[rule]
            folder["group"] = "mine" if folder["kind"] != "auto" else (
                "games" if rule.startswith("game:") else "moments")
        return folders

    def _folder(self, folder_id: int) -> dict[str, Any]:
        return next(folder for folder in self.list_folders() if folder["id"] == folder_id)

    @staticmethod
    def _folder_values(name: Any = None, icon: Any = None, color: Any = None) -> dict[str, str]:
        values = {}
        if name is not None:
            # Pasted control characters would break the sidebar. Joiners in emoji stay.
            shown = "".join(c for c in " ".join(str(name).split()) if unicodedata.category(c) not in {"Cc", "Cs"})
            values["name"] = shown.strip()
            if all(unicodedata.category(c) in {"Cf", "Zs"} for c in shown):
                raise ValueError("folder name cannot be empty")
            if len(values["name"]) > 80:
                raise ValueError("folder name cannot exceed 80 characters")
        if icon is not None:
            values["icon"] = str(icon) or "folder"
            if not re.fullmatch(r"[a-z0-9.]{1,60}", values["icon"]):
                raise ValueError("that folder icon cannot be used")
        if color is not None:
            values["color"] = str(color)
            if values["color"] not in organize.COLORS:
                raise ValueError("that folder color is not available")
        return values

    def create_folder(self, name: str, icon: str | None = None, color: str | None = None) -> dict[str, Any]:
        values = self._folder_values(name, icon, color)
        with self.connect() as connection:
            values["position"] = connection.execute(
                "SELECT COALESCE(MAX(position),-1)+1 FROM folders"
            ).fetchone()[0]
            try:
                folder_id = connection.execute(
                    f"INSERT INTO folders({','.join(values)}) VALUES({','.join('?' for _ in values)})",
                    list(values.values()),
                ).lastrowid
            except sqlite3.IntegrityError as error:
                raise ValueError(f'a folder named "{values["name"]}" already exists') from error
        return self._folder(folder_id)

    def update_folder(
        self, folder_id: int, name: str | None = None, icon: str | None = None, color: str | None = None
    ) -> dict[str, Any]:
        values = self._folder_values(name, icon, color)
        with self.connect() as connection:
            self._folder_kind(connection, folder_id)
            try:
                connection.execute(
                    f"UPDATE folders SET {''.join(f'{key}=?,' for key in values)}"
                    "updated_at=CURRENT_TIMESTAMP WHERE id=?", (*values.values(), folder_id),
                )
            except sqlite3.IntegrityError as error:
                raise ValueError(f'a folder named "{values["name"]}" already exists') from error
        return self._folder(folder_id)

    def rename_folder(self, folder_id: int, name: str) -> dict[str, Any]:
        return self.update_folder(folder_id, name=name)

    @staticmethod
    def _folder_kind(connection: sqlite3.Connection, folder_id: int) -> str:
        row = connection.execute("SELECT kind FROM folders WHERE id=?", (folder_id,)).fetchone()
        if not row:
            raise KeyError(f"unknown folder {folder_id}")
        return row[0]

    def delete_folder(self, folder_id: int) -> None:
        with self.connect() as connection:
            if self._folder_kind(connection, folder_id) == "favorites":
                raise ValueError("Favorites is built in and cannot be deleted.")
            connection.execute("DELETE FROM folders WHERE id=?", (folder_id,))

    def remove_auto_folders(self, folder_ids: Iterable[Any]) -> int:
        folder_ids = [i for i in folder_ids if type(i) is int and 0 < i < 2**63]
        with self.connect() as connection:
            return sum(connection.execute(
                "DELETE FROM folders WHERE id=? AND kind='auto'", (folder_id,)
            ).rowcount for folder_id in set(folder_ids))

    def _file_clip(self, clip_id: int, folder_id: int, member: bool) -> None:
        with self.connect() as connection:
            if member and not connection.execute("SELECT 1 FROM clips WHERE id=?", (clip_id,)).fetchone():
                raise KeyError(f"unknown clip {clip_id}")
            folder = connection.execute("SELECT kind FROM folders WHERE id=?", (folder_id,)).fetchone()
            if member and not folder:
                raise KeyError(f"unknown folder {folder_id}")
            if folder and folder["kind"] == "auto":
                raise ValueError("This folder fills itself, so clips cannot be added or removed by hand.")
            connection.execute(
                "INSERT OR IGNORE INTO clip_folders(folder_id,clip_id) VALUES(?,?)" if member
                else "DELETE FROM clip_folders WHERE folder_id=? AND clip_id=?", (folder_id, clip_id),
            )

    def assign_clip_to_folder(self, clip_id: int, folder_id: int) -> None:
        self._file_clip(clip_id, folder_id, True)

    def remove_clip_from_folder(self, clip_id: int, folder_id: int) -> None:
        self._file_clip(clip_id, folder_id, False)

    def set_favorite(self, clip_id: int, favorite: bool) -> None:
        with self.connect() as connection:
            if not connection.execute("SELECT 1 FROM clips WHERE id=?", (clip_id,)).fetchone():
                raise KeyError(f"unknown clip {clip_id}")
            connection.execute(
                f"INSERT OR IGNORE INTO clip_folders(folder_id,clip_id) VALUES({FAVORITES},?)" if favorite
                else f"DELETE FROM clip_folders WHERE folder_id={FAVORITES} AND clip_id=?", (clip_id,),
            )

    def library_stats(self) -> dict[str, Any]:
        with self.connect() as connection:
            clip_count = connection.execute(
                """SELECT COUNT(*) FROM clips c JOIN jobs j ON j.clip_id=c.id
                WHERE j.state=?""", (JobState.COMPLETE.value,)
            ).fetchone()[0]
        return {
            "clipCount": clip_count,
            "lastScanAt": self.get_setting("lastScanAt", ""),
        }

    def list_clips(
        self, limit: int = 100, offset: int = 0, folder_id: int | None = None
    ) -> list[dict[str, Any]]:
        sql = "SELECT c.*,j.state FROM clips c JOIN jobs j ON j.clip_id=c.id"
        params: list[Any] = []
        with self.connect() as connection:
            folder = connection.execute(
                "SELECT kind,rule FROM folders WHERE id=?", (folder_id,)).fetchone()
            if folder and folder["kind"] == "auto":
                members = [clip for clip, _, found in organize.finished(connection) if folder["rule"] in found]
                sql += " JOIN json_each(?) member ON member.value=c.id"
                params.append(json.dumps(members))
            elif folder_id is not None:
                sql += " JOIN clip_folders cf ON cf.clip_id=c.id AND cf.folder_id=?"
                params.append(folder_id)
            sql += " WHERE j.state=? ORDER BY c.updated_at DESC,c.id DESC LIMIT ? OFFSET ?"
            params.extend((JobState.COMPLETE.value, limit, offset))
            rows = connection.execute(sql, params).fetchall()
        return self.with_highlights(self.with_pictures([dict(row) for row in rows]))

    def get_clip(self, clip_id: int) -> dict[str, Any] | None:
        with self.connect() as connection:
            row = connection.execute("SELECT * FROM clips WHERE id = ?", (clip_id,)).fetchone()
            return self.with_pictures([dict(row)])[0] if row else None

    def get_clip_detail(self, clip_id: int) -> dict[str, Any] | None:
        clip = self.get_clip(clip_id)
        if clip is None:
            return None
        transcript = self.get_artifact(clip_id, "transcript")
        vision = self.get_artifact(clip_id, "vision")
        clip["transcript_segments"] = (
            [part for part in transcript["payload"].get("segments", []) if speech.has_words(part.get("text"))]
            if transcript else []
        )
        if not speech.has_words(clip["transcript"]):
            clip["transcript"] = ""
        with self.connect() as connection:
            job = connection.execute("SELECT state FROM jobs WHERE clip_id=?", (clip_id,)).fetchone()
        clip["transcript_status"] = speech.status(transcript, clip["fingerprint"], job["state"] if job else "")
        self.with_highlights([clip])
        clip["moments"] = clip.get("events", vision["payload"].get("moments", []) if vision else [])
        for segment in clip["transcript_segments"]:
            track = segment.get("track", 0)
            labels = clip.get("audio_tracks", [])
            if 0 <= track < len(labels):
                segment["channel"] = labels[track]
        clip["detail_sections"] = details.sections(clip)
        return clip

    def fts_search(self, query: str, limit: int = 50, *, phrase: bool = False) -> list[dict[str, Any]]:
        words = [word.replace('"', '""') for word in query.split() if word.strip()]
        if not words:
            return []
        match = '"' + " ".join(words) + '"' if phrase else " OR ".join(f'"{word}"' for word in words)
        with self.connect() as connection:
            rows = connection.execute(
                """SELECT c.*,bm25(clips_fts) AS fts_score FROM clips_fts
                JOIN clips c ON c.id=clips_fts.clip_id
                JOIN jobs j ON j.clip_id=c.id AND j.state='complete' WHERE clips_fts MATCH ?
                ORDER BY fts_score LIMIT ?""", (match, limit),
            ).fetchall()
        return self.with_pictures([dict(row) for row in rows])

    def embeddings(self) -> list[tuple[int, list[float]]]:
        with self.connect() as connection:
            rows = connection.execute(
                """SELECT a.clip_id,a.vector,a.dimension FROM artifacts a JOIN jobs j ON j.clip_id=a.clip_id
                WHERE a.stage='embedding' AND a.vector IS NOT NULL AND j.state=? ORDER BY a.id DESC""",
                (JobState.COMPLETE.value,),
            ).fetchall()
        seen: set[int] = set()
        result = []
        for row in rows:
            if row["clip_id"] in seen:
                continue
            seen.add(row["clip_id"])
            result.append((row["clip_id"], list(struct.unpack(f"<{row['dimension']}f", row["vector"]))))
        return result

    def clips_by_ids(self, ids: list[int]) -> list[dict[str, Any]]:
        if not ids:
            return []
        with self.connect() as connection:
            rows = connection.execute(
                f"SELECT * FROM clips WHERE id IN ({','.join('?' for _ in ids)})", ids
            ).fetchall()
        by_id = {row["id"]: dict(row) for row in rows}
        return self.with_pictures([by_id[clip_id] for clip_id in ids if clip_id in by_id])
