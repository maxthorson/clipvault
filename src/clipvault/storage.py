from __future__ import annotations

import json
import sqlite3
import struct
from pathlib import Path
from typing import Any, Iterable

from clipvault import PIPELINE_VERSION
from clipvault.domain import JobState, ProviderIdentity


SCHEMA_VERSION = 2


class Storage:
    def __init__(self, data_dir: Path):
        self.data_dir = data_dir.expanduser().resolve()
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.db_path = self.data_dir / "clipvault.sqlite3"
        (self.data_dir / "thumbnails").mkdir(exist_ok=True)
        (self.data_dir / "temp").mkdir(exist_ok=True)
        (self.data_dir / "logs").mkdir(exist_ok=True)
        self.migrate()

    def connect(self) -> sqlite3.Connection:
        connection = sqlite3.connect(self.db_path, timeout=30)
        connection.row_factory = sqlite3.Row
        connection.execute("PRAGMA journal_mode=WAL")
        connection.execute("PRAGMA foreign_keys=ON")
        connection.execute("PRAGMA synchronous=NORMAL")
        return connection

    def migrate(self) -> None:
        with self.connect() as connection:
            version = connection.execute("PRAGMA user_version").fetchone()[0]
            if version > SCHEMA_VERSION:
                raise RuntimeError(f"database schema {version} is newer than supported {SCHEMA_VERSION}")
            if version == 0:
                connection.executescript("""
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
                connection.executescript("""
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

    def discover_clip(self, path: Path, fingerprint: str) -> tuple[int, int, bool]:
        stat = path.stat()
        resolved = str(path.resolve())
        with self.connect() as connection:
            row = connection.execute(
                "SELECT id,filepath FROM clips WHERE fingerprint=?", (fingerprint,)
            ).fetchone()
            created = row is None
            if row:
                clip_id = row["id"]
                connection.execute(
                    "UPDATE clips SET filepath=?,filename=?,size=?,mtime=?,availability='available',updated_at=CURRENT_TIMESTAMP WHERE id=?",
                    (resolved, path.name, stat.st_size, stat.st_mtime, clip_id),
                )
            else:
                cursor = connection.execute(
                    "INSERT INTO clips(fingerprint,filepath,filename,size,mtime) VALUES(?,?,?,?,?)",
                    (fingerprint, resolved, path.name, stat.st_size, stat.st_mtime),
                )
                clip_id = int(cursor.lastrowid)
            job = connection.execute("SELECT id FROM jobs WHERE clip_id=?", (clip_id,)).fetchone()
            if job:
                job_id = job["id"]
            else:
                cursor = connection.execute(
                    "INSERT INTO jobs(clip_id,state,pipeline_version) VALUES(?,?,?)",
                    (clip_id, JobState.QUEUED.value, PIPELINE_VERSION),
                )
                job_id = int(cursor.lastrowid)
        return clip_id, job_id, created

    def get_job(self, job_id: int) -> dict[str, Any] | None:
        with self.connect() as connection:
            row = connection.execute(
                "SELECT j.*,c.filepath,c.filename,c.fingerprint FROM jobs j JOIN clips c ON c.id=j.clip_id WHERE j.id=?",
                (job_id,),
            ).fetchone()
        return dict(row) if row else None

    def list_jobs(self, states: Iterable[JobState | str] | None = None) -> list[dict[str, Any]]:
        sql = "SELECT j.*,c.filepath,c.filename FROM jobs j JOIN clips c ON c.id=j.clip_id"
        params: list[Any] = []
        if states:
            values = [state.value if isinstance(state, JobState) else state for state in states]
            sql += f" WHERE j.state IN ({','.join('?' for _ in values)})"
            params.extend(values)
        sql += " ORDER BY j.created_at,j.id"
        with self.connect() as connection:
            return [dict(row) for row in connection.execute(sql, params).fetchall()]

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

    def list_clips(self, limit: int = 100, offset: int = 0) -> list[dict[str, Any]]:
        with self.connect() as connection:
            rows = connection.execute(
                """SELECT c.*,j.state FROM clips c JOIN jobs j ON j.clip_id=c.id
                WHERE j.state=? ORDER BY c.updated_at DESC,c.id DESC LIMIT ? OFFSET ?""",
                (JobState.COMPLETE.value, limit, offset),
            ).fetchall()
            return [dict(row) for row in rows]

    def get_clip(self, clip_id: int) -> dict[str, Any] | None:
        with self.connect() as connection:
            row = connection.execute("SELECT * FROM clips WHERE id = ?", (clip_id,)).fetchone()
            return dict(row) if row else None

    def fts_search(self, query: str, limit: int = 50) -> list[dict[str, Any]]:
        words = [word.replace('"', '""') for word in query.split() if word.strip()]
        if not words:
            return []
        match = " OR ".join(f'"{word}"' for word in words)
        with self.connect() as connection:
            rows = connection.execute(
                """SELECT c.*,bm25(clips_fts) AS fts_score FROM clips_fts
                JOIN clips c ON c.id=clips_fts.clip_id WHERE clips_fts MATCH ?
                ORDER BY fts_score LIMIT ?""", (match, limit),
            ).fetchall()
        return [dict(row) for row in rows]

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
        return [by_id[clip_id] for clip_id in ids if clip_id in by_id]
