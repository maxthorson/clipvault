                    CREATE TABLE IF NOT EXISTS highlights (
                        clip_id INTEGER PRIMARY KEY REFERENCES clips(id) ON DELETE CASCADE,
                        facts TEXT NOT NULL
                    );
                    PRAGMA user_version=4;
