CREATE TABLE character_annotation_sets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plate_read_id INTEGER NOT NULL,
    image_variant TEXT NOT NULL CHECK (image_variant IN ('rectified', 'native')),
    source_filename TEXT NOT NULL,
    source_sha256 TEXT NOT NULL,
    version INTEGER NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('DRAFT', 'VERIFIED', 'REJECTED')),
    rejection_reason TEXT,
    boxes_json TEXT NOT NULL,
    reviewer_id INTEGER,
    supersedes_id INTEGER,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    verified_at TEXT,
    UNIQUE (plate_read_id, image_variant, version)
);

CREATE INDEX idx_character_annotation_sets_status_updated
    ON character_annotation_sets(status, updated_at);

CREATE INDEX idx_character_annotation_sets_plate_variant
    ON character_annotation_sets(plate_read_id, image_variant, version);
