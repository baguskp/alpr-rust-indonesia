CREATE TABLE camera_groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    display_token_hash TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE camera_group_members (
    group_id INTEGER NOT NULL REFERENCES camera_groups(id) ON DELETE CASCADE,
    camera_id INTEGER NOT NULL REFERENCES cameras(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, camera_id)
);

CREATE TABLE group_display_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id INTEGER NOT NULL REFERENCES camera_groups(id) ON DELETE CASCADE,
    plate_read_id INTEGER REFERENCES plate_reads(id) ON DELETE SET NULL,
    plate TEXT NOT NULL,
    camera_id INTEGER REFERENCES cameras(id) ON DELETE SET NULL,
    confidence REAL NOT NULL,
    detection_status TEXT NOT NULL,
    crop_path TEXT,
    occurred_at TEXT NOT NULL,
    dedupe_key TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_camera_group_members_camera ON camera_group_members(camera_id);
CREATE INDEX idx_group_display_events_recent ON group_display_events(group_id, created_at DESC);
CREATE INDEX idx_group_display_events_dedupe ON group_display_events(group_id, dedupe_key, created_at DESC);
