ALTER TABLE traffic_crossings ADD COLUMN corrected_vehicle_class TEXT
    CHECK (corrected_vehicle_class IS NULL OR corrected_vehicle_class IN ('motorcycle', 'car', 'truck', 'bus'));
ALTER TABLE traffic_crossings ADD COLUMN is_correct BOOLEAN;
ALTER TABLE traffic_crossings ADD COLUMN verification_status TEXT
    CHECK (verification_status IS NULL OR verification_status IN ('VERIFIED', 'CORRECTED', 'UNVERIFIABLE'));
ALTER TABLE traffic_crossings ADD COLUMN verified_at DATETIME;

CREATE INDEX idx_traffic_crossings_verification
    ON traffic_crossings (verification_status, occurred_at DESC);
