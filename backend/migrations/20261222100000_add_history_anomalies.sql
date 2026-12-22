CREATE TABLE history_anomaly_categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE
        CHECK (length(trim(name)) BETWEEN 1 AND 80),
    is_active BOOLEAN NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE plate_read_anomalies (
    plate_read_id INTEGER NOT NULL REFERENCES plate_reads(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES history_anomaly_categories(id),
    PRIMARY KEY (plate_read_id, category_id)
);

CREATE INDEX idx_plate_read_anomalies_category
    ON plate_read_anomalies (category_id, plate_read_id);
