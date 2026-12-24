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
