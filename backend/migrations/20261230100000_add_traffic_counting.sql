ALTER TABLE cameras
    ADD COLUMN traffic_mode TEXT NOT NULL DEFAULT 'plate'
    CHECK (traffic_mode IN ('plate', 'count', 'both'));

ALTER TABLE cameras
    ADD COLUMN traffic_direction TEXT
    CHECK (traffic_direction IS NULL OR traffic_direction IN ('entry', 'exit'));

ALTER TABLE cameras ADD COLUMN count_line TEXT;

CREATE TABLE traffic_crossings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    camera_id INTEGER REFERENCES cameras(id) ON DELETE SET NULL,
    plate_read_id INTEGER REFERENCES plate_reads(id) ON DELETE SET NULL,
    occurred_at DATETIME NOT NULL,
    direction TEXT NOT NULL CHECK (direction IN ('entry', 'exit')),
    vehicle_class TEXT NOT NULL CHECK (vehicle_class IN ('motorcycle', 'car', 'truck', 'bus')),
    detector_confidence REAL NOT NULL,
    bbox TEXT NOT NULL,
    plate TEXT,
    evidence_path TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_traffic_crossings_camera_time
    ON traffic_crossings (camera_id, occurred_at DESC);
CREATE INDEX idx_traffic_crossings_direction_time
    ON traffic_crossings (direction, occurred_at DESC);
CREATE INDEX idx_traffic_crossings_plate_read
    ON traffic_crossings (plate_read_id);

CREATE TABLE traffic_balance_adjustments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    amount REAL NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('opening_balance', 'correction')),
    reason TEXT NOT NULL,
    effective_at DATETIME NOT NULL,
    actor_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_traffic_balance_effective
    ON traffic_balance_adjustments (effective_at DESC);
