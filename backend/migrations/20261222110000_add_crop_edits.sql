CREATE TABLE plate_crop_edits (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plate_read_id INTEGER NOT NULL REFERENCES plate_reads(id) ON DELETE CASCADE,
    source TEXT NOT NULL CHECK (source IN ('original', 'full_frame')),
    source_filename TEXT NOT NULL,
    source_width INTEGER,
    source_height INTEGER,
    points_json TEXT NOT NULL,
    method TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_plate_crop_edits_read
    ON plate_crop_edits (plate_read_id, id DESC);
