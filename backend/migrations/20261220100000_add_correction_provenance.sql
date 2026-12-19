-- Correction evidence must identify the read and the vehicle passage that produced it.
-- Existing rows are intentionally assigned one passage each: their historical
-- provenance is unknown and must not become independent confirmations.
ALTER TABLE plate_reads ADD COLUMN passage_id TEXT;
UPDATE plate_reads
SET passage_id = 'legacy-read-' || id
WHERE passage_id IS NULL OR trim(passage_id) = '';
CREATE INDEX idx_plate_reads_passage_id ON plate_reads(passage_id);

-- One current operator label per read. Re-verifying the same read updates its
-- evidence instead of increasing the confirmation count.
CREATE TABLE plate_correction_evidence (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plate_read_id INTEGER NOT NULL UNIQUE REFERENCES plate_reads(id) ON DELETE CASCADE,
    passage_id TEXT NOT NULL,
    raw TEXT NOT NULL,
    corrected TEXT NOT NULL,
    verified_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX idx_plate_correction_evidence_key
    ON plate_correction_evidence(raw, corrected, passage_id);
