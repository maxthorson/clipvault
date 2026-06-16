"""
database.py
All SQLite operations: clips table, FTS5 full-text search, embedding storage.
"""

import sqlite3
import json
import hashlib
import os
import numpy as np
from pathlib import Path

BASE_DIR  = Path(__file__).parent.resolve()
DATA_DIR  = BASE_DIR / "data"
DB_PATH   = DATA_DIR / "clips.db"
THUMB_DIR = DATA_DIR / "thumbnails"
TEMP_DIR  = DATA_DIR / "temp"


def _dirs():
    DATA_DIR.mkdir(exist_ok=True)
    THUMB_DIR.mkdir(exist_ok=True)
    TEMP_DIR.mkdir(exist_ok=True)


def connect() -> sqlite3.Connection:
    con = sqlite3.connect(str(DB_PATH))
    con.row_factory = sqlite3.Row
    con.execute("PRAGMA journal_mode=WAL")
    con.execute("PRAGMA synchronous=NORMAL")
    return con


def init():
    """Create all tables if they don't exist."""
    _dirs()
    con = connect()
    con.executescript("""
        CREATE TABLE IF NOT EXISTS clips (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            file_hash        TEXT    UNIQUE NOT NULL,
            filename         TEXT    NOT NULL,
            filepath         TEXT    NOT NULL,
            game             TEXT    DEFAULT 'Unknown',
            clip_date        TEXT    DEFAULT '',
            clip_time        TEXT    DEFAULT '',
            display_date     TEXT    DEFAULT '',
            display_time     TEXT    DEFAULT '',
            duration         REAL    DEFAULT 0,
            -- Analysis fields
            transcript       TEXT    DEFAULT '',
            frame_analyses   TEXT    DEFAULT '[]',
            all_tags         TEXT    DEFAULT '',
            summary          TEXT    DEFAULT '',
            onscreen_text    TEXT    DEFAULT '',
            characters       TEXT    DEFAULT '',
            locations        TEXT    DEFAULT '',
            actions          TEXT    DEFAULT '',
            notable          TEXT    DEFAULT '',
            -- Paths
            thumbnail_path   TEXT    DEFAULT '',
            -- Semantic embedding stored as JSON array of floats
            embedding        TEXT    DEFAULT '',
            -- Status for two-pass indexing
            index_status     TEXT    DEFAULT 'pending',
            indexed_at       TEXT    DEFAULT (datetime('now'))
        );

        CREATE VIRTUAL TABLE IF NOT EXISTS clips_fts USING fts5(
            clip_id    UNINDEXED,
            game,
            filename,
            transcript,
            all_tags,
            summary,
            onscreen_text,
            characters,
            locations,
            actions,
            notable,
            tokenize = 'porter unicode61'
        );

        CREATE TABLE IF NOT EXISTS settings (
            key   TEXT PRIMARY KEY,
            value TEXT
        );
    """)
    con.commit()
    con.close()


# ── Settings ─────────────────────────────────────────────────────────────────

def get_setting(key: str, default=None):
    con = connect()
    row = con.execute("SELECT value FROM settings WHERE key=?", (key,)).fetchone()
    con.close()
    return row["value"] if row else default


def set_setting(key: str, value: str):
    con = connect()
    con.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?,?)", (key, str(value).strip()))
    con.commit()
    con.close()


# ── File hashing ─────────────────────────────────────────────────────────────

def compute_hash(filepath: str) -> str:
    """Fast hash: file size + first 64KB + last 64KB."""
    h = hashlib.md5()
    size = os.path.getsize(filepath)
    h.update(str(size).encode())
    chunk = 65536
    with open(filepath, "rb") as f:
        h.update(f.read(chunk))
        if size > chunk * 2:
            f.seek(-chunk, 2)
            h.update(f.read(chunk))
    return h.hexdigest()


def is_indexed(file_hash: str) -> bool:
    con = connect()
    row = con.execute(
        "SELECT id FROM clips WHERE file_hash=? AND index_status='complete'", (file_hash,)
    ).fetchone()
    con.close()
    return row is not None


def is_vision_done(file_hash: str) -> bool:
    con = connect()
    row = con.execute(
        "SELECT id FROM clips WHERE file_hash=? AND index_status='vision_done'", (file_hash,)
    ).fetchone()
    con.close()
    return row is not None


# ── Clip insertion / update ───────────────────────────────────────────────────

def insert_clip_vision(data: dict):
    """
    Insert clip after vision pass (frame analysis done, transcript pending).
    data keys: file_hash, filename, filepath, game, clip_date, clip_time,
                display_date, display_time, duration, frame_analyses, all_tags,
                summary, onscreen_text, characters, locations, actions, notable,
                thumbnail_path
    """
    con = connect()
    con.execute("""
        INSERT OR REPLACE INTO clips
            (file_hash, filename, filepath, game, clip_date, clip_time,
             display_date, display_time, duration, frame_analyses, all_tags,
             summary, onscreen_text, characters, locations, actions, notable,
             thumbnail_path, index_status)
        VALUES
            (:file_hash, :filename, :filepath, :game, :clip_date, :clip_time,
             :display_date, :display_time, :duration, :frame_analyses, :all_tags,
             :summary, :onscreen_text, :characters, :locations, :actions, :notable,
             :thumbnail_path, 'vision_done')
    """, data)
    con.commit()
    con.close()


def update_clip_complete(file_hash: str, transcript: str, all_tags: str,
                          summary: str, embedding: np.ndarray):
    """Finalize a clip after audio transcription and embedding generation."""
    emb_json = json.dumps(embedding.tolist()) if embedding is not None else ""
    con = connect()
    row = con.execute("SELECT id, game, filename, locations, actions, notable, onscreen_text, characters FROM clips WHERE file_hash=?", (file_hash,)).fetchone()
    if not row:
        con.close()
        return
    clip_id = row["id"]

    con.execute("""
        UPDATE clips SET
            transcript    = ?,
            all_tags      = ?,
            summary       = ?,
            embedding     = ?,
            index_status  = 'complete',
            indexed_at    = datetime('now')
        WHERE file_hash = ?
    """, (transcript, all_tags, summary, emb_json, file_hash))

    # Sync FTS — delete old entry if exists, then insert fresh
    con.execute("DELETE FROM clips_fts WHERE clip_id=?", (clip_id,))
    con.execute("""
        INSERT INTO clips_fts
            (clip_id, game, filename, transcript, all_tags, summary,
             onscreen_text, characters, locations, actions, notable)
        VALUES (?,?,?,?,?,?,?,?,?,?,?)
    """, (
        clip_id,
        row["game"], row["filename"],
        transcript, all_tags, summary,
        row["onscreen_text"], row["characters"],
        row["locations"], row["actions"], row["notable"]
    ))
    con.commit()
    con.close()


# ── Querying ──────────────────────────────────────────────────────────────────

def get_clips(limit: int = 60, offset: int = 0, game_filter: str = "") -> list:
    con = connect()
    if game_filter:
        rows = con.execute("""
            SELECT * FROM clips WHERE index_status='complete' AND game=?
            ORDER BY clip_date DESC, clip_time DESC
            LIMIT ? OFFSET ?
        """, (game_filter, limit, offset)).fetchall()
    else:
        rows = con.execute("""
            SELECT * FROM clips WHERE index_status='complete'
            ORDER BY clip_date DESC, clip_time DESC
            LIMIT ? OFFSET ?
        """, (limit, offset)).fetchall()
    con.close()
    return [dict(r) for r in rows]


def fts_search(query: str, limit: int = 30) -> list:
    """Full-text keyword search."""
    con = connect()
    try:
        # Escape special FTS5 characters
        safe_q = query.replace('"', '""')
        rows = con.execute("""
            SELECT c.*, bm25(clips_fts) AS score
            FROM clips_fts
            JOIN clips c ON c.id = clips_fts.clip_id
            WHERE clips_fts MATCH ?
            ORDER BY score
            LIMIT ?
        """, (safe_q, limit)).fetchall()
        con.close()
        return [dict(r) for r in rows]
    except sqlite3.OperationalError:
        con.close()
        return []


def get_all_embeddings() -> tuple:
    """
    Returns (ids: list[int], matrix: np.ndarray shape [N, D]) for semantic search.
    Only returns clips that have embeddings.
    """
    con = connect()
    rows = con.execute(
        "SELECT id, embedding FROM clips WHERE index_status='complete' AND embedding != ''"
    ).fetchall()
    con.close()

    ids = []
    vecs = []
    for r in rows:
        try:
            vec = np.array(json.loads(r["embedding"]), dtype=np.float32)
            ids.append(r["id"])
            vecs.append(vec)
        except Exception:
            pass

    if not vecs:
        return [], np.array([])
    return ids, np.stack(vecs)


def get_clips_by_ids(ids: list) -> list:
    if not ids:
        return []
    con = connect()
    placeholders = ",".join("?" * len(ids))
    rows = con.execute(
        f"SELECT * FROM clips WHERE id IN ({placeholders})", ids
    ).fetchall()
    con.close()
    # Return in the order of ids
    id_to_row = {r["id"]: dict(r) for r in rows}
    return [id_to_row[i] for i in ids if i in id_to_row]


def get_pending_vision() -> list:
    """Clips that need vision analysis (never attempted)."""
    con = connect()
    rows = con.execute(
        "SELECT * FROM clips WHERE index_status='pending'"
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def get_pending_audio() -> list:
    """Clips with vision done but no transcript yet."""
    con = connect()
    rows = con.execute(
        "SELECT file_hash, filepath, filename FROM clips WHERE index_status='vision_done'"
    ).fetchall()
    con.close()
    return [dict(r) for r in rows]


def get_stats() -> dict:
    con = connect()
    total = con.execute("SELECT COUNT(*) FROM clips WHERE index_status='complete'").fetchone()[0]
    pending = con.execute("SELECT COUNT(*) FROM clips WHERE index_status != 'complete'").fetchone()[0]
    games = con.execute("""
        SELECT game, COUNT(*) as cnt FROM clips
        WHERE index_status='complete' AND game != '' AND game != 'Unknown'
        GROUP BY game ORDER BY cnt DESC
    """).fetchall()
    con.close()
    return {
        "total":   total,
        "pending": pending,
        "games":   [{"name": r[0], "count": r[1]} for r in games],
    }


def get_all_games() -> list:
    con = connect()
    rows = con.execute("""
        SELECT DISTINCT game FROM clips
        WHERE index_status='complete' AND game != '' AND game != 'Unknown'
        ORDER BY game
    """).fetchall()
    con.close()
    return [r[0] for r in rows]


def clear_all():
    """Wipe index completely (not the video files)."""
    con = connect()
    con.execute("DELETE FROM clips")
    con.execute("DELETE FROM clips_fts")
    con.commit()
    con.close()
    # Remove thumbnails
    import shutil
    if THUMB_DIR.exists():
        shutil.rmtree(str(THUMB_DIR))
    THUMB_DIR.mkdir(exist_ok=True)
