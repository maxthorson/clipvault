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
