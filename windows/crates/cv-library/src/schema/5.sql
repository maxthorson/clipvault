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
